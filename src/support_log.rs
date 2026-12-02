use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex, Once, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use time::{Date, UtcDateTime, macros::format_description};

static ENABLED: AtomicBool = AtomicBool::new(false);
static PHOTO_NAMES: AtomicBool = AtomicBool::new(false);
static WRITE_FAILED: AtomicBool = AtomicBool::new(false);
static WORKER: Mutex<Option<Worker>> = Mutex::new(None);
static DIRECTORY: OnceLock<PathBuf> = OnceLock::new();
static PANIC_HOOK: Once = Once::new();
const RETAIN_DAYS: i64 = 3;

#[derive(Clone, Copy)]
pub(crate) enum Level {
    Info,
    Warn,
    Error,
}

pub(crate) struct DeleteTiming {
    id: u64,
    started: Instant,
    previous: Instant,
}

impl DeleteTiming {
    pub(crate) fn start(origin: &'static str) -> Option<Self> {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        if !ENABLED.load(Ordering::Relaxed) {
            return None;
        }
        let now = Instant::now();
        let mut timing = Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            started: now,
            previous: now,
        };
        timing.mark("requested", origin);
        Some(timing)
    }

    pub(crate) fn mark(&mut self, phase: &'static str, detail: impl std::fmt::Display) {
        let now = Instant::now();
        let total = (now - self.started).as_millis();
        let step = (now - self.previous).as_millis();
        self.previous = now;
        record(
            if step >= 1_000 {
                Level::Warn
            } else {
                Level::Info
            },
            "Delete",
            || {
                format!(
                    "delete={} {phase} (+{step} ms, total {total} ms) {detail}",
                    self.id
                )
            },
        );
    }
}

struct Record {
    at: UtcDateTime,
    level: Level,
    area: &'static str,
    message: String,
}

struct Worker {
    sender: SyncSender<Record>,
    thread: JoinHandle<()>,
}

pub(crate) fn directory() -> PathBuf {
    crate::settings::Settings::path().with_file_name("logs")
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
pub(crate) fn open_directory() -> io::Result<()> {
    let path = directory();
    fs::create_dir_all(&path)?;
    #[cfg(windows)]
    {
        std::process::Command::new("explorer.exe")
            .arg(path)
            .spawn()?;
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        use gio::prelude::FileExt;
        let uri = gio::File::for_path(path).uri();
        gio::AppInfo::launch_default_for_uri(&uri, None::<&gio::AppLaunchContext>)
            .map_err(io::Error::other)
    }
    #[cfg(target_os = "macos")]
    {
        objc2::rc::autoreleasepool(|_| {
            let url = objc2_foundation::NSURL::from_file_path(&path)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid folder URL"))?;
            if objc2_app_kit::NSWorkspace::sharedWorkspace().openURL(&url) {
                Ok(())
            } else {
                Err(io::Error::other("Finder could not open the folder"))
            }
        })
    }
}

pub(crate) fn write_failed() -> bool {
    WRITE_FAILED.load(Ordering::Relaxed)
}

pub(crate) fn photo_names_enabled() -> bool {
    ENABLED.load(Ordering::Acquire) && PHOTO_NAMES.load(Ordering::Acquire)
}

pub(crate) fn configure(enabled: bool, photo_names: bool) -> io::Result<()> {
    PHOTO_NAMES.store(enabled && photo_names, Ordering::Release);
    if !enabled {
        if ENABLED.load(Ordering::Acquire) {
            record(Level::Info, "Support", || {
                "Diagnostic logging disabled".into()
            });
        }
        ENABLED.store(false, Ordering::Release);
        return Ok(());
    }
    let mut worker = WORKER.lock().expect("support log worker");
    if worker.is_none() {
        let directory = DIRECTORY.get_or_init(directory).clone();
        let (sender, receiver) = mpsc::sync_channel(256);
        let thread = thread::Builder::new()
            .name("support-log".into())
            .spawn(move || write_records(&directory, receiver));
        WRITE_FAILED.store(thread.is_err(), Ordering::Relaxed);
        let thread = thread?;
        *worker = Some(Worker { sender, thread });
    }
    PANIC_HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic| {
            if ENABLED.load(Ordering::Acquire)
                && let Some(dir) = DIRECTORY.get()
            {
                let message = panic.location().map_or_else(
                    || "Rust panic".to_owned(),
                    |location| {
                        // A panic payload and absolute build paths can contain private data.
                        let source = location.file().rsplit(['/', '\\']).next().unwrap_or("?");
                        format!("Rust panic at {source}:{}", location.line())
                    },
                );
                let _ = append(dir, Record::new(Level::Error, "Crash", message));
            }
            previous(panic);
        }));
    });
    ENABLED.store(true, Ordering::Release);
    drop(worker);
    record(Level::Info, "Support", || {
        "Diagnostic logging enabled".into()
    });
    Ok(())
}

pub fn finish() {
    ENABLED.store(false, Ordering::Release);
    let worker = WORKER.lock().expect("support log worker").take();
    if let Some(Worker { sender, thread }) = worker {
        drop(sender);
        let _ = thread.join();
    } else {
        // Preserve the no-I/O startup path for profiles with logging off.
        let _ = prune(&directory(), UtcDateTime::now().date());
    }
}

pub(crate) fn record(level: Level, area: &'static str, message: impl FnOnce() -> String) {
    if !ENABLED.load(Ordering::Acquire) {
        return;
    }
    if let Some(worker) = WORKER.lock().expect("support log worker").as_ref() {
        let _ = worker.sender.try_send(Record::new(level, area, message()));
    }
}

pub(crate) fn record_photo_name(
    policy: &std::sync::RwLock<crate::privacy::PrivacySnapshot>,
    path: &Path,
    request: u64,
) {
    if !photo_names_enabled() || path.file_name().is_none() {
        return;
    }
    let Ok(snapshot) = policy.read().map(|current| current.clone()) else {
        return;
    };
    if !snapshot.check_public(path).unwrap_or(false) {
        return;
    }
    if let Ok(current) = policy.read()
        && crate::privacy::same_policy(&snapshot, &current)
        && photo_names_enabled()
        && let Some(name) = path.file_name()
    {
        record(Level::Info, "Media", || {
            format!("Photo {name:?} (request {request})")
        });
    }
}

pub(crate) fn phase_start(name: &str) -> Option<Instant> {
    (ENABLED.load(Ordering::Relaxed)
        && matches!(
            name,
            "native_options"
                | "viewer_construct"
                | "requested_path_resolve"
                | "requested_path_policy"
                | "media_load"
                | "media_source_metadata"
                | "reader_open_guess"
                | "decoder_create_orientation"
                | "jpeg_native_preview"
                | "pixel_decode"
                | "preview_resize"
                | "metadata_read"
                | "texture_register_cpu"
                | "delete_worker_stage"
                | "delete_library_guard"
                | "delete_library_select"
        ))
    .then(Instant::now)
}

pub(crate) fn delete_library_phase(
    name: &'static str,
    id: u64,
) -> crate::startup_profile::SpanGuard {
    record(Level::Info, "Delete", || {
        format!("{name}_started library={id}")
    });
    crate::startup_profile::span_request(name, id)
}

pub(crate) fn phase_finish(name: &str, request: Option<u64>, started: Instant) {
    let ms = started.elapsed().as_millis();
    if ms >= 100 || name.starts_with("delete_") || matches!(name, "media_load" | "viewer_construct")
    {
        record(
            if ms >= 1_000 {
                Level::Warn
            } else {
                Level::Info
            },
            if name.starts_with("delete_") {
                "Delete"
            } else if request.is_some() {
                "Media"
            } else {
                "Startup"
            },
            || match request {
                Some(id) if name.starts_with("delete_library_") => {
                    format!("{name}: {ms} ms (library={id})")
                }
                Some(id) => format!("{name}: {ms} ms (request {id})"),
                None => format!("{name}: {ms} ms"),
            },
        );
    }
}

impl Record {
    fn new(level: Level, area: &'static str, message: String) -> Self {
        Self {
            at: UtcDateTime::now(),
            level,
            area,
            message,
        }
    }

    fn line(&self) -> String {
        let level = match self.level {
            Level::Info => "INFO",
            Level::Warn => "WARN",
            Level::Error => "ERROR",
        };
        let at = self.at;
        format!(
            "{}T{:02}:{:02}:{:02}.{:03}Z {level}/{} [{}] {}\n",
            at.date(),
            at.hour(),
            at.minute(),
            at.second(),
            at.millisecond(),
            self.area,
            std::process::id(),
            self.message.replace(['\r', '\n'], " "),
        )
    }
}

fn daily_name(date: Date) -> String {
    format!("diagnostics-{date}.log")
}

fn append(dir: &Path, record: Record) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(daily_name(record.at.date())))?;
    file.write_all(record.line().as_bytes())
}

fn prune(dir: &Path, today: Date) -> io::Result<()> {
    let oldest = today
        .checked_sub(time::Duration::days(RETAIN_DAYS - 1))
        .unwrap_or(today);
    let entries = match fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        result => result?,
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let expired = name
            .to_str()
            .and_then(|s| s.strip_prefix("diagnostics-")?.strip_suffix(".log"))
            .filter(|s| s.len() == 10)
            .and_then(|s| Date::parse(s, &format_description!("[year]-[month]-[day]")).ok())
            .is_some_and(|date| date < oldest);
        if expired && entry.file_type().is_ok_and(|kind| kind.is_file()) {
            match fs::remove_file(entry.path()) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
    }
    Ok(())
}

fn write_records(dir: &Path, receiver: Receiver<Record>) {
    let mut last_pruned = None;
    loop {
        let today = UtcDateTime::now().date();
        if last_pruned != Some(today) {
            if let Err(error) = prune(dir, today) {
                eprintln!("Could not prune diagnostic logs: {}", error.kind());
            }
            last_pruned = Some(today);
        }
        match receiver.recv_timeout(Duration::from_secs(60)) {
            Ok(record) => {
                WRITE_FAILED.store(append(dir, record).is_err(), Ordering::Relaxed);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires an isolated default directory handler"]
    fn native_linux_log_folder_reaches_default_handler() {
        let marker = PathBuf::from(
            std::env::var_os("ATOMIMAGEVIEWER_TEST_DIRECTORY_RECEIPT")
                .expect("disposable directory handler required"),
        );
        let expected = directory();
        assert!(!expected.exists());
        open_directory().unwrap();
        assert!(expected.is_dir());
        let deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < deadline {
            match fs::read_to_string(&marker) {
                Ok(opened) => {
                    assert_eq!(Path::new(opened.trim_end_matches('\n')), expected);
                    return;
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    thread::sleep(Duration::from_millis(25));
                }
                Err(error) => panic!("read directory handler receipt: {error}"),
            }
        }
        panic!("default handler did not receive the log folder");
    }

    #[test]
    fn legacy_and_new_settings_leave_logging_off() {
        assert!(!crate::settings::Settings::default().support_logging);
        assert!(!crate::settings::Settings::default().support_log_photo_names);
        let settings: crate::settings::Settings = serde_json::from_str("{}").unwrap();
        assert!(!settings.support_logging);
        assert!(!settings.support_log_photo_names);
        let settings: crate::settings::Settings =
            serde_json::from_str(r#"{"support_logging":true}"#).unwrap();
        assert!(settings.support_logging);
    }

    #[test]
    fn writer_flushes_queued_events_on_normal_shutdown() {
        let temp = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::sync_channel(4);
        let dir = temp.path().to_owned();
        let worker = thread::spawn(move || write_records(&dir, rx));
        let event = Record::new(Level::Error, "Media", "Decode failed".into());
        let file = temp.path().join(daily_name(event.at.date()));
        tx.send(event).unwrap();
        drop(tx);
        worker.join().unwrap();
        assert!(fs::read_to_string(file).unwrap().contains("ERROR/Media"));
    }

    #[test]
    fn panic_hook_writes_location_without_private_payload() {
        const CHILD: &str = "ATOMIMAGEVIEWER_TEST_SUPPORT_PANIC_CHILD";
        if std::env::var_os(CHILD).is_some() {
            let root = directory().parent().unwrap().to_owned();
            let private = root.join("protected");
            fs::create_dir(&private).unwrap();
            let protected = private.join("protected-photo.jpg");
            let public = root.join("public-photo.jpg");
            fs::write(&public, []).unwrap();
            fs::write(&protected, []).unwrap();
            let config = crate::privacy::PrivacyConfig {
                protected_folders: vec![private],
                ..Default::default()
            };
            let policy = std::sync::RwLock::new(crate::privacy::snapshot(&config, true));
            configure(true, false).unwrap();
            record_photo_name(&policy, &public, 33);
            configure(true, true).unwrap();
            record_photo_name(&policy, &public, 34);
            record_photo_name(&policy, &protected, 35);
            let panic = std::panic::catch_unwind(|| panic!("demo-private-payload"));
            assert!(panic.is_err());
            finish();
            return;
        }
        let temp = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "support_log::tests::panic_hook_writes_location_without_private_payload",
            ])
            .env(CHILD, "1")
            .env("ATOMIMAGEVIEWER_CONFIG_DIR", temp.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let logs = fs::read_dir(temp.path().join("logs"))
            .unwrap()
            .map(|entry| fs::read_to_string(entry.unwrap().path()).unwrap())
            .collect::<String>();
        assert!(logs.contains("ERROR/Crash"));
        assert!(logs.contains("support_log.rs:"));
        assert!(!logs.contains("demo-private-payload"));
        assert!(logs.contains("Photo \"public-photo.jpg\" (request 34)"));
        assert!(!logs.contains("request 33"));
        assert!(!logs.contains("protected-photo.jpg"));
        assert!(!logs.contains(&temp.path().to_string_lossy().replace('\\', "\\\\")));
    }

    #[test]
    fn rotates_by_record_date_and_retains_only_three_days_of_own_logs() {
        let temp = tempfile::tempdir().unwrap();
        for day in 16..=19 {
            let at = UtcDateTime::new(
                Date::from_calendar_date(2026, time::Month::November, day).unwrap(),
                time::macros::time!(23:59:59.123456),
            );
            append(
                temp.path(),
                Record {
                    at,
                    level: Level::Warn,
                    area: "Media",
                    message: "Slow request\ncontinued".into(),
                },
            )
            .unwrap();
        }
        fs::write(temp.path().join("manual-2026-11-15.log"), "keep").unwrap();
        prune(temp.path(), time::macros::date!(2026 - 11 - 19)).unwrap();
        assert!(!temp.path().join("diagnostics-2026-11-16.log").exists());
        for day in 17..=19 {
            let line =
                fs::read_to_string(temp.path().join(format!("diagnostics-2026-11-{day}.log")))
                    .unwrap();
            assert!(line.starts_with(&format!("2026-11-{day}T23:59:59.123Z WARN/Media")));
            assert!(line.ends_with("Slow request continued\n"));
            assert_eq!(line.lines().count(), 1);
        }
        assert!(temp.path().join("manual-2026-11-15.log").is_file());
    }
}
