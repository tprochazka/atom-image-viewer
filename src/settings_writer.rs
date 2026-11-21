//! A single, lazy settings writer with one replaceable pending snapshot.
use crate::settings::Settings;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
};

type Save = dyn Fn(&Settings, &Path) -> Result<(), String> + Send + Sync;

struct Pending {
    settings: Settings,
    path: PathBuf,
    ctx: eframe::egui::Context,
}

#[derive(Default)]
struct State {
    pending: Option<Pending>,
    active: bool,
    stopping: bool,
    error: Option<String>,
    success: bool,
}

pub struct Writer {
    shared: Arc<(Mutex<State>, Condvar)>,
    worker: Option<JoinHandle<()>>,
    save: Arc<Save>,
    baseline: Option<Settings>,
}

impl Default for Writer {
    fn default() -> Self {
        Self::with_save(Arc::new(|settings, path| {
            settings.save_to(path).map_err(|error| format!("{error:#}"))
        }))
    }
}

impl Writer {
    fn with_save(save: Arc<Save>) -> Self {
        Self {
            shared: Arc::new((Mutex::new(State::default()), Condvar::new())),
            worker: None,
            save,
            baseline: None,
        }
    }

    pub(crate) fn for_viewer(settings: Settings) -> Self {
        let mut writer = Self::default();
        writer.baseline = Some(settings);
        writer
    }

    /// Replace any pending snapshot; the current write is allowed to finish.
    pub fn queue(&mut self, settings: Settings, path: PathBuf, ctx: eframe::egui::Context) {
        if self.worker.is_none() {
            let shared = self.shared.clone();
            let save = self.save.clone();
            let baseline = self.baseline.take();
            self.worker = Some(
                thread::Builder::new()
                    .name("settings-writer".into())
                    .spawn(move || run(shared, save, baseline))
                    .expect("settings writer thread creation failed"),
            );
        }
        let mut state = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        state.pending = Some(Pending {
            settings,
            path,
            ctx,
        });
        self.shared.1.notify_all();
    }

    /// Return a completed error before any success, retaining errors until polled.
    pub fn poll(&mut self) -> Option<Result<(), String>> {
        let mut state = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(error) = state.error.take() {
            Some(Err(error))
        } else if std::mem::take(&mut state.success) {
            Some(Ok(()))
        } else {
            None
        }
    }

    /// Wait for the active and newest pending snapshots. Intended for shutdown/tests.
    pub fn flush(&mut self) {
        let mut state = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        while state.active || state.pending.is_some() {
            state = self.shared.1.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            {
                let mut state = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
                state.stopping = true;
                self.shared.1.notify_all();
            }
            let _ = worker.join();
        }
    }
}

fn run(shared: Arc<(Mutex<State>, Condvar)>, save: Arc<Save>, mut baseline: Option<Settings>) {
    let mut last_written: Option<(PathBuf, Vec<u8>)> = None;
    loop {
        let pending = {
            let mut state = shared.0.lock().unwrap_or_else(|e| e.into_inner());
            while state.pending.is_none() && !state.stopping {
                state = shared.1.wait(state).unwrap_or_else(|e| e.into_inner());
            }
            match state.pending.take() {
                Some(pending) => {
                    state.active = true;
                    pending
                }
                None => return,
            }
        };
        let result = serde_json::to_vec_pretty(&pending.settings)
            .map_err(|error| error.to_string())
            .and_then(|bytes| {
                if last_written.as_ref().is_some_and(|(path, old)| {
                    *path == pending.path
                        && *old == bytes
                        && std::fs::read(path).is_ok_and(|current| current == bytes)
                }) {
                    return Ok(());
                }
                if let Some(previous) = &mut baseline {
                    pending
                        .settings
                        .merge_save_to(&pending.path, previous)
                        .map_err(|error| format!("{error:#}"))?;
                    *previous = pending.settings.clone();
                } else {
                    save(&pending.settings, &pending.path)?;
                }
                last_written = Some((pending.path, bytes));
                Ok(())
            });
        let mut state = shared.0.lock().unwrap_or_else(|e| e.into_inner());
        match result {
            Ok(()) => state.success = true,
            Err(error) => {
                last_written = None;
                state.error = Some(error);
            }
        }
        state.active = false;
        shared.1.notify_all();
        drop(state);
        pending.ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::{
            atomic::{AtomicUsize, Ordering},
            mpsc,
        },
        time::{Duration, Instant},
    };

    fn snapshot(value: f32) -> Settings {
        Settings {
            ui_zoom: value,
            ..Settings::default()
        }
    }

    #[test]
    fn queue_coalesces_while_busy_and_flush_writes_latest() {
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let release = Mutex::new(release_rx);
        let writes = Arc::new(Mutex::new(Vec::new()));
        let saved = writes.clone();
        let calls = AtomicUsize::new(0);
        let temp = tempfile::tempdir().unwrap();
        let mut writer = Writer::with_save(Arc::new(move |settings, path| {
            if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                entered_tx.send(()).unwrap();
                release.lock().unwrap().recv().unwrap();
            }
            std::fs::write(path, serde_json::to_vec_pretty(settings).unwrap())
                .map_err(|error| error.to_string())?;
            saved.lock().unwrap().push(settings.ui_zoom);
            Ok(())
        }));
        assert!(writer.worker.is_none());
        let ctx = eframe::egui::Context::default();
        let path = temp.path().join("settings.json");
        writer.queue(snapshot(1.0), path.clone(), ctx.clone());
        entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let start = Instant::now();
        for value in 2..=101 {
            writer.queue(snapshot(value as f32), path.clone(), ctx.clone());
        }
        assert!(start.elapsed() < Duration::from_secs(1));
        {
            let state = writer.shared.0.lock().unwrap();
            assert!(state.active);
            assert_eq!(state.pending.as_ref().unwrap().settings.ui_zoom, 101.0);
        }
        release_tx.send(()).unwrap();
        writer.flush();
        assert_eq!(*writes.lock().unwrap(), vec![1.0, 101.0]);
        assert_eq!(writer.poll(), Some(Ok(())));
        writer.queue(snapshot(101.0), path, ctx);
        writer.flush();
        assert_eq!(*writes.lock().unwrap(), vec![1.0, 101.0]);
    }

    #[test]
    fn drop_joins_and_drains_latest_pending_snapshot() {
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (written_tx, written_rx) = mpsc::channel();
        let release = Mutex::new(release_rx);
        let calls = AtomicUsize::new(0);
        let mut writer = Writer::with_save(Arc::new(move |settings, _| {
            if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                entered_tx.send(()).unwrap();
                release.lock().unwrap().recv().unwrap();
            }
            written_tx.send(settings.ui_zoom).unwrap();
            Ok(())
        }));
        let ctx = eframe::egui::Context::default();
        writer.queue(snapshot(1.0), PathBuf::from("unused"), ctx.clone());
        entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        writer.queue(snapshot(2.0), PathBuf::from("unused"), ctx);
        let (done_tx, done_rx) = mpsc::channel();
        let join = thread::spawn(move || {
            drop(writer);
            done_tx.send(()).unwrap();
        });
        assert!(done_rx.recv_timeout(Duration::from_millis(50)).is_err());
        release_tx.send(()).unwrap();
        done_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        join.join().unwrap();
        assert_eq!(written_rx.try_iter().collect::<Vec<_>>(), vec![1.0, 2.0]);
    }

    #[test]
    fn errors_survive_later_success_and_failed_snapshot_can_retry() {
        let calls = AtomicUsize::new(0);
        let mut writer = Writer::with_save(Arc::new(move |_, _| {
            if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                Err("failure".into())
            } else {
                Ok(())
            }
        }));
        let ctx = eframe::egui::Context::default();
        let path = PathBuf::from("unused");
        writer.queue(snapshot(1.0), path.clone(), ctx.clone());
        writer.flush();
        writer.queue(snapshot(1.0), path, ctx);
        writer.flush();
        assert_eq!(writer.poll(), Some(Err("failure".into())));
        assert_eq!(writer.poll(), Some(Ok(())));
        assert_eq!(writer.poll(), None);
    }

    #[test]
    fn real_writer_round_trips_new_fields_and_accepts_legacy_json() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut settings: Settings = serde_json::from_str("{}").unwrap();
        settings.favorites.push(PathBuf::from("photo.jpg"));
        settings.grid_thumbnail_scale = 1.4;
        let mut writer = Writer::default();
        writer.queue(
            settings.clone(),
            path.clone(),
            eframe::egui::Context::default(),
        );
        writer.flush();
        assert_eq!(writer.poll(), Some(Ok(())));
        let actual: Settings = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(actual.favorites, settings.favorites);
        assert_eq!(actual.grid_thumbnail_scale, settings.grid_thumbnail_scale);
    }
    #[test]
    fn unchanged_snapshot_repairs_a_missing_settings_file() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("settings.json");
        let settings = snapshot(1.5);
        let ctx = eframe::egui::Context::default();
        let mut writer = Writer::default();
        writer.queue(settings.clone(), path.clone(), ctx.clone());
        writer.flush();
        std::fs::remove_file(&path).unwrap();
        writer.queue(settings, path.clone(), ctx);
        writer.flush();
        assert_eq!(
            serde_json::from_slice::<Settings>(&std::fs::read(path).unwrap())
                .unwrap()
                .ui_zoom,
            1.5
        );
    }
}
