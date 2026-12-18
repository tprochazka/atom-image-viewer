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

fn receive(lane: &Lane) -> Option<Batch> {
    let pending = lane.0.lock().ok()?;
    lane.1
        .wait_while(pending, |next| next.is_none())
        .ok()?
        .take()
}

fn submit(lane: &Lane, batch: Batch) {
    if let Ok(mut pending) = lane.0.lock() {
        *pending = Some(batch);
        lane.1.notify_one();
    }
}

fn stop(lane: &Lane) {
    submit(
        lane,
        Batch {
            token: u64::MAX,
            paths: Vec::new(),
            snapshot: PrivacySnapshot {
                canonical_locations: Default::default(),
                epoch: 0,
                folders: Vec::new(),
                unlocked: false,
            },
        },
    );
}
#[derive(Clone, Copy)]
pub(crate) struct Reply {
    pub token: u64,
    pub index: usize,
    pub allowed: Option<bool>,
}
pub(crate) struct Verifier {
    dispatcher: Option<Lane>,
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
        let verifier = Self::with_check(
            Arc::new(|snapshot, path| snapshot.check(path).ok()),
            Arc::new(move || ctx.request_repaint()),
        );
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let verifier = verifier.with_mount_dispatch(|| {
            let mut mounts = crate::network_mounts::Mounts::read();
            move |path: &Path| {
                std::path::absolute(path).map_or(true, |path| mounts.is_network(&path))
            }
        });
        verifier
    }
    pub(crate) fn with_check(check: PrivacyCheck, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let epoch = Arc::new(AtomicU64::new(0));
        let (tx, rx) = mpsc::sync_channel(512);
        Self {
            dispatcher: None,
            lanes: Mutex::new(std::collections::HashMap::new()),
            tx,
            check,
            wake,
            epoch,
            rx,
        }
    }
    // Keep mount and symlink lookups off the UI thread. Each of the three
    // mailboxes holds only the latest batch, independent of the mount count.
    #[cfg(any(test, target_os = "linux", target_os = "macos"))]
    fn with_mount_dispatch<F>(mut self, classifier: impl Fn() -> F + Send + 'static) -> Self
    where
        F: FnMut(&Path) -> bool,
    {
        let dispatch: Lane = Arc::new((Mutex::new(None), Condvar::new()));
        self.dispatcher = Some(dispatch.clone());
        let lanes = [self.make_lane(), self.make_lane()];
        let epoch = self.epoch.clone();
        thread::Builder::new()
            .name("favorites-mount-dispatch".into())
            .spawn(move || {
                while let Some(batch) = receive(&dispatch) {
                    if batch.token == u64::MAX {
                        break;
                    }
                    let mut is_network = classifier();
                    let mut groups = [Vec::new(), Vec::new()];
                    for item in batch.paths {
                        if epoch.load(Ordering::Acquire) != batch.token {
                            break;
                        }
                        groups[usize::from(is_network(&item.1))].push(item);
                    }
                    for (lane, paths) in lanes.iter().zip(groups) {
                        if !paths.is_empty() && epoch.load(Ordering::Acquire) == batch.token {
                            submit(
                                lane,
                                Batch {
                                    token: batch.token,
                                    paths,
                                    snapshot: batch.snapshot.clone(),
                                },
                            );
                        }
                    }
                }
                for lane in &lanes {
                    stop(lane);
                }
            })
            .expect("favorites mount dispatcher");
        self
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
                while let Some(batch) = receive(&shared) {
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
        if let Some(dispatch) = &self.dispatcher {
            submit(
                dispatch,
                Batch {
                    token,
                    paths: paths.iter().cloned().enumerate().collect(),
                    snapshot,
                },
            );
            return token;
        }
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
                submit(
                    lane,
                    Batch {
                        token,
                        paths,
                        snapshot: snapshot.clone(),
                    },
                );
            }
        }
        token
    }
}

impl Drop for Verifier {
    fn drop(&mut self) {
        self.cancel();
        if let Some(dispatch) = &self.dispatcher {
            stop(dispatch);
        }
        let Ok(lanes) = self.lanes.lock() else { return };
        for lane in lanes.values() {
            stop(lane);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn blocked_network_does_not_block_local_and_old_replies_are_dropped() {
        check_blocked_network(false);
    }

    #[test]
    fn mount_dispatch_isolates_blocked_verification_and_drops_cancelled_replies() {
        check_blocked_network(true);
    }

    fn check_blocked_network(mounted: bool) {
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
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![PathBuf::from("secret")],
            unlocked: false,
        };
        let (verifier, paths) = if mounted {
            let caller = thread::current().id();
            let verifier = verifier.with_mount_dispatch(move || {
                assert_ne!(thread::current().id(), caller);
                |path: &Path| path.starts_with("/mnt/share")
            });
            (
                verifier,
                [
                    PathBuf::from("/mnt/share/blocked.jpg"),
                    PathBuf::from("/home/local.jpg"),
                ],
            )
        } else {
            (
                verifier,
                [
                    PathBuf::from(r"\\fake\share\blocked.jpg"),
                    PathBuf::from("C:\\local.jpg"),
                ],
            )
        };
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
