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

pub fn configuration() -> WgpuConfiguration {
    let mut configuration = WgpuConfiguration::default();
    if let WgpuSetup::CreateNew(setup) = &mut configuration.wgpu_setup {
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
