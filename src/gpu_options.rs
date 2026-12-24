//! Keep DX12's eagerly allocated descriptor heap proportional to a photo viewer.
use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup};
use std::sync::Arc;

const DX12_BINDING_BUDGET: u32 = 4096;

fn configure_limits(
    limits: &mut wgpu::Limits,
    backend: wgpu::Backend,
    supported: u32,
    budget: u32,
) {
    if backend == wgpu::Backend::Dx12 {
        // wgpu defaults to one million live non-sampler descriptors. This setting
        // directly sizes the initial DX12 heap, not the texture dimensions or DPI.
        limits.max_non_sampler_bindings = budget.min(supported);
    }
}

#[cfg(windows)]
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub(crate) struct RendererHistory {
    version: String,
    gl: Option<RendererSample>,
    dx12: Option<RendererSample>,
}

#[cfg(windows)]
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
struct RendererSample {
    adapter: String,
    millis: u64,
    count: u8,
}

#[cfg(windows)]
impl RendererHistory {
    pub(crate) fn prefers_directx(&self) -> bool {
        self.version == env!("ATOM_BUILD_VERSION")
            && self
                .gl
                .as_ref()
                .zip(self.dx12.as_ref())
                .is_some_and(|(gl, dx)| {
                    gl.count >= 2 && dx.count >= 2 && dx.millis.saturating_add(40) < gl.millis
                })
    }

    pub(crate) fn observe(
        &mut self,
        info: &wgpu::AdapterInfo,
        elapsed: std::time::Duration,
    ) -> bool {
        if !matches!(info.backend, wgpu::Backend::Gl | wgpu::Backend::Dx12) {
            return false;
        }
        let directx = info.backend == wgpu::Backend::Dx12;
        if uses_software_renderer(info) {
            // Software DirectX can open a window quickly while using CPU to render it.
            // Remove an obsolete hardware measurement if the selected adapter changed.
            return directx && self.dx12.take().is_some();
        }
        let adapter = format!(
            "{:x}:{:x}:{}:{}:{}",
            info.vendor, info.device, info.name, info.driver, info.driver_info
        );
        let sample = if directx { &self.dx12 } else { &self.gl };
        if self.version != env!("ATOM_BUILD_VERSION")
            || sample
                .as_ref()
                .is_some_and(|sample| sample.adapter != adapter)
        {
            *self = Self {
                version: env!("ATOM_BUILD_VERSION").into(),
                ..Self::default()
            };
        }
        let millis = elapsed.as_millis().min(u128::from(u64::MAX)) as u64;
        let sample = if directx {
            &mut self.dx12
        } else {
            &mut self.gl
        };
        match sample {
            Some(sample) if sample.count < 3 => {
                // Three observations suffice. Keep the fastest to limit interference
                // from cold caches and other processes without writing on every launch.
                sample.millis = sample.millis.min(millis);
                sample.count += 1;
                true
            }
            Some(_) => false,
            None => {
                *sample = Some(RendererSample {
                    adapter,
                    millis,
                    count: 1,
                });
                true
            }
        }
    }
}

#[cfg(windows)]
pub(crate) fn uses_software_renderer(info: &wgpu::AdapterInfo) -> bool {
    info.device_type == wgpu::DeviceType::Cpu
        || info
            .name
            .eq_ignore_ascii_case("Microsoft Basic Render Driver")
}

#[cfg(windows)]
pub fn selected_backend(
    preference: crate::settings::RendererPreference,
    env: Option<&str>,
) -> wgpu::Backends {
    use crate::settings::RendererPreference;
    match env {
        Some("dx12") => wgpu::Backends::DX12,
        Some("gl") => wgpu::Backends::GL,
        _ => match preference {
            RendererPreference::DirectX12 => wgpu::Backends::DX12,
            _ => wgpu::Backends::GL,
        },
    }
}

#[cfg(not(windows))]
pub fn selected_backend(
    preference: crate::settings::RendererPreference,
    env: Option<&str>,
) -> wgpu::Backends {
    if cfg!(target_os = "macos") {
        wgpu::Backends::METAL
    } else {
        use crate::settings::RendererPreference;
        // Automatic still includes GLES for environments such as WSLg.
        let auto = wgpu::Backends::VULKAN | wgpu::Backends::GL;
        match env {
            Some("vulkan") => wgpu::Backends::VULKAN,
            Some("gl") => wgpu::Backends::GL,
            Some("auto") => auto,
            _ => match preference {
                RendererPreference::Vulkan => wgpu::Backends::VULKAN,
                RendererPreference::OpenGL => wgpu::Backends::GL,
                _ => auto,
            },
        }
    }
}

pub fn should_fallback(
    preference: crate::settings::RendererPreference,
    renderer_override: bool,
    benchmark_override: bool,
    fallback_marker: bool,
    created: bool,
    failed: bool,
) -> bool {
    use crate::settings::RendererPreference;
    let can_retry = (cfg!(windows) && preference == RendererPreference::Auto)
        || (cfg!(target_os = "linux")
            && matches!(
                preference,
                RendererPreference::Vulkan | RendererPreference::OpenGL
            ));
    can_retry && !renderer_override && !benchmark_override && !fallback_marker && !created && failed
}

pub fn fallback_command(
    executable: &std::path::Path,
    args: &[std::ffi::OsString],
    primary_directx: bool,
) -> std::process::Command {
    let mut command = std::process::Command::new(executable);
    command
        .args(args)
        .env(
            "ATOMIMAGEVIEWER_RENDERER",
            if cfg!(windows) {
                if primary_directx { "gl" } else { "dx12" }
            } else {
                "auto"
            },
        )
        .env("ATOMIMAGEVIEWER_RENDERER_FALLBACK", "1");
    command
}

pub fn configuration(
    preference: crate::settings::RendererPreference,
    auto_directx: bool,
) -> WgpuConfiguration {
    let mut configuration = WgpuConfiguration::default();
    if let WgpuSetup::CreateNew(setup) = &mut configuration.wgpu_setup {
        let override_backend = std::env::var("ATOMIMAGEVIEWER_RENDERER").ok();
        let learned_directx = cfg!(windows)
            && auto_directx
            && preference == crate::settings::RendererPreference::Auto
            && override_backend.is_none();
        setup.instance_descriptor.backends = selected_backend(
            preference,
            if learned_directx {
                Some("dx12")
            } else {
                override_backend.as_deref()
            },
        );
        #[cfg(windows)]
        if learned_directx {
            setup.native_adapter_selector = Some(Arc::new(|adapters, surface| {
                adapters
                    .iter()
                    .filter(|adapter| {
                        !uses_software_renderer(&adapter.get_info())
                            && surface.is_none_or(|surface| adapter.is_surface_supported(surface))
                    })
                    .max_by_key(|adapter| match adapter.get_info().device_type {
                        wgpu::DeviceType::DiscreteGpu => 2,
                        wgpu::DeviceType::IntegratedGpu => 1,
                        _ => 0,
                    })
                    .cloned()
                    .ok_or_else(|| "No hardware DirectX adapter is available".to_owned())
            }));
        }
        #[cfg(feature = "benchmark-backends")]
        configure_benchmark_backend(setup);
        let original = setup.device_descriptor.clone();
        let budget = binding_budget();
        setup.device_descriptor = Arc::new(move |adapter| {
            let mut descriptor = original(adapter);
            configure_limits(
                &mut descriptor.required_limits,
                adapter.get_info().backend,
                adapter.limits().max_non_sampler_bindings,
                budget,
            );
            descriptor
        });
    }
    configuration
}

// Only compiled into the explicitly requested experimental build. A missing or
// invalid choice is an error rather than a silently mislabeled benchmark.
#[cfg(feature = "benchmark-backends")]
fn configure_benchmark_backend(setup: &mut eframe::egui_wgpu::WgpuSetupCreateNew) {
    let Ok(choice) = std::env::var("ATOMIMAGEVIEWER_BENCH_BACKEND") else {
        return;
    };
    let (backend, software) =
        parse_backend(&choice).unwrap_or_else(|| panic!("Unsupported benchmark backend: {choice}"));
    setup.instance_descriptor.backends = backend;
    if software {
        setup.native_adapter_selector = Some(Arc::new(|adapters, surface| {
            adapters
                .iter()
                .find(|adapter| {
                    adapter.get_info().device_type == wgpu::DeviceType::Cpu
                        && surface.is_none_or(|surface| adapter.is_surface_supported(surface))
                })
                .cloned()
                .ok_or_else(|| "No surface-compatible CPU software adapter available".to_owned())
        }));
    }
}

#[cfg(feature = "benchmark-backends")]
fn parse_backend(choice: &str) -> Option<(wgpu::Backends, bool)> {
    match choice {
        "dx12" => Some((wgpu::Backends::DX12, false)),
        "vulkan" => Some((wgpu::Backends::VULKAN, false)),
        "gl" => Some((wgpu::Backends::GL, false)),
        "software-dx12" => Some((wgpu::Backends::DX12, true)),
        "software-vulkan" => Some((wgpu::Backends::VULKAN, true)),
        "software-gl" => Some((wgpu::Backends::GL, true)),
        _ => None,
    }
}

fn binding_budget() -> u32 {
    // The old allocation remains selectable only in diagnostic builds, so the
    // same binary can isolate this knob from the duplicate-request fix in A/B.
    #[cfg(feature = "startup-profiling")]
    if std::env::var("ATOMIMAGEVIEWER_BENCH_DX12_BINDINGS").as_deref() == Ok("1000000") {
        return 1_000_000;
    }
    DX12_BINDING_BUDGET
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn auto_prefers_faster_hardware_and_discards_software_directx() {
        use std::time::Duration;
        let gl = wgpu::AdapterInfo::new(wgpu::DeviceType::DiscreteGpu, wgpu::Backend::Gl);
        let mut dx = wgpu::AdapterInfo::new(wgpu::DeviceType::DiscreteGpu, wgpu::Backend::Dx12);
        let mut history = RendererHistory::default();
        let gl_time = Duration::from_millis(240);
        let dx_time = Duration::from_millis(150);
        for _ in 0..2 {
            assert!(history.observe(&gl, gl_time));
        }
        assert!(history.observe(&dx, dx_time));
        assert!(!history.prefers_directx());
        assert!(history.observe(&dx, dx_time));
        assert!(history.prefers_directx());

        dx.name = "Microsoft Basic Render Driver".into();
        assert!(history.observe(&dx, Duration::ZERO));
        assert!(!history.prefers_directx());
        assert!(!history.observe(&dx, Duration::ZERO));
    }

    #[cfg(feature = "benchmark-backends")]
    #[test]
    fn benchmark_backend_choices_are_explicit() {
        assert_eq!(parse_backend("dx12"), Some((wgpu::Backends::DX12, false)));
        assert_eq!(
            parse_backend("vulkan"),
            Some((wgpu::Backends::VULKAN, false))
        );
        assert_eq!(parse_backend("gl"), Some((wgpu::Backends::GL, false)));
        assert_eq!(
            parse_backend("software-dx12"),
            Some((wgpu::Backends::DX12, true))
        );
        assert_eq!(
            parse_backend("software-vulkan"),
            Some((wgpu::Backends::VULKAN, true))
        );
        assert_eq!(
            parse_backend("software-gl"),
            Some((wgpu::Backends::GL, true))
        );
        assert_eq!(parse_backend("cpu"), None);
    }

    #[cfg(windows)]
    #[test]
    fn selection_and_restart_guards() {
        use crate::settings::RendererPreference as P;
        assert_eq!(selected_backend(P::Auto, None), wgpu::Backends::GL);
        assert_eq!(selected_backend(P::OpenGL, None), wgpu::Backends::GL);
        assert_eq!(selected_backend(P::DirectX12, None), wgpu::Backends::DX12);
        assert_eq!(
            selected_backend(P::Auto, Some("dx12")),
            wgpu::Backends::DX12
        );
        assert_eq!(
            selected_backend(P::DirectX12, Some("gl")),
            wgpu::Backends::GL
        );
        assert!(should_fallback(P::Auto, false, false, false, false, true));
        assert!(!should_fallback(
            P::OpenGL,
            false,
            false,
            false,
            false,
            true
        ));
        assert!(!should_fallback(
            P::DirectX12,
            false,
            false,
            false,
            false,
            true
        ));
        for flags in [
            (true, false, false, false, true),
            (false, true, false, false, true),
            (false, false, true, false, true),
            (false, false, false, true, true),
            (false, false, false, false, false),
        ] {
            assert!(!should_fallback(
                P::Auto,
                flags.0,
                flags.1,
                flags.2,
                flags.3,
                flags.4
            ));
        }
        let args = vec![
            std::ffi::OsString::from("--slideshow"),
            std::ffi::OsString::from(r"C:\my photos\image.jpg"),
        ];
        let command = fallback_command(std::path::Path::new("viewer.exe"), &args, false);
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            args.iter().map(|a| a.as_os_str()).collect::<Vec<_>>()
        );
        let env = command.get_envs().collect::<Vec<_>>();
        assert!(
            env.iter()
                .any(|(key, value)| *key == "ATOMIMAGEVIEWER_RENDERER"
                    && *value == Some(std::ffi::OsStr::new("dx12")))
        );
        let command = fallback_command(std::path::Path::new("viewer.exe"), &args, true);
        assert!(command.get_envs().any(|(key, value)| {
            key == "ATOMIMAGEVIEWER_RENDERER" && value == Some(std::ffi::OsStr::new("gl"))
        }));
    }

    #[cfg(not(windows))]
    #[test]
    fn native_renderer_ignores_saved_windows_backend() {
        use crate::settings::RendererPreference as P;
        let expected = if cfg!(target_os = "macos") {
            wgpu::Backends::METAL
        } else {
            wgpu::Backends::VULKAN | wgpu::Backends::GL
        };
        assert_eq!(selected_backend(P::DirectX12, Some("dx12")), expected);
        assert!(!should_fallback(P::Auto, false, false, false, false, true));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_renderer_selection_retries_once_with_automatic_backends() {
        use crate::settings::RendererPreference as P;
        let auto = wgpu::Backends::VULKAN | wgpu::Backends::GL;
        assert_eq!(P::selectable_options(), &[P::Auto, P::Vulkan, P::OpenGL]);
        assert_eq!(selected_backend(P::Auto, None), auto);
        assert_eq!(selected_backend(P::OpenGL, None), wgpu::Backends::GL);
        assert_eq!(selected_backend(P::Vulkan, None), wgpu::Backends::VULKAN);
        assert_eq!(selected_backend(P::Vulkan, Some("auto")), auto);
        assert_eq!(
            selected_backend(P::OpenGL, Some("vulkan")),
            wgpu::Backends::VULKAN
        );
        for preference in [P::Vulkan, P::OpenGL] {
            assert!(should_fallback(
                preference, false, false, false, false, true
            ));
            assert!(!should_fallback(preference, true, false, true, false, true));
            assert!(!should_fallback(
                preference, false, false, false, true, true
            ));
        }
    }

    #[test]
    fn old_settings_default_to_auto() {
        let settings: crate::settings::Settings =
            serde_json::from_str(r#"{"fullscreen":false}"#).unwrap();
        assert_eq!(settings.renderer, crate::settings::RendererPreference::Auto);
        let migrated: crate::settings::Settings =
            serde_json::from_str(r#"{"fullscreen":false,"renderer":"Angle"}"#).unwrap();
        assert_eq!(
            migrated.renderer,
            crate::settings::RendererPreference::DirectX11
        );
        for value in [
            crate::settings::RendererPreference::Auto,
            crate::settings::RendererPreference::OpenGL,
            crate::settings::RendererPreference::DirectX12,
            crate::settings::RendererPreference::DirectX11,
            crate::settings::RendererPreference::Vulkan,
        ] {
            let json = serde_json::to_string(&value).unwrap();
            assert_eq!(
                serde_json::from_str::<crate::settings::RendererPreference>(&json).unwrap(),
                value
            );
        }
    }

    #[test]
    fn dx12_budget_changes_only_descriptor_capacity_and_respects_adapter_limit() {
        let original = wgpu::Limits {
            max_texture_dimension_2d: 8192,
            ..Default::default()
        };
        let mut actual = original.clone();
        configure_limits(
            &mut actual,
            wgpu::Backend::Dx12,
            1_000_000,
            DX12_BINDING_BUDGET,
        );
        let expected = wgpu::Limits {
            max_non_sampler_bindings: 4096,
            ..original.clone()
        };
        assert_eq!(actual, expected);
        configure_limits(&mut actual, wgpu::Backend::Dx12, 2048, DX12_BINDING_BUDGET);
        assert_eq!(actual.max_non_sampler_bindings, 2048);
        let mut other = original.clone();
        configure_limits(
            &mut other,
            wgpu::Backend::Vulkan,
            1_000_000,
            DX12_BINDING_BUDGET,
        );
        assert_eq!(other, original);
    }
}
