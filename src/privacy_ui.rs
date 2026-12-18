//! Bounded display-only proofs. Filesystem authorization always stays on workers.
use crate::privacy::{PrivacySnapshot, same_policy};
use eframe::egui;
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, OnceLock, RwLock},
    time::{Duration, Instant},
};
const CACHE_LIMIT: usize = 2048;
const PENDING_LIMIT: usize = 128;
// Reserve progress for every drive even when another drive is permanently blocked.
const LANE_PENDING_LIMIT: usize = 4;
const DENIED_RETRY: Duration = Duration::from_secs(2);
#[derive(Clone, Hash, PartialEq, Eq)]
struct Key {
    epoch: u64,
    unlocked: bool,
    folders: Vec<PathBuf>,
    path: PathBuf,
}
impl Key {
    fn new(snapshot: &PrivacySnapshot, path: &Path) -> Self {
        Self {
            epoch: snapshot.epoch,
            unlocked: snapshot.unlocked,
            folders: snapshot.folders.clone(),
            path: path.to_owned(),
        }
    }
}
struct Proof {
    allowed: bool,
    checked: Instant,
    stamp: u64,
}
struct Job {
    key: Key,
    snapshot: PrivacySnapshot,
    ctx: egui::Context,
}
struct State {
    cache: HashMap<Key, Proof>,
    lru: BTreeMap<u64, Key>,
    clock: u64,
    pending: HashSet<Key>,
    lane_pending: [usize; 27],
    queues: [VecDeque<Job>; 27],
    started: [bool; 27],
}
impl Default for State {
    fn default() -> Self {
        Self {
            cache: HashMap::new(),
            lru: BTreeMap::new(),
            clock: 0,
            pending: HashSet::new(),
            lane_pending: [0; 27],
            queues: std::array::from_fn(|_| VecDeque::new()),
            started: [false; 27],
        }
    }
}
impl State {
    fn insert(&mut self, key: Key, allowed: bool) {
        if let Some(old) = self.cache.remove(&key) {
            self.lru.remove(&old.stamp);
        }
        self.clock += 1;
        self.lru.insert(self.clock, key.clone());
        self.cache.insert(
            key,
            Proof {
                allowed,
                checked: Instant::now(),
                stamp: self.clock,
            },
        );
        while self.cache.len() > CACHE_LIMIT {
            if let Some((_, key)) = self.lru.pop_first() {
                self.cache.remove(&key);
            }
        }
    }
    fn get(&mut self, key: &Key) -> Option<bool> {
        let proof = self.cache.get_mut(key)?;
        if !proof.allowed && proof.checked.elapsed() >= DENIED_RETRY {
            self.lru.remove(&proof.stamp);
            self.cache.remove(key);
            return None;
        }
        self.lru.remove(&proof.stamp);
        self.clock += 1;
        proof.stamp = self.clock;
        self.lru.insert(proof.stamp, key.clone());
        Some(proof.allowed)
    }
}
type Check = dyn Fn(&PrivacySnapshot, &Path) -> bool + Send + Sync;
struct Service {
    state: Mutex<State>,
    wake: Condvar,
    check: Arc<Check>,
}
impl Service {
    fn new(check: Arc<Check>) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State::default()),
            wake: Condvar::new(),
            check,
        })
    }
    fn allows(
        self: &Arc<Self>,
        policy: &RwLock<PrivacySnapshot>,
        path: &Path,
        ctx: &egui::Context,
    ) -> bool {
        let Some(snapshot) = policy.read().ok().map(|s| s.clone()) else {
            return false;
        };
        let allowed = snapshot.unlocked
            || snapshot.folders.is_empty()
            || self.lookup(snapshot.clone(), path, ctx);
        allowed
            && policy
                .read()
                .is_ok_and(|current| same_policy(&snapshot, &current))
    }
    fn lookup(
        self: &Arc<Self>,
        snapshot: PrivacySnapshot,
        path: &Path,
        ctx: &egui::Context,
    ) -> bool {
        let key = Key::new(&snapshot, path);
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        if let Some(allowed) = state.get(&key) {
            if !allowed {
                ctx.request_repaint_after(DENIED_RETRY);
            }
            return allowed;
        }
        if state.pending.contains(&key) {
            return false;
        }
        let lane = lane(path);
        if state.pending.len() >= PENDING_LIMIT || state.lane_pending[lane] >= LANE_PENDING_LIMIT {
            ctx.request_repaint_after(Duration::from_millis(100));
            return false;
        }
        state.lane_pending[lane] += 1;
        state.pending.insert(key.clone());
        state.queues[lane].push_back(Job {
            key,
            snapshot,
            ctx: ctx.clone(),
        });
        if !state.started[lane] {
            state.started[lane] = true;
            let service = self.clone();
            if std::thread::Builder::new()
                .name(format!("privacy-ui-{lane}"))
                .spawn(move || service.run(lane))
                .is_err()
            {
                state.started[lane] = false;
                if let Some(job) = state.queues[lane].pop_back() {
                    state.pending.remove(&job.key);
                    state.lane_pending[lane] -= 1;
                }
                ctx.request_repaint_after(Duration::from_secs(1));
                return false;
            }
        }
        self.wake.notify_all();
        false
    }
    fn run(&self, lane: usize) {
        loop {
            let job = {
                let Ok(mut state) = self.state.lock() else {
                    return;
                };
                while state.queues[lane].is_empty() {
                    let Ok(next) = self.wake.wait(state) else {
                        return;
                    };
                    state = next;
                }
                state.queues[lane].pop_front().unwrap()
            };
            let allowed = (self.check)(&job.snapshot, &job.key.path);
            if let Ok(mut state) = self.state.lock() {
                state.pending.remove(&job.key);
                state.lane_pending[lane] -= 1;
                state.insert(job.key, allowed);
            }
            job.ctx.request_repaint();
        }
    }
}
// Lexical dispatch only: never probe mapped drive types from UI.
fn lane(path: &Path) -> usize {
    let text = path.as_os_str().to_string_lossy();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
    let b = text.as_bytes();
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/') {
        usize::from(b[0].to_ascii_uppercase() - b'A')
    } else {
        26
    }
}
fn global() -> &'static Arc<Service> {
    static SERVICE: OnceLock<Arc<Service>> = OnceLock::new();
    SERVICE.get_or_init(|| {
        Service::new(Arc::new(|snapshot, path| {
            snapshot.check(path).unwrap_or(false)
        }))
    })
}
pub(crate) fn record(snapshot: &PrivacySnapshot, path: &Path, allowed: bool) {
    if let Ok(mut state) = global().state.lock() {
        state.insert(Key::new(snapshot, path), allowed);
    }
}
pub(crate) fn allows(policy: &RwLock<PrivacySnapshot>, path: &Path, ctx: &egui::Context) -> bool {
    global().allows(policy, path, ctx)
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };
    fn restricted(epoch: u64) -> PrivacySnapshot {
        PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch,
            unlocked: false,
            folders: vec![PathBuf::from("private")],
        }
    }
    fn wait_until(mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while !condition() {
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
    }
    #[test]
    fn blocked_validator_does_not_hold_policy_or_ui_and_old_epoch_fails_closed() {
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let release = Mutex::new(release_rx);
        let service = Service::new(Arc::new(move |_, _| {
            entered_tx.send(()).unwrap();
            release.lock().unwrap().recv().unwrap();
            true
        }));
        let policy = Arc::new(RwLock::new(restricted(11)));
        let ctx = egui::Context::default();
        let path = Path::new(r"Z:\blocked.jpg");
        assert!(!service.allows(&policy, path, &ctx));
        entered_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        // This lookup must only inspect a pending key, never wait on filesystem work.
        assert!(!service.allows(&policy, path, &ctx));
        let (written_tx, written_rx) = mpsc::channel();
        let update = policy.clone();
        std::thread::spawn(move || {
            *update.write().unwrap() = restricted(12);
            written_tx.send(()).unwrap();
        });
        written_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        release_tx.send(()).unwrap();
        wait_until(|| service.state.lock().unwrap().pending.is_empty());
        let mut state = service.state.lock().unwrap();
        assert_eq!(state.get(&Key::new(&restricted(11), path)), Some(true));
        assert_eq!(state.get(&Key::new(&restricted(12), path)), None);
        // Even identical folder settings after a new snapshot cannot reuse a proof.
        let config = crate::privacy::PrivacyConfig {
            protected_folders: vec![PathBuf::from("private")],
            ..Default::default()
        };
        assert_ne!(
            crate::privacy::snapshot(&config, false).epoch,
            crate::privacy::snapshot(&config, false).epoch
        );
    }
    #[test]
    fn queue_is_bounded_and_other_drive_makes_progress() {
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let release = Mutex::new(release_rx);
        let service = Service::new(Arc::new(move |_, path| {
            if path == Path::new(r"Z:\blocked.jpg") {
                entered_tx.send(()).unwrap();
                release.lock().unwrap().recv().unwrap();
            }
            true
        }));
        let ctx = egui::Context::default();
        let snapshot = restricted(21);
        assert!(!service.lookup(snapshot.clone(), Path::new(r"Z:\blocked.jpg"), &ctx));
        entered_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(!service.lookup(snapshot.clone(), Path::new(r"C:\local.jpg"), &ctx));
        wait_until(|| service.lookup(snapshot.clone(), Path::new(r"C:\local.jpg"), &ctx));
        for i in 0..1000 {
            service.lookup(
                snapshot.clone(),
                &PathBuf::from(format!(r"Z:\queued-{i}.jpg")),
                &ctx,
            );
        }
        let state = service.state.lock().unwrap();
        assert_eq!(state.pending.len(), LANE_PENDING_LIMIT);
        assert!(state.queues.iter().map(VecDeque::len).sum::<usize>() < LANE_PENDING_LIMIT);
        assert_eq!(state.started.iter().filter(|started| **started).count(), 2);
        drop(state);
        release_tx.send(()).unwrap();
        wait_until(|| service.state.lock().unwrap().pending.is_empty());
    }
    #[test]
    fn lru_is_bounded_preserves_hot_proof_and_denials_can_retry() {
        let mut state = State::default();
        let snapshot = restricted(31);
        let hot = Key::new(&snapshot, Path::new("hot"));
        state.insert(hot.clone(), true);
        for i in 0..CACHE_LIMIT * 2 {
            state.insert(Key::new(&snapshot, &PathBuf::from(i.to_string())), true);
            assert_eq!(state.get(&hot), Some(true));
        }
        assert_eq!(state.cache.len(), CACHE_LIMIT);
        assert_eq!(state.lru.len(), CACHE_LIMIT);
        let denied = Key::new(&snapshot, Path::new("denied"));
        state.insert(denied.clone(), false);
        state.cache.get_mut(&denied).unwrap().checked = Instant::now() - DENIED_RETRY;
        assert_eq!(state.get(&denied), None);
    }
    #[test]
    fn unrestricted_lookup_does_not_invoke_resolver_or_start_workers() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let service = Service::new(Arc::new(move |_, _| {
            counter.fetch_add(1, Ordering::Relaxed);
            false
        }));
        let policy = RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 41,
            unlocked: false,
            folders: Vec::new(),
        });
        assert!(service.allows(
            &policy,
            Path::new(r"\\offline\missing"),
            &egui::Context::default()
        ));
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        assert!(
            service
                .state
                .lock()
                .unwrap()
                .started
                .iter()
                .all(|started| !started)
        );
    }
    #[test]
    fn actual_worker_proof_repins_evicted_artifact_and_rejects_other_paths_or_epochs() {
        let temp = tempfile::tempdir().unwrap();
        let protected = temp.path().join("private");
        std::fs::create_dir(&protected).unwrap();
        let photo = temp.path().join("public.jpg");
        std::fs::write(&photo, b"fixture").unwrap();
        let config = crate::privacy::PrivacyConfig {
            protected_folders: vec![protected],
            ..Default::default()
        };
        let policy = RwLock::new(crate::privacy::snapshot(&config, false));
        let proof = crate::privacy::authorize_worker(&policy, &photo).unwrap();
        let key = Key::new(&policy.read().unwrap(), &photo);
        {
            let mut state = global().state.lock().unwrap();
            if let Some(old) = state.cache.remove(&key) {
                state.lru.remove(&old.stamp);
            }
        }
        assert!(crate::privacy::accept_authorized(&policy, &proof, &photo));
        assert!(crate::privacy::allows_ui(
            &policy,
            &photo,
            &egui::Context::default()
        ));
        assert!(!crate::privacy::accept_authorized(
            &policy,
            &proof,
            &temp.path().join("different.jpg")
        ));
        *policy.write().unwrap() = crate::privacy::snapshot(&config, false);
        assert!(!crate::privacy::accept_authorized(&policy, &proof, &photo));
    }
    #[test]
    fn routing_is_lexical_and_separates_drives() {
        assert_eq!(lane(Path::new(r"\\?\C:\local")), 2);
        assert_eq!(lane(Path::new(r"Z:\mapped")), 25);
        assert_eq!(lane(Path::new(r"\\?\UNC\host\share")), 26);
    }
}
