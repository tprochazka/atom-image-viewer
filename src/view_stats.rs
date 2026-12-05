//! Asynchronous, count-only photo viewing statistics.
use crate::localization::{format as trf, text as tr};
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Statistics {
    version: u32,
    total: u64,
}

#[derive(Default)]
struct State {
    total: Option<u64>,
    pending: u64,
    error: Option<String>,
}

enum Command {
    Changed,
    Stop,
}

pub struct ViewStats {
    path: PathBuf,
    ctx: eframe::egui::Context,
    state: Arc<Mutex<State>>,
    worker: Option<(mpsc::Sender<Command>, JoinHandle<()>)>,
}

impl ViewStats {
    pub fn new(config_dir: PathBuf, ctx: eframe::egui::Context) -> Self {
        Self {
            path: config_dir.join("view-statistics.json"),
            ctx,
            state: Arc::default(),
            worker: None,
        }
    }

    fn start(&mut self) {
        if self.worker.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let path = self.path.clone();
        let state = Arc::clone(&self.state);
        let ctx = self.ctx.clone();
        match thread::Builder::new()
            .name("view-statistics".into())
            .spawn(move || {
                run(&path, &state, &ctx, &rx);
            }) {
            Ok(handle) => self.worker = Some((tx, handle)),
            Err(error) => self.state.lock().unwrap().error = Some(error.to_string()),
        }
    }

    pub fn total(&mut self) -> Option<u64> {
        self.start();
        self.state.lock().unwrap().total
    }

    pub fn record_view(&mut self) {
        self.record_views(1);
    }

    pub fn record_views(&mut self, count: u64) {
        if count == 0 {
            return;
        }
        self.start();
        {
            let mut state = self.state.lock().unwrap();
            state.pending = state.pending.saturating_add(count);
            if let Some(total) = &mut state.total {
                *total = total.saturating_add(count);
            }
        }
        if let Some((sender, _)) = &self.worker {
            let _ = sender.send(Command::Changed);
        }
    }

    pub fn take_error(&mut self) -> Option<String> {
        self.state.lock().unwrap().error.take()
    }

    pub(crate) fn finish(&mut self) {
        if let Some((sender, handle)) = self.worker.take() {
            let _ = sender.send(Command::Stop);
            let _ = handle.join();
        }
    }
}

impl Drop for ViewStats {
    fn drop(&mut self) {
        self.finish();
    }
}

fn parse(bytes: &[u8]) -> Option<u64> {
    let data: Statistics = serde_json::from_slice(bytes).ok()?;
    (data.version == 1).then_some(data.total)
}

fn backup_path(path: &Path) -> PathBuf {
    path.with_file_name("view-statistics.json.backup")
}

fn load(path: &Path) -> Result<u64, String> {
    let primary = std::fs::read(path);
    if let Ok(bytes) = &primary
        && let Some(total) = parse(bytes)
    {
        return Ok(total);
    } else if let Err(error) = &primary
        && error.kind() != std::io::ErrorKind::NotFound
    {
        return Err(trf(
            "could-not-load-statistics",
            &[("error", (error).to_string())],
        ));
    }
    let backup = std::fs::read(backup_path(path));
    if let Ok(bytes) = &backup
        && let Some(total) = parse(bytes)
    {
        return Ok(total);
    }
    if primary
        .as_ref()
        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        && backup
            .as_ref()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    {
        return Ok(0);
    }
    Err(tr("could-not-load-the-statistics-or-their-backup").into())
}

fn atomic_write(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    crate::files::persist_replacing(file, path, || Ok(()))
}

fn archive_corrupt(dir: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let mut archive = tempfile::Builder::new()
        .prefix("view-statistics-corrupt-")
        .suffix(".bin")
        .tempfile_in(dir)?;
    archive.write_all(bytes)?;
    archive.as_file().sync_all()?;
    archive.keep()?;
    Ok(())
}

fn save(path: &Path, total: u64, previous_total: u64) -> anyhow::Result<()> {
    let dir = path.parent().unwrap();
    std::fs::create_dir_all(dir)?;
    let backup = backup_path(path);
    match std::fs::read(path) {
        Ok(previous) if parse(&previous).is_some() => {
            match std::fs::read(&backup) {
                Ok(bytes) if parse(&bytes).is_none() => archive_corrupt(dir, &bytes)?,
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
            atomic_write(&backup, &previous)?;
        }
        Ok(previous) => archive_corrupt(dir, &previous)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let bytes = serde_json::to_vec_pretty(&Statistics { version: 1, total })?;
    // A first write also has a recovery copy before replacing the primary.
    if !backup.exists() {
        let previous = serde_json::to_vec_pretty(&Statistics {
            version: 1,
            total: previous_total,
        })?;
        atomic_write(&backup, &previous)?;
    }
    atomic_write(path, &bytes)
}

fn commit_delta(path: &Path, delta: u64) -> anyhow::Result<u64> {
    let dir = path.parent().unwrap();
    std::fs::create_dir_all(dir)?;
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_file_name("view-statistics.lock"))?;
    lock.lock()?;
    let previous = load(path).map_err(anyhow::Error::msg)?;
    let total = previous.saturating_add(delta);
    save(path, total, previous)?;
    Ok(total)
}

fn run(
    path: &Path,
    state: &Mutex<State>,
    ctx: &eframe::egui::Context,
    rx: &mpsc::Receiver<Command>,
) {
    let loaded = load(path);
    let can_save = loaded.is_ok();
    {
        let mut state = state.lock().unwrap();
        match loaded {
            Ok(total) => state.total = Some(total.saturating_add(state.pending)),
            Err(error) => state.error = Some(error),
        }
    }
    ctx.request_repaint();
    let mut stopping = false;
    while !stopping {
        match rx.recv() {
            Ok(Command::Changed) => {
                let deadline = Instant::now() + Duration::from_millis(500);
                loop {
                    match rx.recv_timeout(
                        Duration::from_millis(300)
                            .min(deadline.saturating_duration_since(Instant::now())),
                    ) {
                        Ok(Command::Changed) if Instant::now() < deadline => continue,
                        Ok(Command::Changed) => {}
                        Ok(Command::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                            stopping = true
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                    break;
                }
            }
            Ok(Command::Stop) | Err(_) => stopping = true,
        }
        let delta = {
            let state = state.lock().unwrap();
            if can_save { state.pending } else { 0 }
        };
        if delta > 0 {
            match commit_delta(path, delta) {
                Ok(total) => {
                    let mut state = state.lock().unwrap();
                    state.pending = state.pending.saturating_sub(delta);
                    state.total = Some(total.saturating_add(state.pending));
                    drop(state);
                    ctx.request_repaint();
                }
                Err(error) => {
                    state.lock().unwrap().error = Some(trf(
                        "could-not-save-statistics",
                        &[("error", (error).to_string())],
                    ));
                    ctx.request_repaint();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn stats(dir: &Path) -> ViewStats {
        ViewStats::new(dir.to_path_buf(), eframe::egui::Context::default())
    }
    fn write(path: &Path, total: u64) {
        std::fs::write(
            path,
            serde_json::to_vec(&Statistics { version: 1, total }).unwrap(),
        )
        .unwrap();
    }
    #[test]
    fn existing_total_and_immediate_drop_keep_all_views() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("view-statistics.json");
        write(&path, 20);
        let mut stats = stats(dir.path());
        stats.record_views(2);
        drop(stats);
        assert_eq!(load(&path).unwrap(), 22);
    }
    #[test]
    fn first_view_is_persisted_on_drop() {
        let dir = tempfile::tempdir().unwrap();
        let mut stats = stats(dir.path());
        stats.record_view();
        drop(stats);
        assert_eq!(load(&dir.path().join("view-statistics.json")).unwrap(), 1);
    }
    #[test]
    fn corrupt_primary_recovers_backup_and_is_preserved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("view-statistics.json");
        std::fs::write(&path, b"corrupt").unwrap();
        write(&backup_path(&path), 5);
        let mut stats = stats(dir.path());
        stats.record_view();
        drop(stats);
        assert_eq!(load(&path).unwrap(), 6);
        assert!(std::fs::read_dir(dir.path()).unwrap().any(|e| {
            e.unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("view-statistics-corrupt-")
        }));
    }
    #[test]
    fn corrupt_without_backup_is_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("view-statistics.json");
        std::fs::write(&path, b"corrupt").unwrap();
        let mut stats = stats(dir.path());
        stats.record_view();
        drop(stats);
        assert_eq!(std::fs::read(path).unwrap(), b"corrupt");
    }
    #[test]
    fn count_saturates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("view-statistics.json");
        write(&path, u64::MAX);
        let mut stats = stats(dir.path());
        stats.record_view();
        drop(stats);
        assert_eq!(load(&path).unwrap(), u64::MAX);
    }
    #[test]
    fn independent_workers_do_not_lose_increments() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("view-statistics.json");
        write(&path, 100);
        let mut first = stats(dir.path());
        let mut second = stats(dir.path());
        for _ in 0..100 {
            first.record_view();
            second.record_view();
        }
        let one = std::thread::spawn(move || drop(first));
        let two = std::thread::spawn(move || drop(second));
        one.join().unwrap();
        two.join().unwrap();
        assert_eq!(load(&path).unwrap(), 300);
    }

    #[test]
    fn failed_commit_keeps_pending_until_retry() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("view-statistics.json");
        write(&path, 10);
        let backup = backup_path(&path);
        std::fs::create_dir(&backup).unwrap();
        let mut stats = stats(dir.path());
        stats.record_view();
        let deadline = Instant::now() + Duration::from_secs(5);
        while stats.take_error().is_none() {
            assert!(Instant::now() < deadline, "worker did not report error");
            std::thread::yield_now();
        }
        assert_eq!(stats.state.lock().unwrap().pending, 1);
        std::fs::remove_dir(&backup).unwrap();
        stats.record_view();
        drop(stats);
        assert_eq!(load(&path).unwrap(), 12);
    }
}
