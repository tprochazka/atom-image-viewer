//! Opt-in CPU-side motion workload. UI calls are not GPU present events.
use crate::motion::{self, MotionSample, TransitionStyle};
use serde::Serialize;
use std::{
    fs::OpenOptions,
    io::Write,
    path::PathBuf,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

const WARMUP: f64 = 2.0;
const ZOOM_END: f64 = 8.0;
const FADE_END: f64 = 14.0;
const END: f64 = 20.0;

#[derive(Clone, Copy)]
pub struct Workload {
    pub sample: MotionSample,
    pub zoom_factor: f32,
    pub pan_fraction: [f32; 2],
    pub two_layers: bool,
}
#[derive(Serialize)]
struct Frame {
    sequence: u64,
    phase: &'static str,
    elapsed_ms: f64,
    unix_us: u128,
    qpc_ticks: i64,
    ui_cpu_ms: f64,
}
#[derive(Serialize)]
struct Report {
    schema: &'static str,
    timing_note: &'static str,
    pid: u32,
    qpc_frequency: i64,
    frames: Vec<Frame>,
}
pub struct Probe {
    output: PathBuf,
    start: Option<Instant>,
    frames: Vec<Frame>,
    finished: bool,
}
impl Probe {
    pub fn from_env() -> Option<Self> {
        let path = std::env::var_os("ATOM_MOTION_BENCH")?;
        if path.is_empty() {
            return None;
        }
        Some(Self {
            output: path.into(),
            start: None,
            frames: Vec::new(),
            finished: false,
        })
    }
    pub fn begin(
        &mut self,
        ready: bool,
        now: Instant,
        unix_us: u128,
        qpc_ticks: i64,
    ) -> Option<(Instant, f64, &'static str, u128, i64)> {
        if self.finished || !ready {
            return None;
        }
        let elapsed = now
            .duration_since(*self.start.get_or_insert(now))
            .as_secs_f64();
        let phase = phase(elapsed);
        Some((now, elapsed, phase, unix_us, qpc_ticks))
    }
    pub fn end(
        &mut self,
        started: Instant,
        elapsed: f64,
        phase: &'static str,
        unix_us: u128,
        qpc_ticks: i64,
    ) {
        self.frames.push(Frame {
            sequence: self.frames.len() as u64,
            phase,
            elapsed_ms: elapsed * 1000.0,
            unix_us,
            qpc_ticks,
            ui_cpu_ms: started.elapsed().as_secs_f64() * 1000.0,
        });
        if elapsed >= END {
            self.finished = true;
            let report = Report {
                schema: "atom-motion-ui-v1",
                timing_note: "UI CPU timings only; not GPU completion or compositor/display present",
                pid: std::process::id(),
                qpc_frequency: counter(true),
                frames: std::mem::take(&mut self.frames),
            };
            let result = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&self.output)
                .and_then(|mut file| {
                    serde_json::to_writer(&mut file, &report).map_err(std::io::Error::other)?;
                    file.write_all(b"\n")
                });
            if let Err(error) = result {
                eprintln!("motion benchmark report failed: {error}");
            }
        }
    }
    pub fn finished(&self) -> bool {
        self.finished
    }
    pub fn active(&self) -> bool {
        !self.finished
    }
}
#[cfg(windows)]
fn counter(frequency: bool) -> i64 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn QueryPerformanceCounter(value: *mut i64) -> i32;
        fn QueryPerformanceFrequency(value: *mut i64) -> i32;
    }
    let mut value = 0;
    unsafe {
        if frequency {
            QueryPerformanceFrequency(&mut value)
        } else {
            QueryPerformanceCounter(&mut value)
        };
    }
    value
}
#[cfg(not(windows))]
fn counter(_: bool) -> i64 {
    0
}
pub fn clock() -> (Instant, u128, i64) {
    let now = Instant::now();
    let qpc = counter(false);
    let unix_us = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros();
    (now, unix_us, qpc)
}
fn phase(t: f64) -> &'static str {
    if t < WARMUP {
        "warmup"
    } else if t < ZOOM_END {
        "zoom_pan"
    } else if t < FADE_END {
        "crossfade"
    } else if t < END {
        "slide"
    } else {
        "complete"
    }
}
pub fn workload(t: f64) -> Workload {
    let (style, progress, two_layers) = if (ZOOM_END..FADE_END).contains(&t) {
        (
            TransitionStyle::CrossFade,
            ((t - ZOOM_END) % 1.0) as f32,
            true,
        )
    } else if (FADE_END..END).contains(&t) {
        (TransitionStyle::Slide, ((t - FADE_END) % 1.0) as f32, true)
    } else {
        (TransitionStyle::None, 1.0, false)
    };
    let a = if (WARMUP..ZOOM_END).contains(&t) {
        ((t - WARMUP) * std::f64::consts::TAU / 3.0) as f32
    } else {
        0.0
    };
    Workload {
        sample: motion::sample(style, progress, 1, false, false),
        zoom_factor: 1.0 + 0.25 * (1.0 - a.cos()),
        pan_fraction: [0.08 * a.sin(), 0.05 * (2.0 * a).sin()],
        two_layers,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn phases_and_workload_are_deterministic() {
        assert_eq!(phase(0.0), "warmup");
        assert_eq!(phase(2.0), "zoom_pan");
        assert_eq!(phase(8.0), "crossfade");
        assert_eq!(phase(14.0), "slide");
        assert_eq!(phase(20.0), "complete");
        let a = workload(9.5);
        assert!(a.two_layers);
        assert_eq!(a.sample, workload(9.5).sample);
        assert!(workload(14.5).sample.opaque_planes);
        assert!(!workload(3.5).two_layers);
    }
}
