//! Cancellable, bounded-lane privacy verification for favorites.
use crate::privacy::PrivacySnapshot;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread,
};

struct Batch {
    token: u64,
    paths: Vec<(usize, PathBuf)>,
    snapshot: PrivacySnapshot,
}
type Lane = Arc<(Mutex<Option<Batch>>, Condvar)>;
#[derive(Clone, Copy)]
pub(crate) struct Reply {
    pub token: u64,
    pub index: usize,
    pub allowed: Option<bool>,
}
pub(crate) struct Verifier {
    lanes: Mutex<std::collections::HashMap<usize, Lane>>,
    tx: mpsc::SyncSender<Reply>,
    check: PrivacyCheck,
    wake: Arc<dyn Fn() + Send + Sync>,
    epoch: Arc<AtomicU64>,
    pub rx: mpsc::Receiver<Reply>,
}
type PrivacyCheck = Arc<dyn Fn(&PrivacySnapshot, &Path) -> Option<bool> + Send + Sync>;

impl Verifier {
    pub fn new(ctx: eframe::egui::Context) -> Self {
        Self::with_check(
            Arc::new(|snapshot, path| snapshot.check(path).ok()),
            Arc::new(move || ctx.request_repaint()),
        )
    }
    pub(crate) fn with_check(check: PrivacyCheck, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let epoch = Arc::new(AtomicU64::new(0));
        let (tx, rx) = mpsc::sync_channel(512);
        Self {
            lanes: Mutex::new(std::collections::HashMap::new()),
            tx,
            check,
            wake,
            epoch,
            rx,
        }
    }
    fn make_lane(&self) -> Lane {
        let epoch = self.epoch.clone();
        let tx = self.tx.clone();
        let check = self.check.clone();
        let wake = self.wake.clone();
        let lane: Lane = Arc::new((Mutex::new(None), Condvar::new()));
        let shared = lane.clone();
        thread::Builder::new()
            .name("favorites-privacy-drive".into())
            .spawn(move || {
                loop {
                    let batch = {
                        let (lock, cv) = &*shared;
                        let mut pending = match lock.lock() {
                            Ok(x) => x,
                            Err(_) => return,
                        };
                        while pending.is_none() {
                            pending = match cv.wait(pending) {
                                Ok(x) => x,
                                Err(_) => return,
                            };
                        }
                        pending.take().unwrap()
                    };
                    if batch.token == u64::MAX {
                        return;
                    }
                    let mut remaining = batch.paths;
                    while !remaining.is_empty() && epoch.load(Ordering::Acquire) == batch.token {
                        let mut retry = Vec::new();
                        for (index, path) in remaining {
                            if epoch.load(Ordering::Acquire) != batch.token {
                                break;
                            }
                            let allowed = check(&batch.snapshot, &path);
                            if epoch.load(Ordering::Acquire) != batch.token {
                                break;
                            }
                            if allowed.is_none() {
                                retry.push((index, path));
                            } else {
                                let reply = Reply {
                                    token: batch.token,
                                    index,
                                    allowed,
                                };
                                loop {
                                    if epoch.load(Ordering::Acquire) != batch.token {
                                        break;
                                    }
                                    match tx.try_send(reply) {
                                        Ok(()) => {
                                            wake();
                                            break;
                                        }
                                        Err(mpsc::TrySendError::Full(_)) => {
                                            std::thread::sleep(std::time::Duration::from_millis(10))
                                        }
                                        Err(mpsc::TrySendError::Disconnected(_)) => return,
                                    }
                                }
                            }
                        }
                        remaining = retry;
                        if !remaining.is_empty() && epoch.load(Ordering::Acquire) == batch.token {
                            let (lock, cv) = &*shared;
                            let Ok(pending) = lock.lock() else {
                                return;
                            };
                            if pending.is_none() {
                                let _ = cv.wait_timeout(pending, std::time::Duration::from_secs(2));
                            }
                        }
                    }
                }
            })
            .expect("favorites privacy worker");
        lane
    }
    pub fn cancel(&self) {
        self.epoch.fetch_add(1, Ordering::AcqRel);
    }
    pub fn start(&self, paths: &[PathBuf], snapshot: PrivacySnapshot) -> u64 {
        let token = self.epoch.fetch_add(1, Ordering::AcqRel) + 1;
        while self.rx.try_recv().is_ok() {}
        let mut grouped: std::collections::HashMap<usize, Vec<(usize, PathBuf)>> =
            std::collections::HashMap::new();
        for (i, path) in paths.iter().enumerate() {
            grouped
                .entry(crate::thumbnails::path_lane(path))
                .or_default()
                .push((i, path.clone()));
        }
        if let Ok(mut lanes) = self.lanes.lock() {
            for (key, paths) in grouped {
                let lane = lanes.entry(key).or_insert_with(|| self.make_lane());
                let (lock, cv) = &**lane;
                if let Ok(mut pending) = lock.lock() {
                    *pending = Some(Batch {
                        token,
                        paths,
                        snapshot: snapshot.clone(),
                    });
                    cv.notify_one();
                }
            }
        }
        token
    }
}

impl Drop for Verifier {
    fn drop(&mut self) {
        self.cancel();
        let Ok(lanes) = self.lanes.lock() else { return };
        for lane in lanes.values() {
            let (lock, cv) = &**lane;
            if let Ok(mut pending) = lock.lock() {
                *pending = Some(Batch {
                    token: u64::MAX,
                    paths: Vec::new(),
                    snapshot: PrivacySnapshot {
                        epoch: 0,
                        folders: Vec::new(),
                        unlocked: false,
                    },
                });
                cv.notify_one();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn blocked_network_does_not_block_local_and_old_replies_are_dropped() {
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let release = Mutex::new(release_rx);
        let verifier = Verifier::with_check(
            Arc::new(move |_, path| {
                if path.to_string_lossy().contains("blocked") {
                    started_tx.send(()).unwrap();
                    release.lock().unwrap().recv().unwrap();
                }
                Some(true)
            }),
            Arc::new(|| {}),
        );
        let snapshot = PrivacySnapshot {
            epoch: 0,
            folders: vec![PathBuf::from("secret")],
            unlocked: false,
        };
        let paths = vec![
            PathBuf::from(r"\\fake\share\blocked.jpg"),
            PathBuf::from("C:\\local.jpg"),
        ];
        let token = verifier.start(&paths, snapshot.clone());
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let reply = verifier.rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(
            (reply.token, reply.index, reply.allowed),
            (token, 1, Some(true))
        );
        verifier.cancel();
        release_tx.send(()).unwrap();
        assert!(
            verifier
                .rx
                .recv_timeout(Duration::from_millis(100))
                .is_err()
        );
    }
}
