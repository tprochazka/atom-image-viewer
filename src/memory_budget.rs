use std::sync::mpsc::{self, Receiver, SyncSender};
use std::time::{Duration, Instant};

const MIB: usize = 1024 * 1024;
pub(crate) const BASE_BUDGET: usize = 96 * MIB;
const MIN_BUDGET: usize = 32 * MIB;
const SAMPLE_INTERVAL: Duration = Duration::from_secs(2);

type AdapterKey = (u32, u32);

#[derive(Clone, Copy, Debug)]
pub(crate) struct Snapshot {
    pub total_ram: u64,
    pub available_ram: u64,
    pub memory_load: u32,
    pub gpu: Option<GpuMemory>,
    pub sampled_at: Instant,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct GpuMemory {
    pub budget: u64,
    pub usage: u64,
}

struct Worker {
    requests: SyncSender<AdapterKeyOption>,
    responses: Receiver<(AdapterKeyOption, Option<Snapshot>)>,
}
type AdapterKeyOption = Option<AdapterKey>;

pub(crate) struct Monitor {
    worker: Option<Worker>,
    last_requested: Option<Instant>,
    adapter: AdapterKeyOption,
    pub last_snapshot: Option<Snapshot>,
    budget: usize,
}

impl Default for Monitor {
    fn default() -> Self {
        Self {
            worker: None,
            last_requested: None,
            adapter: None,
            last_snapshot: None,
            budget: BASE_BUDGET,
        }
    }
}

impl Monitor {
    #[cfg(test)]
    pub(crate) fn is_started(&self) -> bool {
        self.worker.is_some()
    }
    pub fn update(
        &mut self,
        ctx: &eframe::egui::Context,
        adapter: AdapterKeyOption,
        cache_used: usize,
        manual_limit: Option<usize>,
    ) -> usize {
        if self.worker.is_none() {
            self.worker = Some(start_worker(ctx.clone()));
        }
        if self.adapter != adapter {
            self.adapter = adapter;
            self.last_snapshot = None;
            self.last_requested = None;
        }
        let worker = self.worker.as_ref().expect("worker initialized");
        while let Ok((sample_adapter, snapshot)) = worker.responses.try_recv() {
            if sample_adapter == adapter {
                self.last_snapshot = snapshot;
                self.budget = choose_budget(snapshot, cache_used, manual_limit, self.budget, true);
            }
        }
        // Apply a changed manual cap immediately, without allowing growth between samples.
        self.budget = choose_budget(
            self.last_snapshot
                .filter(|s| s.sampled_at.elapsed() <= Duration::from_secs(10)),
            cache_used,
            manual_limit,
            self.budget,
            false,
        );
        if self
            .last_requested
            .is_none_or(|t| t.elapsed() >= SAMPLE_INTERVAL)
            && worker.requests.try_send(adapter).is_ok()
        {
            self.last_requested = Some(Instant::now());
        }
        // Use the redraws that already happen while browsing. An idle canvas
        // should not wake just to sample an unchanged thumbnail cache.
        self.budget
    }
}

fn choose_budget(
    snapshot: Option<Snapshot>,
    cache_used: usize,
    manual: Option<usize>,
    previous: usize,
    allow_growth: bool,
) -> usize {
    let Some(s) = snapshot else {
        return previous
            .min(BASE_BUDGET)
            .min(manual.unwrap_or(BASE_BUDGET).clamp(MIN_BUDGET, 2048 * MIB));
    };
    let available = usize::try_from(s.available_ram).unwrap_or(usize::MAX);
    let critical = available < 1024 * MIB || s.memory_load > 90;
    let mut target = if critical {
        (available / 32).clamp(MIN_BUDGET, BASE_BUDGET)
    } else if let Some(limit) = manual {
        // Manual is an upper bound, not a reservation. Keep RAM headroom too.
        limit
            .clamp(MIN_BUDGET, 2048 * MIB)
            .min((available / 8).max(MIN_BUDGET))
    } else {
        (available / 32).clamp(BASE_BUDGET, 512 * MIB)
    };
    if let Some(gpu) = s.gpu {
        let gpu_target = if gpu.usage > gpu.budget {
            MIN_BUDGET
        } else {
            let headroom =
                usize::try_from(gpu.budget.saturating_sub(gpu.usage)).unwrap_or(usize::MAX);
            cache_used.saturating_add(headroom) / 8
        };
        target = target.min(gpu_target.max(MIN_BUDGET));
    } else {
        target = target.min(256 * MIB);
    }
    target = target.min(manual.unwrap_or(2048 * MIB).clamp(MIN_BUDGET, 2048 * MIB));
    target.min(previous.saturating_add(if allow_growth { 64 * MIB } else { 0 }))
}

fn start_worker(ctx: eframe::egui::Context) -> Worker {
    let (request_tx, request_rx) = mpsc::sync_channel(1);
    let (response_tx, response_rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        while let Ok(adapter) = request_rx.recv() {
            let result = query_memory(adapter);
            if response_tx.try_send((adapter, result)).is_ok() {
                ctx.request_repaint();
            }
        }
    });
    Worker {
        requests: request_tx,
        responses: response_rx,
    }
}

#[cfg(windows)]
fn query_memory(adapter: AdapterKeyOption) -> Option<Snapshot> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut memory = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // The Windows API fills the initialized structure synchronously on this worker thread.
    unsafe {
        GlobalMemoryStatusEx(&mut memory).ok()?;
    }
    Some(Snapshot {
        total_ram: memory.ullTotalPhys,
        available_ram: memory.ullAvailPhys,
        memory_load: memory.dwMemoryLoad,
        gpu: query_gpu(adapter),
        sampled_at: Instant::now(),
    })
}

#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "macos")]
mod macos;

#[cfg(not(windows))]
fn query_memory(_adapter: AdapterKeyOption) -> Option<Snapshot> {
    #[cfg(target_os = "linux")]
    let sample = linux::physical_memory();
    #[cfg(target_os = "macos")]
    let sample = macos::physical_memory().ok();
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let sample: Option<(u64, u64)> = None;
    let (total_ram, available_ram) = sample?;
    if total_ram == 0 || available_ram > total_ram {
        return None;
    }
    let used = u128::from(total_ram - available_ram);
    Some(Snapshot {
        total_ram,
        available_ram,
        memory_load: (used * 100 / u128::from(total_ram)) as u32,
        gpu: None,
        sampled_at: Instant::now(),
    })
}

#[cfg(windows)]
fn query_gpu(key: AdapterKeyOption) -> Option<GpuMemory> {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO,
        IDXGIAdapter3, IDXGIFactory1,
    };
    use windows::core::Interface;
    let (vendor, device) = key?;
    if vendor == 0 {
        return None;
    }
    // Match exactly one adapter: duplicate vendor/device pairs cannot be distinguished safely.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let mut matches = Vec::new();
        let mut index = 0;
        while let Ok(adapter) = factory.EnumAdapters1(index) {
            let desc = adapter.GetDesc1().ok()?;
            if desc.VendorId == vendor && (device == 0 || desc.DeviceId == device) {
                matches.push(adapter);
            }
            index += 1;
        }
        if matches.len() != 1 {
            return None;
        }
        let adapter: IDXGIAdapter3 = matches.pop()?.cast().ok()?;
        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        adapter
            .QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info)
            .ok()?;
        Some(GpuMemory {
            budget: info.Budget,
            usage: info.CurrentUsage,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sampling_does_not_schedule_a_periodic_redraw() {
        let ctx = eframe::egui::Context::default();
        let (repaint_tx, repaint_rx) = mpsc::channel();
        ctx.set_request_repaint_callback(move |request| {
            repaint_tx.send(request.delay).unwrap();
        });
        let (requests, requests_rx) = mpsc::sync_channel(1);
        let (_responses_tx, responses) = mpsc::sync_channel(1);
        let mut monitor = Monitor {
            worker: Some(Worker {
                requests,
                responses,
            }),
            ..Monitor::default()
        };

        assert_eq!(monitor.update(&ctx, None, 100, None), BASE_BUDGET);
        assert_eq!(requests_rx.try_recv(), Ok(None));
        assert!(repaint_rx.try_recv().is_err());
    }

    fn snap(available: usize, load: u32, gpu: Option<GpuMemory>) -> Option<Snapshot> {
        Some(Snapshot {
            total_ram: 32 * 1024 * MIB as u64,
            available_ram: available as u64,
            memory_load: load,
            gpu,
            sampled_at: Instant::now(),
        })
    }
    fn gpu(budget: usize, usage: usize) -> Option<GpuMemory> {
        Some(GpuMemory {
            budget: budget as u64,
            usage: usage as u64,
        })
    }
    #[test]
    fn policy_bounds_and_pressure() {
        let large = snap(32 * 1024 * MIB, 20, gpu(8 * 1024 * MIB, 0));
        assert_eq!(choose_budget(large, 0, None, BASE_BUDGET, true), 160 * MIB);
        assert_eq!(choose_budget(large, 0, None, 512 * MIB, true), 512 * MIB);
        assert_eq!(
            choose_budget(snap(512 * MIB, 95, None), 0, None, 512 * MIB, true),
            MIN_BUDGET
        );
        assert_eq!(
            choose_budget(snap(0, 100, None), 0, None, BASE_BUDGET, true),
            MIN_BUDGET
        );
        assert_eq!(
            choose_budget(large, 0, Some(48 * MIB), 512 * MIB, true),
            48 * MIB
        );
        assert_eq!(
            choose_budget(snap(32 * 1024 * MIB, 20, None), 0, None, 512 * MIB, true),
            256 * MIB
        );
        assert_eq!(
            choose_budget(
                snap(32 * 1024 * MIB, 20, gpu(100 * MIB, 101 * MIB)),
                512 * MIB,
                Some(1024 * MIB),
                512 * MIB,
                true
            ),
            MIN_BUDGET
        );
        assert_eq!(choose_budget(None, 0, None, BASE_BUDGET, true), BASE_BUDGET);
        assert_eq!(
            choose_budget(large, 0, Some(1024 * MIB), 1024 * MIB, true),
            1024 * MIB
        );
        assert_eq!(
            choose_budget(large, 0, None, BASE_BUDGET, false),
            BASE_BUDGET
        );
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn native_ram_sample_reports_coherent_physical_figures() {
        #[cfg(target_os = "macos")]
        macos::physical_memory().expect("native macOS memory query");
        let sample = query_memory(None).expect("native RAM counters");
        assert!(sample.total_ram > 0);
        assert!(sample.available_ram <= sample.total_ram);
        assert!(sample.memory_load <= 100);
    }

    #[test]
    #[ignore = "read-only host memory observation"]
    fn actual_memory_query() {
        let adapter = std::env::var("ATOM_TEST_ADAPTER").ok().and_then(|value| {
            let (vendor, device) = value.split_once(',')?;
            Some((vendor.trim().parse().ok()?, device.trim().parse().ok()?))
        });
        let sample = query_memory(adapter).expect("memory query");
        eprintln!(
            "RAM total={} available={}; GPU={:?}",
            sample.total_ram, sample.available_ram, sample.gpu
        );
    }
}
