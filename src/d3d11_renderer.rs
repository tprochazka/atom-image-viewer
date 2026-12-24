//! Windows viewer integration for the native Direct3D 11 renderer.
//! The window/swap-chain setup follows egui-directx11's MIT/Apache-2.0 example.

use anyhow::{Context as _, Result, anyhow};
use eframe::egui;
use egui_winit::accesskit_winit;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::Cell;
use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::{HMODULE, HWND, LUID},
    Graphics::{
        Direct3D::{
            D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL,
            D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_12_0,
            D3D_FEATURE_LEVEL_12_1,
        },
        Direct3D11::{
            D3D11_CREATE_DEVICE_FLAG, D3D11_SDK_VERSION, D3D11CreateDevice,
            D3D11CreateDeviceAndSwapChain, ID3D11Device, ID3D11DeviceContext,
            ID3D11RenderTargetView, ID3D11Texture2D,
        },
        Dxgi::{
            Common::{
                DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_MODE_DESC, DXGI_SAMPLE_DESC,
            },
            CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_MWA_NO_ALT_ENTER, DXGI_PRESENT,
            DXGI_SWAP_CHAIN_DESC, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_DISCARD,
            DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIAdapter, IDXGIFactory, IDXGIFactory1,
            IDXGISwapChain,
        },
    },
};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    window::{Window, WindowId},
};

// These C declarations follow the public Windows SDK d3dkmthk.h ABI.
// Querying driver model metadata does not load a user-mode rendering driver.
const KMTQAITYPE_DRIVERVERSION: i32 = 13;
const KMTQAITYPE_ADAPTERTYPE: i32 = 15;
const KMT_DRIVERVERSION_WDDM_2_7: i32 = 2700;
const KMT_ADAPTER_RENDER_SUPPORTED: i32 = 1;
const KMT_ADAPTER_SOFTWARE_DEVICE: i32 = 1 << 2;

#[derive(Clone, Copy, Default)]
#[repr(C)]
struct KernelAdapter {
    handle: u32,
    luid: LUID,
    source_count: u32,
    precise_present_regions_preferred: i32,
}

#[repr(C)]
struct EnumerateKernelAdapters {
    count: u32,
    adapters: *mut KernelAdapter,
}

#[repr(C)]
struct QueryAdapterInfo {
    handle: u32,
    query_type: i32,
    data: *mut i32,
    size: u32,
}

#[repr(C)]
struct CloseAdapter {
    handle: u32,
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn D3DKMTEnumAdapters2(request: *mut EnumerateKernelAdapters) -> i32;
    fn D3DKMTQueryAdapterInfo(request: *const QueryAdapterInfo) -> i32;
    fn D3DKMTCloseAdapter(request: *const CloseAdapter) -> i32;
}

fn query_kernel_adapter(handle: u32, query_type: i32) -> Option<i32> {
    let mut value = 0;
    let query = QueryAdapterInfo {
        handle,
        query_type,
        data: &mut value,
        size: std::mem::size_of_val(&value) as u32,
    };
    // SAFETY: Both supported queries write one 32-bit SDK enum/bitfield.
    (unsafe { D3DKMTQueryAdapterInfo(&query) } >= 0).then_some(value)
}

fn latest_hardware_driver_model() -> Option<i32> {
    // Overflow or a failed enumeration uses the conservative DXGI path.
    let mut adapters = [KernelAdapter::default(); 16];
    let mut request = EnumerateKernelAdapters {
        count: adapters.len() as u32,
        adapters: adapters.as_mut_ptr(),
    };
    // SAFETY: The buffer is writable, correctly aligned and sized by count.
    if unsafe { D3DKMTEnumAdapters2(&mut request) } < 0 {
        return None;
    }
    let mut version = None;
    for adapter in adapters.iter().take(request.count as usize) {
        let handle = adapter.handle;
        let renderer_bits = KMT_ADAPTER_RENDER_SUPPORTED | KMT_ADAPTER_SOFTWARE_DEVICE;
        if let Some(kind) = query_kernel_adapter(handle, KMTQAITYPE_ADAPTERTYPE)
            && kind & renderer_bits == KMT_ADAPTER_RENDER_SUPPORTED
            && let Some(candidate) = query_kernel_adapter(handle, KMTQAITYPE_DRIVERVERSION)
            && candidate > 0
        {
            version = Some(version.map_or(candidate, |previous: i32| previous.max(candidate)));
        }
        // SAFETY: Each handle returned by a successful enumeration is owned by us.
        unsafe { D3DKMTCloseAdapter(&CloseAdapter { handle }) };
    }
    version
}

fn legacy_level_prefers_d3d11(level: D3D_FEATURE_LEVEL) -> bool {
    // FL 11.0 is a conservative proxy for older hardware with enough
    // capabilities for the native D3D11 renderer. It does not predict WGL timings.
    level == D3D_FEATURE_LEVEL_11_0
}

pub(crate) fn auto_prefers_d3d11() -> bool {
    // Use the same feature-level ordering as Chromium. A null feature list
    // would cap the reported result at 11.0 even on modern hardware.
    let _probe = crate::startup_profile::span("d3d11_hardware_probe");
    if let Some(version) = latest_hardware_driver_model() {
        crate::startup_profile::value("d3d11_wddm_version", f64::from(version));
        // WDDM is a fast exclusion rule for modern drivers, not a feature-level claim.
        if version >= KMT_DRIVERVERSION_WDDM_2_7 {
            return false;
        }
    }
    let Ok(factory): windows::core::Result<IDXGIFactory1> = (unsafe { CreateDXGIFactory1() })
    else {
        return false;
    };
    let mut hardware = None;
    for index in 0.. {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else {
            break;
        };
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            return false;
        };
        if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0 && desc.VendorId != 0x1414 {
            // Mapping D3D11 to a particular GPU on hybrid systems needs a
            // separate adapter selection path. Keep the normal Auto policy.
            if hardware.replace(adapter).is_some() {
                return false;
            }
        }
    }
    let Some(adapter) = hardware else {
        return false;
    };
    let _feature_probe = crate::startup_profile::span("d3d11_feature_level_probe");
    let mut level = D3D_FEATURE_LEVEL::default();
    // Passing no device or context output asks Windows for the feature level
    // without creating a graphics device on the startup path.
    let supported = unsafe {
        D3D11CreateDevice(
            &adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_FLAG(0),
            Some(&[
                D3D_FEATURE_LEVEL_12_1,
                D3D_FEATURE_LEVEL_12_0,
                D3D_FEATURE_LEVEL_11_1,
                D3D_FEATURE_LEVEL_11_0,
            ]),
            D3D11_SDK_VERSION,
            None,
            Some(&mut level),
            None,
        )
    }
    .is_ok();
    if supported {
        crate::startup_profile::value("d3d11_feature_level", f64::from(level.0));
    }
    supported && legacy_level_prefers_d3d11(level)
}

thread_local! {
    static WINDOW_HANDLE: Cell<Option<isize>> = const { Cell::new(None) };
}

pub(crate) fn window_handle() -> Option<isize> {
    WINDOW_HANDLE.get()
}

pub(crate) fn active_renderer() -> Option<&'static str> {
    window_handle().map(|_| "Direct3D 11")
}

enum UserEvent {
    Repaint(Duration),
    Accessibility(accesskit_winit::Event),
}

impl From<accesskit_winit::Event> for UserEvent {
    fn from(event: accesskit_winit::Event) -> Self {
        Self::Accessibility(event)
    }
}

pub(crate) fn run(options: eframe::NativeOptions, create: eframe::AppCreator<'_>) -> Result<()> {
    let events = EventLoop::<UserEvent>::with_user_event().build()?;
    let ctx = egui::Context::default();
    let proxy = events.create_proxy();
    let repaint_proxy = proxy.clone();
    ctx.set_request_repaint_callback(move |request| {
        let _ = repaint_proxy.send_event(UserEvent::Repaint(request.delay));
    });
    let mut runner = Runner {
        viewport: options.viewport,
        create: Some(create),
        ctx,
        running: None,
        result: Ok(()),
        deadline: None,
        proxy,
    };
    events.run_app(&mut runner)?;
    runner.result
}

struct Runner<'a> {
    viewport: egui::ViewportBuilder,
    create: Option<eframe::AppCreator<'a>>,
    ctx: egui::Context,
    running: Option<Running<'a>>,
    result: Result<()>,
    deadline: Option<Instant>,
    proxy: EventLoopProxy<UserEvent>,
}

impl<'a> Runner<'a> {
    fn initialize(&mut self, events: &ActiveEventLoop) -> Result<Running<'a>> {
        // AccessKit must attach before the first visible frame on Windows.
        let hidden_viewport = self.viewport.clone().with_visible(false);
        let window = egui_winit::create_window(&self.ctx, events, &hidden_viewport)?;
        let gpu = Gpu::new(&window)?;
        let RawWindowHandle::Win32(handle) = window.window_handle()?.as_raw() else {
            return Err(anyhow!("expected a Win32 window"));
        };
        WINDOW_HANDLE.set(Some(handle.hwnd.get()));
        crate::startup_profile::mark("d3d11_device_and_swap_chain_ready");
        let context = eframe::CreationContext::_new_kittest(self.ctx.clone());
        let app = self.create.take().context("missing viewer factory")?(&context)
            .map_err(|error| anyhow!("{error}"))?;
        let mut input = egui_winit::State::new(
            self.ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            window.theme(),
            Some(16_384),
        );
        input.init_accesskit(events, &window, self.proxy.clone());
        window.set_visible(self.viewport.visible.unwrap_or(true));
        window.request_redraw();
        Ok(Running {
            window,
            gpu,
            input,
            app,
            frame: eframe::Frame::_new_kittest(),
            first_present: true,
        })
    }
}

impl ApplicationHandler<UserEvent> for Runner<'_> {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.running.is_none() {
            match self.initialize(events) {
                Ok(running) => self.running = Some(running),
                Err(error) => {
                    self.result = Err(error);
                    events.exit();
                }
            }
        }
    }

    fn user_event(&mut self, _events: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Repaint(delay) => {
                if let Some(deadline) = Instant::now().checked_add(delay) {
                    self.deadline = Some(
                        self.deadline
                            .map_or(deadline, |previous| previous.min(deadline)),
                    );
                }
            }
            UserEvent::Accessibility(event) => {
                let Some(running) = &mut self.running else {
                    return;
                };
                if event.window_id != running.window.id() {
                    return;
                }
                match event.window_event {
                    accesskit_winit::WindowEvent::InitialTreeRequested => {
                        self.ctx.enable_accesskit()
                    }
                    accesskit_winit::WindowEvent::ActionRequested(request) => {
                        running.input.on_accesskit_action_request(request);
                    }
                    accesskit_winit::WindowEvent::AccessibilityDeactivated => {
                        self.ctx.disable_accesskit();
                        return;
                    }
                }
                running.window.request_redraw();
            }
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if self
            .deadline
            .is_some_and(|deadline| deadline <= Instant::now())
        {
            self.deadline = None;
            if let Some(running) = &self.running {
                running.window.request_redraw();
            }
        }
        events.set_control_flow(
            self.deadline
                .map_or(ControlFlow::Wait, ControlFlow::WaitUntil),
        );
    }

    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(running) = &mut self.running else {
            return;
        };
        if running.window.id() != id {
            return;
        }
        let response = running.input.on_window_event(&running.window, &event);
        if response.repaint && !matches!(event, WindowEvent::RedrawRequested) {
            running.window.request_redraw();
        }
        let result = match event {
            WindowEvent::CloseRequested => {
                events.exit();
                Ok(())
            }
            WindowEvent::Resized(size) => running.gpu.resize(size.width, size.height),
            WindowEvent::RedrawRequested => running.redraw(&self.ctx, events).map(|keep_open| {
                if !keep_open {
                    events.exit();
                }
            }),
            _ => Ok(()),
        };
        if let Err(error) = result {
            self.result = Err(error);
            events.exit();
        }
    }

    fn exiting(&mut self, _events: &ActiveEventLoop) {
        if let Some(running) = &mut self.running {
            running.app.on_exit();
        }
    }
}

struct Running<'a> {
    window: Window,
    gpu: Gpu,
    input: egui_winit::State,
    app: Box<dyn eframe::App + 'a>,
    frame: eframe::Frame,
    first_present: bool,
}

impl Running<'_> {
    fn redraw(&mut self, ctx: &egui::Context, events: &ActiveEventLoop) -> Result<bool> {
        let Some(target) = &self.gpu.target else {
            return Ok(true);
        };
        let mut input = self.input.take_egui_input(&self.window);
        let mut viewport = input
            .viewports
            .remove(&egui::ViewportId::ROOT)
            .unwrap_or_default();
        egui_winit::update_viewport_info(&mut viewport, ctx, &self.window, self.first_present);
        input
            .viewports
            .insert(egui::ViewportId::ROOT, viewport.clone());
        let output = ctx.run_ui(input, |ui| {
            self.app.logic(ui.ctx(), &mut self.frame);
            self.app.ui(ui, &mut self.frame);
        });
        let (draw, platform, mut viewports) = egui_directx11::split_output(output);
        self.input
            .handle_platform_output_with_event_loop(&self.window, events, platform);
        if let Some(viewport_output) = viewports.remove(&egui::ViewportId::ROOT) {
            if viewport_output
                .commands
                .contains(&egui::ViewportCommand::Close)
            {
                return Ok(false);
            }
            egui_winit::process_viewport_commands(
                ctx,
                &mut viewport,
                viewport_output.commands,
                &self.window,
                &mut Vec::new(),
            );
        }
        unsafe {
            self.gpu
                .context
                .ClearRenderTargetView(target, &[0.0, 0.0, 0.0, 1.0])
        };
        self.gpu
            .renderer
            .render(&self.gpu.context, target, ctx, draw)?;
        unsafe { self.gpu.swap_chain.Present(1, DXGI_PRESENT(0)).ok()? };
        if std::mem::take(&mut self.first_present) {
            crate::startup_profile::mark("d3d11_first_present_returned");
        }
        Ok(true)
    }
}

struct Gpu {
    renderer: egui_directx11::Renderer,
    target: Option<ID3D11RenderTargetView>,
    swap_chain: IDXGISwapChain,
    context: ID3D11DeviceContext,
    device: ID3D11Device,
}

impl Gpu {
    fn new(window: &Window) -> Result<Self> {
        use windows::core::Interface as _;
        let RawWindowHandle::Win32(handle) = window.window_handle()?.as_raw() else {
            return Err(anyhow!("expected a Win32 window"));
        };
        let hwnd = HWND(handle.hwnd.get() as _);
        let size = window.inner_size();
        let desc = DXGI_SWAP_CHAIN_DESC {
            BufferDesc: DXGI_MODE_DESC {
                Width: size.width.max(1),
                Height: size.height.max(1),
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                ..Default::default()
            },
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            OutputWindow: hwnd,
            Windowed: true.into(),
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            Flags: 0,
        };
        let (mut device, mut context, mut swap_chain) = (None, None, None);
        unsafe {
            D3D11CreateDeviceAndSwapChain(
                None::<&IDXGIAdapter>,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_FLAG(0),
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&desc),
                Some(&mut swap_chain),
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }
        let device = device.context("missing D3D11 device")?;
        let swap_chain = swap_chain.context("missing DXGI swap chain")?;
        let context = context.context("missing D3D11 immediate context")?;
        let factory = unsafe { swap_chain.GetParent::<IDXGIFactory>() }?;
        unsafe { factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER)? };
        let dxgi_device: windows::Win32::Graphics::Dxgi::IDXGIDevice = device.cast()?;
        let adapter = unsafe { dxgi_device.GetAdapter()?.GetDesc()? };
        let name = String::from_utf16_lossy(&adapter.Description)
            .trim_end_matches('\0')
            .to_owned();
        if let Some(path) = std::env::var_os("LUMENVIEW_ADAPTER_METRICS") {
            std::fs::write(path, format!("Dx11|{name}"))?;
        }
        let renderer = egui_directx11::Renderer::new(&device)?;
        let mut gpu = Self {
            renderer,
            target: None,
            swap_chain,
            context,
            device,
        };
        gpu.create_target()?;
        Ok(gpu)
    }

    fn create_target(&mut self) -> Result<()> {
        let buffer: ID3D11Texture2D = unsafe { self.swap_chain.GetBuffer(0)? };
        unsafe {
            self.device
                .CreateRenderTargetView(&buffer, None, Some(&mut self.target))?
        };
        Ok(())
    }

    fn resize(&mut self, width: u32, height: u32) -> Result<()> {
        unsafe { self.context.ClearState() };
        self.target = None;
        if width != 0 && height != 0 {
            unsafe {
                self.swap_chain.ResizeBuffers(
                    0,
                    width,
                    height,
                    DXGI_FORMAT_UNKNOWN,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )?
            };
            self.create_target()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_targets_only_feature_level_11_0() {
        assert!(legacy_level_prefers_d3d11(D3D_FEATURE_LEVEL_11_0));
        for other in [
            D3D_FEATURE_LEVEL::default(),
            D3D_FEATURE_LEVEL_11_1,
            D3D_FEATURE_LEVEL_12_0,
            D3D_FEATURE_LEVEL_12_1,
        ] {
            assert!(!legacy_level_prefers_d3d11(other));
        }
    }
}
