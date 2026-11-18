//! Opt-in, bounded startup diagnostics. No trace file is opened until shutdown.
use serde::Serialize;
use std::{
    path::PathBuf,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Instant,
};

const MAX_EVENTS: usize = 50_000;
static RECORDER: OnceLock<Option<Recorder>> = OnceLock::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static FRAMEWORK_SCOPES_ENABLED: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
mod clock {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn QueryPerformanceCounter(value: *mut i64) -> i32;
        fn QueryPerformanceFrequency(value: *mut i64) -> i32;
    }
    pub fn ticks() -> u64 {
        let mut n = 0;
        unsafe {
            QueryPerformanceCounter(&mut n);
        }
        n as u64
    }
    pub fn frequency() -> u64 {
        let mut n = 0;
        unsafe {
            QueryPerformanceFrequency(&mut n);
        }
        n as u64
    }
}
#[cfg(not(windows))]
mod clock {
    use std::sync::OnceLock;
    use std::time::Instant;
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    pub fn ticks() -> u64 {
        EPOCH.get_or_init(Instant::now).elapsed().as_nanos() as u64
    }
    pub fn frequency() -> u64 {
        1_000_000_000
    }
}

#[derive(Serialize)]
struct Event {
    name: String,
    target: String,
    phase: char,
    qpc_ticks: u64,
    since_entry_ms: f64,
    thread: String,
    scope_id: u64,
    request_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<f64>,
}
#[derive(Default)]
struct Buffer {
    events: Vec<Event>,
    dropped_count: u64,
}
struct Recorder {
    path: PathBuf,
    entry: u64,
    frequency: u64,
    // Kept as a monotonic reference for platforms without QPC and for clock diagnostics.
    _entry_instant: Instant,
    active: AtomicBool,
    buffer: Mutex<Buffer>,
}
#[derive(Serialize)]
struct Trace {
    schema_version: u32,
    pid: u32,
    main_qpc_ticks: u64,
    qpc_frequency: u64,
    framework_scopes_enabled: bool,
    events: Vec<Event>,
    dropped_count: u64,
}
impl Recorder {
    fn record(
        &self,
        name: &str,
        target: &str,
        phase: char,
        scope_id: u64,
        request_id: Option<u64>,
    ) {
        self.record_value(name, target, phase, scope_id, request_id, None);
    }
    fn record_value(
        &self,
        name: &str,
        target: &str,
        phase: char,
        scope_id: u64,
        request_id: Option<u64>,
        value: Option<f64>,
    ) {
        if !self.active.load(Ordering::Acquire) {
            return;
        }
        let ticks = clock::ticks();
        let mut buffer = self.buffer.lock().unwrap_or_else(|e| e.into_inner());
        if !self.active.load(Ordering::Relaxed) {
            return;
        }
        if buffer.events.len() >= MAX_EVENTS {
            buffer.dropped_count += 1;
            return;
        }
        buffer.events.push(Event {
            name: name.to_owned(),
            target: target.to_owned(),
            phase,
            qpc_ticks: ticks,
            since_entry_ms: ticks.saturating_sub(self.entry) as f64 * 1000.0
                / self.frequency as f64,
            thread: format!("{:?}", std::thread::current().id()),
            scope_id,
            request_id,
            value,
        });
    }
}
fn recorder() -> Option<&'static Recorder> {
    RECORDER.get().and_then(Option::as_ref)
}
fn id() -> u64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

/// Capture the main-entry timestamp and initialize only when the trace path is set.
pub fn init_from_env() {
    let entry = clock::ticks();
    let instant = Instant::now();
    let recorder = RECORDER.get_or_init(|| {
        std::env::var_os("ATOMIMAGEVIEWER_STARTUP_TRACE")
            .filter(|p| !p.is_empty())
            .map(|path| Recorder {
                path: path.into(),
                entry,
                frequency: clock::frequency(),
                _entry_instant: instant,
                active: AtomicBool::new(true),
                buffer: Mutex::new(Buffer::default()),
            })
    });
    if let Some(recorder) = recorder {
        recorder.record("main_entry", "application", 'i', 0, None);
        #[cfg(feature = "startup-profiling")]
        framework::install();
    }
}
pub fn mark(name: &'static str) {
    if let Some(r) = recorder() {
        r.record(name, "application", 'i', 0, None);
    }
}
pub fn mark_request(name: &'static str, request_id: u64) {
    if let Some(r) = recorder() {
        r.record(name, "application", 'i', 0, Some(request_id));
    }
}
/// Optional numeric frame evidence; no user paths or image pixels are recorded.
pub fn value(name: &'static str, value: f64) {
    if let Some(r) = recorder() {
        r.record_value(name, "application", 'i', 0, None, Some(value));
    }
}
pub struct SpanGuard {
    name: &'static str,
    scope_id: u64,
    request_id: Option<u64>,
    diagnostic_started: Option<Instant>,
}
pub fn span(name: &'static str) -> SpanGuard {
    make_span(name, None)
}
pub fn span_request(name: &'static str, request_id: u64) -> SpanGuard {
    make_span(name, Some(request_id))
}
fn make_span(name: &'static str, request_id: Option<u64>) -> SpanGuard {
    let scope_id = if let Some(r) = recorder() {
        let scope_id = id();
        r.record(name, "application", 'B', scope_id, request_id);
        scope_id
    } else {
        0
    };
    SpanGuard {
        name,
        scope_id,
        request_id,
        diagnostic_started: crate::support_log::phase_start(name),
    }
}
impl Drop for SpanGuard {
    fn drop(&mut self) {
        if let Some(started) = self.diagnostic_started {
            crate::support_log::phase_finish(self.name, self.request_id, started);
        }
        if self.scope_id != 0
            && let Some(r) = recorder()
        {
            r.record(
                self.name,
                "application",
                'E',
                self.scope_id,
                self.request_id,
            );
        }
    }
}
/// Freeze the trace and write it after the viewer has stopped.
pub fn finish() {
    if let Some(r) = recorder() {
        if !r.active.swap(false, Ordering::AcqRel) {
            return;
        }
        let mut b = r.buffer.lock().unwrap_or_else(|e| e.into_inner());
        let trace = Trace {
            schema_version: 1,
            pid: std::process::id(),
            main_qpc_ticks: r.entry,
            qpc_frequency: r.frequency,
            framework_scopes_enabled: FRAMEWORK_SCOPES_ENABLED.load(Ordering::Acquire),
            events: std::mem::take(&mut b.events),
            dropped_count: b.dropped_count,
        };
        drop(b);
        if let Err(error) = std::fs::File::create(&r.path)
            .and_then(|f| serde_json::to_writer(f, &trace).map_err(std::io::Error::other))
        {
            eprintln!("Could not write startup trace: {error}");
        }
    }
}

#[cfg(feature = "startup-profiling")]
mod framework {
    use super::*;
    use std::{collections::HashMap, fmt};
    use tracing::{
        Event as TracingEvent, Metadata, Subscriber,
        field::{Field, Visit},
        span::{Attributes, Id, Record},
    };
    struct SpanData {
        name: String,
        target: &'static str,
        refs: usize,
    }
    struct Collector {
        spans: Mutex<HashMap<u64, SpanData>>,
    }
    struct Message(Option<String>);
    impl Visit for Message {
        fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
            if field.name() == "message" {
                self.0 = Some(format!("{value:?}"));
            }
        }
    }
    impl Subscriber for Collector {
        fn enabled(&self, meta: &Metadata<'_>) -> bool {
            meta.is_span()
                && *meta.level() <= tracing::Level::INFO
                && ["eframe", "egui", "epaint", "wgpu"]
                    .iter()
                    .any(|prefix| meta.target().starts_with(prefix))
        }
        fn new_span(&self, attrs: &Attributes<'_>) -> Id {
            let meta = attrs.metadata();
            let mut name = meta.name().to_owned();
            if meta.name() == "function_scope" {
                let mut visitor = Message(None);
                attrs.record(&mut visitor);
                if let Some(message) = visitor.0 {
                    name = message;
                }
            }
            let id = id();
            self.spans.lock().unwrap_or_else(|e| e.into_inner()).insert(
                id,
                SpanData {
                    name,
                    target: meta.target(),
                    refs: 1,
                },
            );
            Id::from_u64(id)
        }
        fn record(&self, _: &Id, _: &Record<'_>) {}
        fn record_follows_from(&self, _: &Id, _: &Id) {}
        fn event(&self, _: &TracingEvent<'_>) {}
        fn enter(&self, id: &Id) {
            self.record_phase(id, 'B');
        }
        fn exit(&self, id: &Id) {
            self.record_phase(id, 'E');
        }
        fn clone_span(&self, id: &Id) -> Id {
            if let Some(span) = self
                .spans
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get_mut(&id.into_u64())
            {
                span.refs += 1;
            }
            id.clone()
        }
        fn try_close(&self, id: Id) -> bool {
            let mut spans = self.spans.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(span) = spans.get_mut(&id.into_u64()) {
                span.refs -= 1;
                if span.refs == 0 {
                    spans.remove(&id.into_u64());
                    return true;
                }
            }
            false
        }
    }
    impl Collector {
        fn record_phase(&self, id: &Id, phase: char) {
            let spans = self.spans.lock().unwrap_or_else(|e| e.into_inner());
            if let (Some(span), Some(recorder)) = (spans.get(&id.into_u64()), recorder()) {
                recorder.record(&span.name, span.target, phase, id.into_u64(), None);
            }
        }
    }
    pub(super) fn install() {
        if tracing::subscriber::set_global_default(Collector {
            spans: Mutex::new(HashMap::new()),
        })
        .is_ok()
        {
            FRAMEWORK_SCOPES_ENABLED.store(true, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn new_recorder() -> Recorder {
        Recorder {
            path: PathBuf::new(),
            entry: clock::ticks(),
            frequency: clock::frequency(),
            _entry_instant: Instant::now(),
            active: AtomicBool::new(true),
            buffer: Mutex::new(Buffer::default()),
        }
    }
    #[test]
    fn records_nested_ids_and_serializes_schema() {
        let r = new_recorder();
        r.record("outer", "application", 'B', 1, Some(7));
        r.record("inner", "application", 'B', 2, None);
        r.record("inner", "application", 'E', 2, None);
        r.record("outer", "application", 'E', 1, Some(7));
        let b = r.buffer.lock().unwrap();
        assert_eq!(
            b.events
                .iter()
                .map(|e| (e.phase, e.scope_id))
                .collect::<Vec<_>>(),
            vec![('B', 1), ('B', 2), ('E', 2), ('E', 1)]
        );
        assert!(
            b.events
                .windows(2)
                .all(|events| events[0].qpc_ticks <= events[1].qpc_ticks)
        );
        let json = serde_json::to_value(&b.events[0]).unwrap();
        assert_eq!(json["request_id"], 7);
        assert!(json["since_entry_ms"].as_f64().unwrap() >= 0.0);
    }
    #[test]
    fn buffer_is_bounded_and_freezes() {
        let r = new_recorder();
        for _ in 0..MAX_EVENTS + 2 {
            r.record("event", "application", 'i', 0, None);
        }
        r.active.store(false, Ordering::Release);
        r.record("late", "application", 'i', 0, None);
        let b = r.buffer.lock().unwrap();
        assert_eq!(b.events.len(), MAX_EVENTS);
        assert_eq!(b.dropped_count, 2);
    }
}
