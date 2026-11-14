//! Opt-in, bounded input diagnostics. No photo paths or image content are logged.
use std::{
    fmt,
    fs::{File, OpenOptions},
    io::Write,
    sync::{Mutex, OnceLock},
};

struct Trace {
    file: File,
    remaining: usize,
}

pub(crate) fn record(message: fmt::Arguments<'_>) {
    static TRACE: OnceLock<Option<Mutex<Trace>>> = OnceLock::new();
    let trace = TRACE.get_or_init(|| {
        let path = std::env::var_os("ATOMIMAGEVIEWER_INPUT_TRACE")?;
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)
            .ok()?;
        Some(Mutex::new(Trace {
            file,
            remaining: 200,
        }))
    });
    if let Some(trace) = trace
        && let Ok(mut trace) = trace.lock()
        && trace.remaining > 0
    {
        trace.remaining -= 1;
        let _ = writeln!(trace.file, "{message}");
    }
}
