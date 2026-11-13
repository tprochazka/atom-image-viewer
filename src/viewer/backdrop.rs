//! A live, app-local GPU backdrop. Capture paint lists before the side panel is
//! painted, render them at bounded resolution, then blur in two separable passes.
//! No desktop capture, CPU readback, or image decoding is involved.
use super::*;
use eframe::egui_wgpu::{RenderState, Renderer, RendererOptions, ScreenDescriptor};
use std::collections::{HashMap, HashSet};
use wgpu::util::DeviceExt;

const MAX_EDGE: u32 = 1024;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

#[derive(Default)]
pub(super) struct Backdrop {
    state: Option<RenderState>,
    gpu: Option<Gpu>,
    ready: bool,
}
struct Mirror {
    texture: wgpu::Texture,
    id: egui::TextureId,
}
struct Targets {
    size: [u32; 2],
    scene: wgpu::TextureView,
    scratch: wgpu::TextureView,
    output: wgpu::TextureView,
    horizontal: wgpu::BindGroup,
    vertical: wgpu::BindGroup,
    id: egui::TextureId,
}
struct Gpu {
    renderer: Renderer,
    mirrors: HashMap<egui::TextureId, Mirror>,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    horizontal: wgpu::RenderPipeline,
    vertical: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    targets: Option<Targets>,
}
fn target_size(points: Vec2, ppp: f32) -> [u32; 2] {
    let physical = points * ppp;
    let scale = (MAX_EDGE as f32 / physical.max_elem().max(1.0)).min(1.0);
    [
        (physical.x * scale).round().max(1.0) as u32,
        (physical.y * scale).round().max(1.0) as u32,
    ]
}
impl Backdrop {
    pub(super) fn set_state(&mut self, state: Option<RenderState>) {
        self.state = state;
    }
    pub(super) fn clear(&mut self) {
        self.ready = false;
        if let Some(mut gpu) = self.gpu.take()
            && let Some(state) = &self.state
            && let Some(targets) = gpu.targets.take()
        {
            state.renderer.write().free_texture(&targets.id);
        }
    }
    pub(super) fn texture(&self) -> Option<egui::TextureId> {
        self.ready
            .then(|| self.gpu.as_ref()?.targets.as_ref().map(|t| t.id))
            .flatten()
    }
    pub(super) fn update(&mut self, ctx: &egui::Context, enabled: bool) {
        self.ready = false;
        if !enabled {
            self.clear();
            return;
        }
        let Some(state) = &self.state else {
            return;
        };
        let order = ctx.memory(|m| m.layer_ids().collect::<Vec<_>>());
        let transforms = order
            .iter()
            .filter_map(|id| ctx.layer_transform_to_global(*id).map(|t| (*id, t)))
            .collect();
        let shapes = ctx.graphics_mut(|g| g.clone().drain(&order, &transforms));
        let mut jobs = ctx.tessellate(shapes, ctx.pixels_per_point());
        let gpu = self.gpu.get_or_insert_with(|| Gpu::new(state));
        let used: HashSet<_> = jobs
            .iter()
            .filter_map(|p| match &p.primitive {
                egui::epaint::Primitive::Mesh(m) => Some(m.texture_id),
                _ => None,
            })
            .collect();
        let main = state.renderer.read();
        for id in &used {
            let Some(source) = main.texture(id) else {
                ctx.request_repaint();
                continue;
            };
            let Some(texture) = &source.texture else {
                continue;
            };
            if gpu.mirrors.get(id).is_none_or(|m| m.texture != *texture) {
                if let Some(old) = gpu.mirrors.remove(id) {
                    gpu.renderer.free_texture(&old.id);
                }
                let view = texture.create_view(&Default::default());
                let mapped = gpu.renderer.register_native_texture(
                    &state.device,
                    &view,
                    if source
                        .options
                        .is_some_and(|o| o.magnification == egui::TextureFilter::Nearest)
                    {
                        wgpu::FilterMode::Nearest
                    } else {
                        wgpu::FilterMode::Linear
                    },
                );
                gpu.mirrors.insert(
                    *id,
                    Mirror {
                        texture: texture.clone(),
                        id: mapped,
                    },
                );
            }
        }
        drop(main);
        gpu.mirrors.retain(|id, m| {
            if used.contains(id) {
                true
            } else {
                gpu.renderer.free_texture(&m.id);
                false
            }
        });
        jobs.retain_mut(|job| match &mut job.primitive {
            egui::epaint::Primitive::Mesh(mesh) => {
                if let Some(m) = gpu.mirrors.get(&mesh.texture_id) {
                    mesh.texture_id = m.id;
                    true
                } else {
                    false
                }
            }
            // Viewer layers are egui meshes. Never recursively execute another
            // callback while assembling a backdrop.
            _ => false,
        });
        let rect = ctx.content_rect();
        let size = target_size(rect.size(), ctx.pixels_per_point());
        gpu.resize(state, size);
        let targets = gpu.targets.as_ref().unwrap();
        let density = size[0] as f32 / rect.width().max(1.0);
        let step = 12.0 * density / 5.0;
        let bytes = [step, step, 0.0, 0.0]
            .into_iter()
            .flat_map(f32::to_ne_bytes)
            .collect::<Vec<_>>();
        state.queue.write_buffer(&gpu.uniform, 0, &bytes);
        let screen = ScreenDescriptor {
            size_in_pixels: size,
            pixels_per_point: density,
        };
        let mut encoder = state
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("panel-backdrop"),
            });
        let extra =
            gpu.renderer
                .update_buffers(&state.device, &state.queue, &mut encoder, &jobs, &screen);
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("backdrop-scene"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &targets.scene,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            gpu.renderer.render(&mut pass, &jobs, &screen);
        }
        for (pipeline, group, view) in [
            (&gpu.horizontal, &targets.horizontal, &targets.scratch),
            (&gpu.vertical, &targets.vertical, &targets.output),
        ] {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("backdrop-blur"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        }
        state
            .queue
            .submit(extra.into_iter().chain(std::iter::once(encoder.finish())));
        self.ready = true;
    }
}
impl Gpu {
    fn new(state: &RenderState) -> Self {
        let d = &state.device;
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("backdrop-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("backdrop-blur"),
            source: wgpu::ShaderSource::Wgsl(include_str!("backdrop.wgsl").into()),
        });
        let pipeline_layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("backdrop-pipeline-layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |entry| {
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("backdrop-blur"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: FORMAT,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let horizontal = pipeline("horizontal");
        let vertical = pipeline("vertical");
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniform = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("backdrop-radius"),
            contents: &[0; 16],
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        Self {
            renderer: Renderer::new(d, FORMAT, RendererOptions::default()),
            mirrors: HashMap::new(),
            layout,
            sampler,
            horizontal,
            vertical,
            uniform,
            targets: None,
        }
    }
    fn resize(&mut self, state: &RenderState, size: [u32; 2]) {
        if self.targets.as_ref().is_some_and(|t| t.size == size) {
            return;
        }
        if let Some(old) = self.targets.take() {
            state.renderer.write().free_texture(&old.id);
        }
        let make = || {
            state
                .device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("backdrop-target"),
                    size: wgpu::Extent3d {
                        width: size[0],
                        height: size[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING
                        | if cfg!(test) {
                            wgpu::TextureUsages::COPY_SRC
                        } else {
                            wgpu::TextureUsages::empty()
                        },
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let scene = make();
        let scratch = make();
        let output = make();
        let bind = |view: &wgpu::TextureView| {
            state.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("backdrop-blur-input"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.uniform.as_entire_binding(),
                    },
                ],
            })
        };
        let horizontal = bind(&scene);
        let vertical = bind(&scratch);
        let id = state.renderer.write().register_native_texture(
            &state.device,
            &output,
            wgpu::FilterMode::Linear,
        );
        self.targets = Some(Targets {
            size,
            scene,
            scratch,
            output,
            horizontal,
            vertical,
            id,
        });
    }
}
impl Drop for Backdrop {
    fn drop(&mut self) {
        self.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backdrop_is_bounded_and_tracks_dpi() {
        assert_eq!(target_size(Vec2::new(3840.0, 2160.0), 1.0), [1024, 576]);
        assert_eq!(target_size(Vec2::new(800.0, 600.0), 2.0), [1024, 768]);
        assert_eq!(target_size(Vec2::new(800.0, 600.0), 1.0), [800, 600]);
    }
    #[test]
    #[ignore = "requires a working GPU backend"]
    fn actual_gpu_backdrop_blurs_all_underlay_layers() {
        use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup};
        use std::time::Duration;
        let mut config = WgpuConfiguration::default();
        let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup else {
            panic!("expected new GPU setup")
        };
        let backend = match std::env::var("ATOMIMAGEVIEWER_GLASS_TEST_BACKEND").as_deref() {
            Ok("gl") => wgpu::Backends::GL,
            Ok("dx12") | Err(_) => wgpu::Backends::DX12,
            Ok(other) => panic!("Unsupported ATOMIMAGEVIEWER_GLASS_TEST_BACKEND: {other}"),
        };
        setup.instance_descriptor.backends = backend;
        let WgpuSetup::CreateNew(copy) = config.wgpu_setup.clone() else {
            unreachable!()
        };
        let instance = wgpu::Instance::new(copy.instance_descriptor);
        let state = pollster::block_on(RenderState::create(
            &config,
            &instance,
            None,
            RendererOptions::default(),
        ))
        .expect("headless GPU render state");
        eprintln!("GPU: {:?}", state.adapter.get_info());
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(256.0, 128.0));
        let raw = || egui::RawInput {
            screen_rect: Some(rect),
            ..Default::default()
        };
        let mut texture = None;
        let mut output = ctx.run_ui(raw(), |ui| {
            ui.label("warm font atlas");
            texture = Some(ui.ctx().load_texture(
                "red-fixture",
                egui::ColorImage::filled([2, 2], Color32::RED),
                egui::TextureOptions::NEAREST,
            ));
        });
        for (id, deltas) in &output.textures_delta.set {
            for delta in deltas {
                state
                    .renderer
                    .write()
                    .update_texture(&state.device, &state.queue, *id, delta);
            }
        }
        output.textures_delta.clear();
        let texture = texture.unwrap();
        // Areas need an initial layout frame before their ordered paint lists are registered.
        let mut warm = ctx.run_ui(raw(), |ui| {
            let ctx = ui.ctx();
            for (id, order) in [
                ("gpu-photo", egui::Order::Background),
                ("gpu-metadata", egui::Order::Middle),
                ("gpu-strip", egui::Order::Foreground),
            ] {
                egui::Area::new(egui::Id::unique(id))
                    .order(order)
                    .fixed_pos(egui::Pos2::ZERO)
                    .show(ctx, |ui| {
                        ui.set_min_size(rect.size());
                    });
            }
        });
        for (id, deltas) in &warm.textures_delta.set {
            for delta in deltas {
                state
                    .renderer
                    .write()
                    .update_texture(&state.device, &state.queue, *id, delta);
            }
        }
        warm.textures_delta.clear();
        let mut backdrop = Backdrop::default();
        backdrop.set_state(Some(state.clone()));
        let mut output = ctx.run_ui(raw(), |ui| {
            let ctx = ui.ctx();
            egui::Area::new(egui::Id::unique("gpu-photo"))
                .order(egui::Order::Background)
                .fixed_pos(egui::Pos2::ZERO)
                .show(ctx, |ui| {
                    ui.set_min_size(rect.size());
                    ui.painter().rect_filled(rect, 0.0, Color32::BLUE);
                });
            egui::Area::new(egui::Id::unique("gpu-metadata"))
                .order(egui::Order::Middle)
                .fixed_pos(egui::Pos2::ZERO)
                .show(ctx, |ui| {
                    ui.set_min_size(rect.size());
                    ui.painter().rect_filled(
                        egui::Rect::from_min_max(egui::pos2(160.0, 20.0), egui::pos2(220.0, 24.0)),
                        0.0,
                        Color32::WHITE,
                    );
                });
            egui::Area::new(egui::Id::unique("gpu-strip"))
                .order(egui::Order::Foreground)
                .fixed_pos(egui::Pos2::ZERO)
                .show(ctx, |ui| {
                    ui.set_min_size(rect.size());
                    ui.painter().image(
                        texture.id(),
                        egui::Rect::from_min_max(egui::pos2(0.0, 96.0), egui::pos2(256.0, 128.0)),
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                });
            backdrop.update(ctx, true);
            egui::Area::new(egui::Id::unique("gpu-panel"))
                .order(egui::Order::Foreground)
                .fixed_pos(egui::Pos2::ZERO)
                .show(ctx, |ui| {
                    ui.set_min_size(rect.size());
                    ui.painter().rect_filled(
                        egui::Rect::from_min_max(egui::pos2(200.0, 0.0), egui::pos2(240.0, 128.0)),
                        0.0,
                        Color32::GREEN,
                    );
                });
        });
        output.textures_delta.clear();
        assert!(backdrop.texture().is_some());
        let output = &backdrop
            .gpu
            .as_ref()
            .unwrap()
            .targets
            .as_ref()
            .unwrap()
            .output;
        let buffer = state.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("backdrop-test-readback"),
            size: 1024 * 128,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = state
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            output.texture().as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(1024),
                    rows_per_image: Some(128),
                },
            },
            wgpu::Extent3d {
                width: 256,
                height: 128,
                depth_or_array_layers: 1,
            },
        );
        let submission = state.queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = tx.send(result);
            });
        state
            .device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(Duration::from_secs(20)),
            })
            .expect("GPU readback poll");
        rx.recv_timeout(Duration::from_secs(20))
            .expect("map callback")
            .expect("map buffer");
        let bytes = buffer.slice(..).get_mapped_range().unwrap();
        let pixel = |x: usize, y: usize| -> [u8; 4] {
            let offset = y * 1024 + x * 4;
            bytes[offset..offset + 4].try_into().unwrap()
        };
        let red = pixel(40, 115);
        let red_blur = pixel(40, 92);
        let white_blur = pixel(156, 22);
        let blue = pixel(220, 64);
        eprintln!(
            "red={red:?} red_blur={red_blur:?} white_blur={white_blur:?} panel_excluded={blue:?}"
        );
        assert!(
            red[0] > 200 && red[2] < 30,
            "filmstrip not captured: {red:?}"
        );
        assert!(
            red_blur[0] > 5 && red_blur[2] > 50,
            "filmstrip did not blur upward: {red_blur:?}"
        );
        assert!(
            white_blur[0] > 5 && white_blur[1] > 5 && white_blur[2] > 150,
            "metadata did not blur outward: {white_blur:?}"
        );
        assert!(
            blue[2] > 200 && blue[1] < 30,
            "panel contaminated capture: {blue:?}"
        );
        drop(bytes);
        buffer.unmap();
        backdrop.clear();
        assert!(backdrop.texture().is_none());
    }
}
