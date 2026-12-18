//! Local, best-effort metadata for the paths stored in the favorites database.
use crate::privacy::PrivacySnapshot;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, OnceLock, RwLock,
        atomic::{AtomicU64, Ordering},
    },
    time::UNIX_EPOCH,
};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Metadata {
    pub modified: u64,
    pub created: u64,
    pub size: u64,
}
#[derive(Clone, Default, Serialize, Deserialize)]
struct Cache {
    version: u32,
    entries: HashMap<PathBuf, Metadata>,
}
struct Task {
    path: PathBuf,
    policy: Arc<RwLock<PrivacySnapshot>>,
    cache: Arc<Mutex<Cache>>,
    persistence: Persistence,
}
type Persistence = Arc<(Mutex<bool>, Condvar)>;
type Lane = Arc<(Mutex<Option<(u64, Vec<Task>)>>, Condvar)>;
struct Workers {
    local: Lane,
    network: Lane,
    epoch: Arc<AtomicU64>,
    scheduling: Mutex<()>,
    cache: Arc<Mutex<Cache>>,
    persistence: Persistence,
}
static WORKERS: OnceLock<Workers> = OnceLock::new();

fn read(path: &Path) -> Cache {
    use std::io::Read;
    const LIMIT: u64 = 32 * 1024 * 1024;
    let mut bytes = Vec::new();
    if std::fs::File::open(path)
        .and_then(|f| f.take(LIMIT + 1).read_to_end(&mut bytes))
        .is_err()
        || bytes.len() as u64 > LIMIT
    {
        return Cache::default();
    }
    serde_json::from_slice::<Cache>(&bytes)
        .ok()
        .filter(|c| c.version == 1)
        .unwrap_or_default()
}

pub(crate) fn read_cached(settings: &Path) -> HashMap<PathBuf, Metadata> {
    read(&settings.with_file_name("favorites-metadata.json")).entries
}
fn mark_dirty(persistence: &Persistence) {
    let (lock, cv) = &**persistence;
    if let Ok(mut dirty) = lock.lock() {
        *dirty = true;
        cv.notify_one();
    }
}
fn wait_coalescing_window<'a>(
    cv: &Condvar,
    dirty: std::sync::MutexGuard<'a, bool>,
    duration: std::time::Duration,
) -> std::sync::LockResult<(
    std::sync::MutexGuard<'a, bool>,
    std::sync::WaitTimeoutResult,
)> {
    cv.wait_timeout_while(dirty, duration, |_| true)
}
fn persist_loop(cache: Arc<Mutex<Cache>>, path: PathBuf, persistence: Persistence) {
    loop {
        let (lock, cv) = &*persistence;
        let Ok(mut dirty) = lock.lock() else {
            return;
        };
        while !*dirty {
            dirty = match cv.wait(dirty) {
                Ok(d) => d,
                Err(_) => return,
            };
        }
        // Coalesce bursts while keeping a single writer for ordered atomic replacement.
        let Ok((mut dirty, _)) =
            wait_coalescing_window(cv, dirty, std::time::Duration::from_millis(250))
        else {
            return;
        };
        *dirty = false;
        drop(dirty);
        let snapshot = match cache.lock() {
            Ok(cache) => cache.clone(),
            Err(_) => return,
        };
        let _ = write(&path, &snapshot);
    }
}
fn write(path: &Path, cache: &Cache) -> std::io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("missing cache directory"))?;
    std::fs::create_dir_all(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(&mut tmp, cache)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}
fn run(lane: Lane, epoch: Arc<AtomicU64>) {
    loop {
        let (token, tasks) = {
            let (lock, cv) = &*lane;
            let Ok(mut pending) = lock.lock() else {
                return;
            };
            while pending.is_none() {
                pending = match cv.wait(pending) {
                    Ok(p) => p,
                    Err(_) => return,
                };
            }
            pending.take().unwrap()
        };
        for task in tasks {
            if epoch.load(Ordering::Acquire) != token {
                break;
            }
            let snapshot = match task.policy.read() {
                Ok(policy) => policy.clone(),
                Err(_) => continue,
            };
            if !snapshot.allows(&task.path) {
                continue;
            }
            let Ok(meta) = std::fs::metadata(&task.path) else {
                continue;
            };
            let unchanged = task
                .policy
                .read()
                .is_ok_and(|p| crate::privacy::same_policy(&p, &snapshot));
            if !meta.is_file() || !unchanged || epoch.load(Ordering::Acquire) != token {
                continue;
            }
            let seconds = |value: std::io::Result<std::time::SystemTime>| {
                value
                    .ok()
                    .and_then(|v| v.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |v| v.as_secs())
            };
            let item = Metadata {
                modified: seconds(meta.modified()),
                created: seconds(meta.created()),
                size: meta.len(),
            };
            if let Ok(mut cache) = task.cache.lock() {
                if epoch.load(Ordering::Acquire) != token {
                    break;
                }
                cache.version = 1;
                cache.entries.insert(task.path, item);
                drop(cache);
                mark_dirty(&task.persistence);
            }
        }
    }
}
fn workers() -> &'static Workers {
    WORKERS.get_or_init(|| {
        let cache_path =
            crate::settings::Settings::path().with_file_name("favorites-metadata.json");
        let cache = Arc::new(Mutex::new(read(&cache_path)));
        let persistence: Persistence = Arc::new((Mutex::new(false), Condvar::new()));
        let (persist_cache, persist_path, persist_signal) =
            (cache.clone(), cache_path, persistence.clone());
        std::thread::Builder::new()
            .name("favorites-cache-writer".into())
            .spawn(move || persist_loop(persist_cache, persist_path, persist_signal))
            .expect("favorites cache writer");
        let local: Lane = Arc::new((Mutex::new(None), Condvar::new()));
        let network: Lane = Arc::new((Mutex::new(None), Condvar::new()));
        let epoch = Arc::new(AtomicU64::new(0));
        let (lr, le) = (local.clone(), epoch.clone());
        let (nr, ne) = (network.clone(), epoch.clone());
        std::thread::Builder::new()
            .name("favorites-local-metadata".into())
            .spawn(move || run(lr, le))
            .expect("favorites local worker");
        std::thread::Builder::new()
            .name("favorites-network-metadata".into())
            .spawn(move || run(nr, ne))
            .expect("favorites network worker");
        Workers {
            local,
            network,
            epoch,
            scheduling: Mutex::new(()),
            cache,
            persistence,
        }
    })
}
fn reconcile(cache: &mut Cache, paths: &[PathBuf]) -> bool {
    let allowed: std::collections::HashSet<_> = paths.iter().collect();
    let previous = cache.entries.len();
    cache.entries.retain(|path, _| allowed.contains(path));
    cache.entries.len() != previous
}
pub(crate) fn snapshot(
    paths: &[PathBuf],
    policy: &Arc<RwLock<PrivacySnapshot>>,
) -> HashMap<PathBuf, Metadata> {
    let w = workers();
    let token = w.epoch.fetch_add(1, Ordering::AcqRel) + 1;
    let Ok(_scheduling) = w.scheduling.lock() else {
        return HashMap::new();
    };
    if w.epoch.load(Ordering::Acquire) != token {
        return w
            .cache
            .lock()
            .map(|c| c.entries.clone())
            .unwrap_or_default();
    }
    let result = w
        .cache
        .lock()
        .map(|mut cache| {
            let changed = reconcile(&mut cache, paths);
            (cache.entries.clone(), changed)
        })
        .unwrap_or_default();
    if result.1 {
        mark_dirty(&w.persistence);
    }
    let (mut local, mut network) = (Vec::new(), Vec::new());
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    let mut mounts = crate::network_mounts::Mounts::read();
    for path in paths {
        let task = Task {
            path: path.clone(),
            policy: policy.clone(),
            cache: w.cache.clone(),
            persistence: w.persistence.clone(),
        };
        #[cfg(windows)]
        let is_network = crate::thumbnails::is_network_path(path);
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let is_network = mounts.is_network(path);
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        let is_network = false;
        if is_network {
            network.push(task);
        } else {
            local.push(task);
        }
    }
    for (lane, tasks) in [(&w.local, local), (&w.network, network)] {
        let (lock, cv) = &**lane;
        if let Ok(mut pending) = lock.lock() {
            *pending = Some((token, tasks));
            cv.notify_one();
        }
    }
    result.0
}

type RefreshRequest = (Vec<PathBuf>, Arc<RwLock<PrivacySnapshot>>);
type RefreshQueue = Arc<(Mutex<Option<RefreshRequest>>, Condvar)>;
static REFRESH_QUEUE: OnceLock<RefreshQueue> = OnceLock::new();

// Scheduling from UI never loads the local cache or queries a drive.
pub(crate) fn refresh_async(paths: Vec<PathBuf>, policy: Arc<RwLock<PrivacySnapshot>>) {
    let queue = REFRESH_QUEUE.get_or_init(|| {
        let queue: RefreshQueue = Arc::new((Mutex::new(None), Condvar::new()));
        let worker = queue.clone();
        std::thread::Builder::new()
            .name("favorites-cache-dispatch".into())
            .spawn(move || {
                loop {
                    let (lock, cv) = &*worker;
                    let mut pending = match lock.lock() {
                        Ok(p) => p,
                        Err(_) => return,
                    };
                    while pending.is_none() {
                        pending = match cv.wait(pending) {
                            Ok(p) => p,
                            Err(_) => return,
                        };
                    }
                    let (paths, policy) = pending.take().unwrap();
                    drop(pending);
                    let _ = snapshot(&paths, &policy);
                }
            })
            .expect("favorites cache dispatcher");
        queue
    });
    let (lock, cv) = &**queue;
    if let Ok(mut pending) = lock.lock() {
        *pending = Some((paths, policy));
        cv.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires an isolated FUSE mount and a fresh settings directory"]
    fn native_stalled_mount_preserves_cached_favorite_and_refreshes_local_metadata() {
        use std::time::{Duration, Instant};

        let mount = PathBuf::from(std::env::var_os("ATOMVIEWER_FUSE_MOUNT").unwrap());
        let entered = PathBuf::from(std::env::var_os("ATOMVIEWER_FUSE_ENTERED").unwrap());
        let config = PathBuf::from(std::env::var_os("ATOMIMAGEVIEWER_CONFIG_DIR").unwrap());
        let fixture = mount.parent().unwrap();
        assert_eq!(entered.parent(), Some(fixture));
        assert_eq!(config.parent(), Some(fixture));
        assert!(!entered.exists());
        std::fs::create_dir(&config).unwrap();
        let settings = crate::settings::Settings::path();
        assert_eq!(settings.parent(), Some(config.as_path()));

        let alias = fixture.join("alias");
        std::os::unix::fs::symlink(&mount, &alias).unwrap();
        let remote = alias.join("slow.jpg");
        let local = fixture.join("local.png");
        image::RgbImage::new(4, 4).save(&local).unwrap();
        let expected_size = std::fs::metadata(&local).unwrap().len();
        let previous = Cache {
            version: 1,
            entries: HashMap::from([(
                remote.clone(),
                Metadata {
                    size: 42,
                    ..Default::default()
                },
            )]),
        };
        write(
            &settings.with_file_name("favorites-metadata.json"),
            &previous,
        )
        .unwrap();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: true,
        }));
        refresh_async(vec![remote.clone(), local.clone()], policy);

        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            let cached = read_cached(&settings);
            if entered.exists()
                && cached
                    .get(&local)
                    .is_some_and(|item| item.size == expected_size)
            {
                assert_eq!(cached[&remote].size, 42);
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("local metadata was not saved while the remote lookup was pending");
    }

    #[test]
    fn cache_writer_waits_for_full_window_when_notified_again() {
        use std::time::Duration;
        let signal: Persistence = Arc::new((Mutex::new(true), Condvar::new()));
        let worker_signal = signal.clone();
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (finished_tx, finished_rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let (lock, cv) = &*worker_signal;
            let guard = lock.lock().unwrap();
            started_tx.send(()).unwrap();
            let (_guard, result) =
                wait_coalescing_window(cv, guard, Duration::from_millis(250)).unwrap();
            finished_tx.send(result.timed_out()).unwrap();
        });
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        mark_dirty(&signal);
        assert!(finished_rx.recv_timeout(Duration::from_millis(50)).is_err());
        mark_dirty(&signal);
        assert!(finished_rx.recv_timeout(Duration::from_secs(2)).unwrap());
        worker.join().unwrap();
    }

    #[test]
    fn reconcile_retains_offline_favorites_and_removes_obsolete_names() {
        let mut cache = Cache {
            version: 1,
            ..Default::default()
        };
        cache.entries.insert(
            PathBuf::from("offline.jpg"),
            Metadata {
                size: 42,
                ..Default::default()
            },
        );
        cache
            .entries
            .insert(PathBuf::from("removed.jpg"), Metadata::default());
        assert!(reconcile(
            &mut cache,
            &[PathBuf::from("offline.jpg"), PathBuf::from("new-name.jpg")]
        ));
        assert_eq!(cache.entries[Path::new("offline.jpg")].size, 42);
        assert!(!cache.entries.contains_key(Path::new("removed.jpg")));
        assert!(!reconcile(
            &mut cache,
            &[PathBuf::from("offline.jpg"), PathBuf::from("new-name.jpg")]
        ));
    }

    #[test]
    fn cache_roundtrip_and_unknown_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("favorites.json");
        let mut c = Cache {
            version: 1,
            ..Default::default()
        };
        c.entries.insert(
            PathBuf::from("offline.jpg"),
            Metadata {
                size: 42,
                ..Default::default()
            },
        );
        write(&path, &c).unwrap();
        assert_eq!(read(&path).entries[Path::new("offline.jpg")].size, 42);
        std::fs::write(&path, br#"{"version":99,"entries":{}}"#).unwrap();
        assert!(read(&path).entries.is_empty());
    }
}
