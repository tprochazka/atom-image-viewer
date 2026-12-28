use crate::localization::{format as trf, text as tr};
use crate::privacy::PrivacySnapshot;
use eframe::egui;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, RwLock,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JobKind {
    Listing,
    ProbeChildren,
    Favorite,
    Choice,
    Parent,
    AddFavorite,
}
type Job = (u64, PathBuf, JobKind);
#[derive(Default)]
struct Queue {
    jobs: VecDeque<Job>,
    shutdown: bool,
}
type ListingSlot = Arc<(Mutex<Queue>, Condvar)>;
const VOLUME_LANES: usize = 27;
#[cfg(test)]
type WorkerHook = Arc<dyn Fn(&Path, bool) + Send + Sync>;
#[cfg(test)]
type ProgressHook = Arc<dyn Fn() + Send + Sync>;
#[cfg(all(test, windows))]
type TestGate = Arc<(Mutex<bool>, Condvar)>;
struct Reply {
    generation: u64,
    path: PathBuf,
    kind: JobKind,
    children: Arc<Vec<PathBuf>>,
    allowed: bool,
    complete: bool,
    failed: bool,
}

struct SearchReply {
    generation: u64,
    paths: Vec<PathBuf>,
    truncated: bool,
}
fn search_folders(
    root: &Path,
    query: &str,
    policy: &PrivacySnapshot,
    generation: &AtomicU64,
    id: u64,
) -> (Vec<PathBuf>, bool) {
    let mut queue = VecDeque::from([root.to_path_buf()]);
    let mut matches = Vec::new();
    let mut visited = 0usize;
    let query = query.to_lowercase();
    while let Some(path) = queue.pop_front() {
        if generation.load(Ordering::Acquire) != id {
            return (Vec::new(), false);
        }
        if visited >= 100_000 || matches.len() >= 1_000 {
            return (matches, true);
        }
        visited += 1;
        let allowed = policy.allows(&path);
        if generation.load(Ordering::Acquire) != id {
            return (Vec::new(), false);
        }
        if !allowed {
            continue;
        }
        if path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .to_lowercase()
            .contains(&query)
        {
            matches.push(path.clone());
        }
        let entries = std::fs::read_dir(&path);
        if generation.load(Ordering::Acquire) != id {
            return (Vec::new(), false);
        }
        if let Ok(entries) = entries {
            for entry in entries.flatten() {
                if generation.load(Ordering::Acquire) != id {
                    return (Vec::new(), false);
                }
                if queue.len() + visited >= 100_000 {
                    return (matches, true);
                }
                let child = entry.path();
                if entry
                    .file_type()
                    .is_ok_and(|t| t.is_dir() && !t.is_symlink())
                    && policy.allows(&child)
                {
                    queue.push_back(child);
                }
            }
        }
    }
    (matches, false)
}
// Route lexically: asking the OS for drive information can itself block the UI.
fn search_lane(path: &Path) -> usize {
    let text = path.as_os_str().to_string_lossy();
    let bytes = text.as_bytes();
    // Extended-length drive paths still belong to the corresponding drive.
    let bytes = if bytes.starts_with(br"\\?\") {
        &bytes[4..]
    } else {
        bytes
    };
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        usize::from(bytes[0].to_ascii_uppercase() - b'A')
    } else {
        26 // UNC and other paths share one bounded lane.
    }
}

struct SearchJob {
    root: PathBuf,
    query: String,
    generation: u64,
}
#[derive(Default)]
struct SearchQueue {
    pending: Option<SearchJob>,
    shutdown: bool,
}
type SearchSlot = Arc<(Mutex<SearchQueue>, Condvar)>;

pub(crate) struct FolderChoice {
    pub(crate) path: PathBuf,
    pub(crate) keep_tree_focus: bool,
}

struct NavigationControl {
    response: egui::Response,
    text_edit: bool,
}

pub struct FolderTree {
    pub open: bool,
    width: f32,
    root: Option<PathBuf>,
    current: Option<PathBuf>,
    keyboard_cursor: Option<PathBuf>,
    keyboard_scroll: bool,
    keyboard_scroll_velocity: f32,
    page_rows: usize,
    keyboard_anchor: Option<PathBuf>,
    navigation_controls: Vec<NavigationControl>,
    favorite_remove_ids: HashMap<egui::Id, PathBuf>,
    navigation_rows: Vec<(PathBuf, egui::Rect)>,
    spatial_exit: Option<(egui::Key, egui::Rect)>,
    denied: HashSet<PathBuf>,
    failed: HashSet<PathBuf>,
    expanded: HashSet<PathBuf>,
    children: HashMap<PathBuf, Arc<Vec<PathBuf>>>,
    pending: HashSet<PathBuf>,
    confirmed_leaves: HashSet<PathBuf>,
    child_probes: HashMap<PathBuf, bool>,
    generation: u64,
    identity: Option<(u64, bool, Vec<PathBuf>)>,
    slots: Vec<Option<ListingSlot>>,
    listing_generation: Arc<AtomicU64>,
    listing_policy: Arc<RwLock<PrivacySnapshot>>,
    listing_ctx: egui::Context,
    tx: mpsc::SyncSender<Reply>,
    rx: mpsc::Receiver<Reply>,
    choice: Option<FolderChoice>,
    favorites: Vec<PathBuf>,
    favorites_change: Option<Vec<PathBuf>>,
    show_favorites: bool,
    path_input: String,
    valid_favorites: HashSet<PathBuf>,
    rejected_favorites: HashSet<PathBuf>,
    pending_favorites: HashSet<PathBuf>,
    pending_choice: Option<PathBuf>,
    pending_parent: Option<PathBuf>,
    pending_add_favorites: HashSet<PathBuf>,
    search_open: bool,
    search_focus: bool,
    search_query: String,
    search_deadline: Option<Instant>,
    search_generation: Arc<AtomicU64>,
    search_rx: mpsc::Receiver<SearchReply>,
    search_tx: mpsc::SyncSender<SearchReply>,
    search_slots: Vec<Option<SearchSlot>>,
    search_policy: Arc<RwLock<PrivacySnapshot>>,
    search_results: Vec<PathBuf>,
    search_index: usize,
    search_truncated: bool,
    search_scroll: Option<PathBuf>,
    #[cfg(test)]
    product_children: Option<HashMap<PathBuf, Vec<PathBuf>>>,
    #[cfg(test)]
    worker_hook: Option<WorkerHook>,
    #[cfg(test)]
    progress_hook: Option<ProgressHook>,
    #[cfg(test)]
    full_hook: Option<ProgressHook>,
}
impl FolderTree {
    pub fn new(ctx: egui::Context, policy: Arc<RwLock<PrivacySnapshot>>) -> Self {
        ctx.animate_bool_with_time(egui::Id::unique("folder-drawer-animation"), false, 0.0);
        let search_policy = policy.clone();
        let (search_tx, search_rx) = mpsc::sync_channel(8);
        let (tx, rx) = mpsc::sync_channel(8);
        Self {
            open: false,
            width: 300.0,
            root: None,
            current: None,
            keyboard_cursor: None,
            keyboard_scroll: false,
            keyboard_scroll_velocity: 0.0,
            page_rows: 1,
            keyboard_anchor: None,
            navigation_controls: Vec::new(),
            favorite_remove_ids: HashMap::new(),
            navigation_rows: Vec::new(),
            spatial_exit: None,
            denied: HashSet::new(),
            failed: HashSet::new(),
            expanded: HashSet::new(),
            children: HashMap::new(),
            pending: HashSet::new(),
            confirmed_leaves: HashSet::new(),
            child_probes: HashMap::new(),
            generation: 0,
            identity: None,
            slots: vec![None; VOLUME_LANES * 2],
            listing_generation: Arc::new(AtomicU64::new(0)),
            listing_policy: policy,
            listing_ctx: ctx,
            tx,
            rx,
            choice: None,
            favorites: Vec::new(),
            favorites_change: None,
            show_favorites: false,
            path_input: String::new(),
            valid_favorites: HashSet::new(),
            rejected_favorites: HashSet::new(),
            pending_favorites: HashSet::new(),
            pending_choice: None,
            pending_parent: None,
            pending_add_favorites: HashSet::new(),
            search_open: false,
            search_focus: false,
            search_query: String::new(),
            search_deadline: None,
            search_generation: Arc::new(AtomicU64::new(0)),
            search_rx,
            search_tx,
            search_slots: vec![None; VOLUME_LANES],
            search_policy,
            search_results: Vec::new(),
            search_index: 0,
            search_truncated: false,
            search_scroll: None,
            #[cfg(test)]
            product_children: None,
            #[cfg(test)]
            worker_hook: None,
            #[cfg(test)]
            progress_hook: None,
            #[cfg(test)]
            full_hook: None,
        }
    }
    fn request(&mut self, path: PathBuf) {
        if self.is_locked_root(&path) {
            return;
        }
        #[cfg(test)]
        if let Some(children) = &self.product_children {
            let list = children.get(&path).cloned().unwrap_or_default();
            if list.is_empty() {
                self.confirmed_leaves.insert(path.clone());
                self.expanded.remove(&path);
            }
            self.children.entry(path).or_insert_with(|| Arc::new(list));
            return;
        }
        if self.children.contains_key(&path)
            || self.pending.contains(&path)
            || self.denied.contains(&path)
            || self.failed.contains(&path)
        {
            return;
        }
        if self.enqueue(path.clone(), JobKind::Listing) {
            self.pending.insert(path);
        }
    }
    #[cfg(test)]
    pub(crate) fn set_product_paths(&mut self, root: PathBuf, paths: &[PathBuf]) {
        let mut children: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
        for path in paths {
            let mut current = path.parent();
            while let Some(child) = current {
                if child == root || !child.starts_with(&root) {
                    break;
                }
                let parent = child.parent().expect("child below root").to_path_buf();
                let list = children.entry(parent).or_default();
                if !list.iter().any(|p| p == child) {
                    list.push(child.to_path_buf());
                }
                current = child.parent();
            }
        }
        for list in children.values_mut() {
            list.sort_by_cached_key(|path| {
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase()
            });
        }
        self.root = Some(root);
        self.product_children = Some(children);
    }
    fn request_child_probe(&mut self, path: &Path) {
        #[cfg(test)]
        if let Some(children) = &self.product_children {
            let has_children = children.get(path).is_some_and(|list| !list.is_empty());
            self.child_probes.insert(path.to_path_buf(), has_children);
            if !has_children {
                self.confirmed_leaves.insert(path.to_path_buf());
            }
            return;
        }
        if !self.child_probes.contains_key(path)
            && !self.children.contains_key(path)
            && !self.pending.contains(path)
            && !self.confirmed_leaves.contains(path)
            && !self.denied.contains(path)
            && !self.failed.contains(path)
            && self.enqueue(path.to_path_buf(), JobKind::ProbeChildren)
        {
            // Hide the arrow until a worker finds a visible child directory.
            self.child_probes.insert(path.to_path_buf(), false);
        }
    }
    fn has_visible_children(&self, path: &Path) -> bool {
        self.children.get(path).map_or_else(
            || self.child_probes.get(path) == Some(&true),
            |children| !children.is_empty(),
        )
    }
    fn enqueue(&mut self, path: PathBuf, kind: JobKind) -> bool {
        // Probes must not sit ahead of an explicit listing or navigation on the same volume.
        let lane = search_lane(&path)
            + if kind == JobKind::ProbeChildren {
                VOLUME_LANES
            } else {
                0
            };
        if self.slots[lane].is_none() {
            let slot = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
            let work = slot.clone();
            let policy = self.listing_policy.clone();
            let current = self.listing_generation.clone();
            let tx = self.tx.clone();
            let ctx = self.listing_ctx.clone();
            #[cfg(test)]
            let hook = self.worker_hook.clone();
            #[cfg(test)]
            let progress_hook = self.progress_hook.clone();
            #[cfg(test)]
            let full_hook = self.full_hook.clone();
            std::thread::spawn(move || {
                loop {
                    let (lock, cv) = &*work;
                    let mut job = lock.lock().unwrap();
                    while job.jobs.is_empty() && !job.shutdown {
                        job = cv.wait(job).unwrap();
                    }
                    if job.shutdown {
                        break;
                    }
                    let (generation, path, kind) = job.jobs.pop_front().unwrap();
                    drop(job);
                    if current.load(Ordering::Acquire) != generation {
                        continue;
                    }
                    #[cfg(test)]
                    if let Some(hook) = &hook {
                        hook(&path, false);
                    }
                    if current.load(Ordering::Acquire) != generation {
                        continue;
                    }
                    let mut children = Vec::new();
                    let mut failed = false;
                    // Never hold the policy lock during filesystem resolution.
                    let snapshot = policy.read().ok().map(|p| p.clone());
                    let allowed = snapshot.as_ref().is_some_and(|p| p.allows(&path));
                    if current.load(Ordering::Acquire) != generation {
                        continue;
                    }
                    let reads_entries = matches!(kind, JobKind::Listing | JobKind::ProbeChildren);
                    let allowed = allowed && (reads_entries || path.is_dir());
                    if current.load(Ordering::Acquire) != generation {
                        continue;
                    }
                    let entries = if allowed && reads_entries {
                        match std::fs::read_dir(&path) {
                            Ok(entries) => Some(entries),
                            Err(_) => {
                                failed = true;
                                None
                            }
                        }
                    } else {
                        None
                    };
                    if current.load(Ordering::Acquire) != generation {
                        continue;
                    }
                    let mut last_publish = Instant::now();
                    let mut published_len = 0;
                    if let Some(entries) = entries {
                        for entry in entries {
                            let entry = match entry {
                                Ok(entry) => entry,
                                Err(_) => {
                                    failed = true;
                                    continue;
                                }
                            };
                            if current.load(Ordering::Acquire) != generation {
                                break;
                            }
                            let child = entry.path();
                            match entry.file_type() {
                                Ok(t)
                                    if t.is_dir()
                                        && !t.is_symlink()
                                        && snapshot.as_ref().is_some_and(|p| {
                                            p.locked_root_for(&child)
                                                .is_some_and(|root| same_path(root, &child))
                                                || p.allows(&child)
                                        }) =>
                                {
                                    children.push(child);
                                    if kind == JobKind::ProbeChildren {
                                        break;
                                    }
                                }
                                Ok(_) => {}
                                Err(_) => failed = true,
                            }
                            let due = last_publish.elapsed() >= Duration::from_millis(75);
                            #[cfg(test)]
                            let due = due || (published_len == 0 && progress_hook.is_some());
                            if children.len() != published_len && due {
                                let mut ordered = children.clone();
                                ordered.sort_by_cached_key(|p| {
                                    p.file_name()
                                        .unwrap_or_default()
                                        .to_string_lossy()
                                        .to_lowercase()
                                });
                                let reply = Reply {
                                    generation,
                                    path: path.clone(),
                                    kind,
                                    children: Arc::new(ordered),
                                    allowed,
                                    complete: false,
                                    failed: false,
                                };
                                if tx.try_send(reply).is_ok() {
                                    published_len = children.len();
                                    ctx.request_repaint();
                                    #[cfg(test)]
                                    if let Some(hook) = &progress_hook {
                                        hook();
                                    }
                                }
                                last_publish = Instant::now();
                            }
                        }
                    }
                    if current.load(Ordering::Acquire) != generation {
                        continue;
                    }
                    children.sort_by_cached_key(|p| {
                        p.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .to_lowercase()
                    });
                    let mut reply = Reply {
                        generation,
                        path,
                        kind,
                        children: Arc::new(children),
                        allowed,
                        complete: true,
                        failed,
                    };
                    #[cfg(test)]
                    let mut reported_full = false;
                    loop {
                        if current.load(Ordering::Acquire) != generation {
                            break;
                        }
                        match tx.try_send(reply) {
                            Ok(()) => {
                                ctx.request_repaint();
                                break;
                            }
                            Err(mpsc::TrySendError::Full(returned)) => {
                                #[cfg(test)]
                                if !reported_full {
                                    reported_full = true;
                                    if let Some(hook) = &full_hook {
                                        hook();
                                    }
                                }
                                reply = returned;
                                std::thread::sleep(Duration::from_millis(5));
                            }
                            Err(mpsc::TrySendError::Disconnected(_)) => return,
                        }
                    }
                }
            });
            self.slots[lane] = Some(slot);
        }
        let slot = self.slots[lane].as_ref().unwrap();
        let mut queue = slot.0.lock().unwrap();
        if kind == JobKind::Listing {
            // Only the most recent listing waits per lane. Clear its UI marker
            // so an expanded branch can request it again on a later frame.
            if let Some(index) = queue.jobs.iter().position(|job| job.2 == JobKind::Listing) {
                let (_, replaced, _) = queue.jobs.remove(index).unwrap();
                self.pending.remove(&replaced);
            }
        }
        if queue.jobs.len() >= 64 {
            return false;
        }
        queue.jobs.push_back((self.generation, path, kind));
        slot.1.notify_one();
        true
    }
    fn validate_choice(&mut self, path: PathBuf) {
        self.pending_choice = None;
        if path.is_absolute() && self.enqueue(path.clone(), JobKind::Choice) {
            self.pending_choice = Some(path);
        }
    }
    fn apply_reply(&mut self, reply: Reply) {
        if reply.generation != self.generation {
            return;
        }
        match reply.kind {
            JobKind::ProbeChildren => {
                if reply.allowed && !self.children.contains_key(&reply.path) {
                    if !reply.children.is_empty() {
                        self.child_probes.insert(reply.path, true);
                    } else if !reply.failed && !self.pending.contains(&reply.path) {
                        self.confirmed_leaves.insert(reply.path.clone());
                        self.expanded.remove(&reply.path);
                    }
                }
            }
            JobKind::Listing => {
                if reply.complete {
                    self.pending.remove(&reply.path);
                }
                if reply.failed {
                    self.failed.insert(reply.path);
                } else if reply.allowed {
                    if reply.complete && reply.children.is_empty() {
                        self.confirmed_leaves.insert(reply.path.clone());
                        self.expanded.remove(&reply.path);
                    } else if !reply.children.is_empty() {
                        self.confirmed_leaves.remove(&reply.path);
                    }
                    self.children.insert(reply.path, reply.children);
                } else {
                    self.denied.insert(reply.path);
                }
            }
            JobKind::Favorite => {
                self.pending_favorites.remove(&reply.path);
                if self.favorites.contains(&reply.path) {
                    if reply.allowed {
                        self.valid_favorites.insert(reply.path);
                    } else {
                        self.rejected_favorites.insert(reply.path);
                    }
                }
            }
            JobKind::Choice => {
                if self.pending_choice.as_ref() == Some(&reply.path) {
                    self.pending_choice = None;
                    if reply.allowed {
                        self.choice = Some(FolderChoice {
                            path: reply.path,
                            keep_tree_focus: false,
                        });
                    }
                }
            }
            JobKind::Parent => {
                if self.pending_parent.as_ref() == Some(&reply.path) {
                    self.pending_parent = None;
                    if reply.allowed {
                        self.root = Some(reply.path.clone());
                        self.expanded.insert(reply.path);
                        self.invalidate_search();
                    }
                }
            }
            JobKind::AddFavorite => {
                if self.pending_add_favorites.remove(&reply.path)
                    && reply.allowed
                    && !self.favorites.contains(&reply.path)
                {
                    self.valid_favorites.insert(reply.path.clone());
                    self.favorites.push(reply.path);
                    self.favorites_change = Some(self.favorites.clone());
                }
            }
        }
    }
    fn reset(&mut self) {
        self.invalidate_search();
        self.generation = self.generation.wrapping_add(1);
        self.children.clear();
        self.pending.clear();
        self.confirmed_leaves.clear();
        self.child_probes.clear();
        self.denied.clear();
        self.failed.clear();
        self.valid_favorites.clear();
        self.rejected_favorites.clear();
        self.pending_favorites.clear();
        self.pending_choice = None;
        self.pending_parent = None;
        self.pending_add_favorites.clear();
        self.choice = None;
        self.listing_generation
            .store(self.generation, Ordering::Release);
        for slot in self.slots.iter().flatten() {
            if let Ok(mut queue) = slot.0.lock() {
                queue.jobs.clear();
            }
        }
    }
    pub fn close_search(&mut self) -> bool {
        if !self.search_open {
            return false;
        }
        self.search_open = false;
        self.search_query.clear();
        self.invalidate_search();
        true
    }
    fn invalidate_search(&mut self) {
        self.search_generation.fetch_add(1, Ordering::AcqRel);
        self.search_results.clear();
        self.search_index = 0;
        self.search_truncated = false;
        self.search_scroll = None;
        self.search_deadline = if self.search_open && !self.search_query.trim().is_empty() {
            Some(Instant::now() + Duration::from_millis(180))
        } else {
            None
        };
    }
    fn schedule_search(&mut self) {
        self.invalidate_search();
    }
    fn update_search(&mut self, ctx: &egui::Context) {
        while let Ok(reply) = self.search_rx.try_recv() {
            if reply.generation == self.search_generation.load(Ordering::Acquire)
                && self.search_open
                && !self.show_favorites
            {
                self.search_results = reply.paths;
                self.search_truncated = reply.truncated;
                self.search_index = 0;
                self.reveal_search_result();
            }
        }
        if !self.search_open || self.search_query.trim().is_empty() {
            return;
        }
        if self.show_favorites {
            let q = self.search_query.to_lowercase();
            let results: Vec<_> = self
                .favorites
                .iter()
                .filter(|p| {
                    self.valid_favorites.contains(*p)
                        && p.file_name()
                            .unwrap_or(p.as_os_str())
                            .to_string_lossy()
                            .to_lowercase()
                            .contains(&q)
                })
                .cloned()
                .collect();
            if results != self.search_results {
                self.search_results = results;
                self.search_index = 0;
                self.reveal_search_result();
            }
            self.search_deadline = None;
        } else if let Some(deadline) = self.search_deadline {
            if Instant::now() < deadline {
                ctx.request_repaint_after(deadline.saturating_duration_since(Instant::now()));
                return;
            }
            self.search_deadline = None;
            let Some(root) = self.root.clone() else {
                return;
            };
            let lane = search_lane(&root);
            let slot = self.search_slots[lane].get_or_insert_with(|| {
                let slot: SearchSlot =
                    Arc::new((Mutex::new(SearchQueue::default()), Condvar::new()));
                let worker_slot = slot.clone();
                let policy = self.search_policy.clone();
                let generation = self.search_generation.clone();
                let tx = self.search_tx.clone();
                let ctx = ctx.clone();
                #[cfg(test)]
                let hook = self.worker_hook.clone();
                std::thread::spawn(move || {
                    loop {
                        let (lock, cv) = &*worker_slot;
                        let mut queue = lock.lock().unwrap();
                        while queue.pending.is_none() && !queue.shutdown {
                            queue = cv.wait(queue).unwrap();
                        }
                        if queue.shutdown {
                            break;
                        }
                        let job = queue.pending.take().unwrap();
                        drop(queue);
                        if generation.load(Ordering::Acquire) != job.generation {
                            continue;
                        }
                        let Some(snapshot) = policy.read().ok().map(|p| p.clone()) else {
                            continue;
                        };
                        if generation.load(Ordering::Acquire) != job.generation {
                            continue;
                        }
                        #[cfg(test)]
                        if let Some(hook) = &hook {
                            hook(&job.root, true);
                        }
                        if generation.load(Ordering::Acquire) != job.generation {
                            continue;
                        }
                        let (paths, truncated) = search_folders(
                            &job.root,
                            &job.query,
                            &snapshot,
                            &generation,
                            job.generation,
                        );
                        if generation.load(Ordering::Acquire) == job.generation {
                            let _ = tx.send(SearchReply {
                                generation: job.generation,
                                paths,
                                truncated,
                            });
                            ctx.request_repaint();
                        }
                    }
                });
                slot
            });
            let mut queue = slot.0.lock().unwrap();
            queue.pending = Some(SearchJob {
                root,
                query: self.search_query.trim().to_owned(),
                generation: self.search_generation.load(Ordering::Acquire),
            });
            slot.1.notify_one();
        }
    }
    fn reveal_search_result(&mut self) {
        let Some(path) = self.search_results.get(self.search_index).cloned() else {
            return;
        };
        if !self.show_favorites
            && let Some(root) = &self.root
        {
            for ancestor in path.ancestors().skip(1) {
                if !ancestor.starts_with(root) {
                    break;
                }
                self.expanded.insert(ancestor.to_path_buf());
            }
        }
        self.search_scroll = Some(path);
    }
    fn move_search(&mut self, next: bool) {
        let n = self.search_results.len();
        if n == 0 {
            return;
        }
        self.search_index = if next {
            (self.search_index + 1) % n
        } else {
            (self.search_index + n - 1) % n
        };
        self.reveal_search_result();
    }
    pub(crate) fn take_choice(&mut self) -> Option<FolderChoice> {
        self.choice.take()
    }
    pub(crate) fn keyboard_id() -> egui::Id {
        egui::Id::unique("folder-tree-keyboard-focus")
    }
    pub fn request_tree_focus(&mut self, ctx: &egui::Context, active: Option<&Path>) {
        self.show_favorites = false;
        self.focus_folder_rows(ctx, active);
    }
    pub(crate) fn focus_folder_rows(&mut self, ctx: &egui::Context, active: Option<&Path>) {
        self.keyboard_cursor = active
            .map(Path::to_path_buf)
            .or_else(|| self.current.clone());
        self.keyboard_scroll = true;
        ctx.memory_mut(|memory| {
            memory.request_focus(Self::keyboard_id());
            memory.move_focus(egui::FocusDirection::None);
            memory.set_focus_lock_filter(
                Self::keyboard_id(),
                egui::EventFilter {
                    tab: true,
                    vertical_arrows: true,
                    horizontal_arrows: true,
                    ..Default::default()
                },
            );
        });
    }
    pub fn take_spatial_exit(&mut self) -> Option<(egui::Key, egui::Rect)> {
        self.spatial_exit.take()
    }
    pub fn focus_at(&mut self, ctx: &egui::Context, point: egui::Pos2) -> bool {
        let row = self
            .navigation_rows
            .iter()
            .min_by(|a, b| {
                (a.1.center().y - point.y)
                    .abs()
                    .total_cmp(&(b.1.center().y - point.y).abs())
            })
            .cloned();
        let control = self
            .navigation_controls
            .iter()
            .min_by(|a, b| {
                (a.response.rect.center().y - point.y)
                    .abs()
                    .total_cmp(&(b.response.rect.center().y - point.y).abs())
            })
            .map(|c| (c.response.id, c.response.rect));
        if let Some((id, rect)) = control
            && row.as_ref().is_none_or(|(_, r)| {
                (rect.center().y - point.y).abs() < (r.center().y - point.y).abs()
            })
        {
            self.focus_control(ctx, id);
            return true;
        }
        if let Some((path, _)) = row {
            self.keyboard_cursor = Some(path);
            self.keyboard_scroll = true;
            ctx.memory_mut(|m| {
                m.request_focus(Self::keyboard_id());
                m.move_focus(egui::FocusDirection::None);
            });
            return true;
        }
        false
    }
    pub fn has_keyboard_focus(&self, ctx: &egui::Context) -> bool {
        self.open && ctx.memory(|memory| memory.has_focus(Self::keyboard_id()))
    }
    pub fn has_navigation_focus(&self, ctx: &egui::Context) -> bool {
        self.has_keyboard_focus(ctx)
            || self.open
                && ctx
                    .memory(|m| m.focused())
                    .is_some_and(|id| self.navigation_controls.iter().any(|c| c.response.id == id))
    }
    // The first two controls are the two sides of one tab strip.
    pub(crate) fn tab_ids(&self, ctx: &egui::Context) -> Vec<egui::Id> {
        let focused = ctx.memory(|m| m.focused());
        let mut ids = Vec::new();
        for (index, control) in self.navigation_controls.iter().enumerate() {
            if self.favorite_remove_ids.contains_key(&control.response.id) {
                continue;
            }
            if index == 1 {
                if focused == Some(control.response.id) && !ids.is_empty() {
                    ids[0] = control.response.id;
                }
                continue;
            }
            ids.push(control.response.id);
        }
        ids.push(Self::keyboard_id());
        ids.extend(
            self.navigation_controls
                .iter()
                .map(|control| control.response.id)
                .filter(|id| self.favorite_remove_ids.contains_key(id)),
        );
        ids
    }

    pub(crate) fn navigation_ids(&self) -> Vec<egui::Id> {
        self.navigation_controls
            .iter()
            .map(|control| control.response.id)
            .chain(std::iter::once(Self::keyboard_id()))
            .collect()
    }

    fn navigation_control(
        controls: &mut Vec<NavigationControl>,
        response: egui::Response,
        text_edit: bool,
    ) -> egui::Response {
        if response.enabled() && response.sense.is_focusable() {
            if response.has_focus() {
                response.scroll_to_me(None);
            }
            controls.push(NavigationControl {
                response: response.clone(),
                text_edit,
            });
        }
        response
    }
    fn parent_target(&self) -> Option<PathBuf> {
        self.root
            .as_ref()
            .filter(|r| !self.denied.contains(*r) && !self.failed.contains(*r))?
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
    }
    fn request_parent(&mut self) {
        if self.pending_parent.is_none()
            && let Some(parent) = self.parent_target()
            && self.enqueue(parent.clone(), JobKind::Parent)
        {
            self.pending_parent = Some(parent);
        }
    }
    fn focus_control(&self, ctx: &egui::Context, id: egui::Id) {
        ctx.memory_mut(|m| {
            m.request_focus(id);
            m.move_focus(egui::FocusDirection::None);
        });
    }
    fn controls_keys(&mut self, ctx: &egui::Context) -> bool {
        let focused = ctx.memory(|m| m.focused());
        let Some(control) = self
            .navigation_controls
            .iter()
            .find(|c| Some(c.response.id) == focused)
        else {
            return false;
        };
        let current = control.response.rect;
        let key = ctx.input_mut(|i| {
            [
                egui::Key::ArrowUp,
                egui::Key::ArrowDown,
                egui::Key::ArrowLeft,
                egui::Key::ArrowRight,
            ]
            .into_iter()
            .filter(|k| {
                !control.text_edit || matches!(k, egui::Key::ArrowUp | egui::Key::ArrowDown)
            })
            .find(|key| i.consume_key(egui::Modifiers::NONE, *key))
        });
        let Some(key) = key else {
            return false;
        };
        if key == egui::Key::ArrowLeft
            && let Some(path) = focused.and_then(|id| self.favorite_remove_ids.get(&id))
        {
            self.keyboard_cursor = Some(path.clone());
            self.focus_control(ctx, Self::keyboard_id());
            return true;
        }
        ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
        let horizontal = matches!(key, egui::Key::ArrowLeft | egui::Key::ArrowRight);
        let forward = matches!(key, egui::Key::ArrowDown | egui::Key::ArrowRight);
        let next = self
            .navigation_controls
            .iter()
            .filter(|c| Some(c.response.id) != focused)
            .filter_map(|c| {
                let delta = c.response.rect.center() - current.center();
                let primary =
                    if horizontal { delta.x } else { delta.y } * if forward { 1.0 } else { -1.0 };
                let cross = if horizontal {
                    delta.y.abs()
                } else {
                    delta.x.abs()
                };
                (primary > 1.0
                    && (!horizontal
                        || cross <= current.height().max(c.response.rect.height()) * 0.6))
                    .then_some((
                        c.response.id,
                        if horizontal {
                            primary + cross * 2.0
                        } else {
                            primary * 1000.0 + cross
                        },
                    ))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((id, _)) = next {
            self.focus_control(ctx, id);
        } else if matches!(key, egui::Key::ArrowUp | egui::Key::ArrowRight) {
            self.spatial_exit = Some((key, current));
        } else if key == egui::Key::ArrowDown {
            self.keyboard_scroll = true;
            self.focus_control(ctx, Self::keyboard_id());
        }
        true
    }
    fn cursor_is_visible(&self, cursor: &Path) -> bool {
        if self.show_favorites {
            return self.valid_favorites.contains(cursor);
        }
        let Some(root) = &self.root else { return false };
        if !cursor.starts_with(root) {
            return false;
        }
        let mut child = cursor;
        loop {
            if self.denied.contains(child) || self.failed.contains(child) {
                return false;
            }
            if child == root {
                return true;
            }
            let Some(parent) = child.parent() else {
                return false;
            };
            if !parent.starts_with(root) || !self.expanded.contains(parent) {
                return false;
            }
            let Some(siblings) = self.children.get(parent) else {
                return false;
            };
            let name = child
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            let index = siblings.partition_point(|path| {
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase()
                    < name
            });
            if !siblings[index..]
                .iter()
                .take_while(|path| {
                    path.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_lowercase()
                        == name
                })
                .any(|path| path == child)
            {
                return false;
            }
            child = parent;
        }
    }
    fn visible_folders(&self) -> Vec<PathBuf> {
        if self.show_favorites {
            return self
                .favorites
                .iter()
                .filter(|p| self.valid_favorites.contains(*p))
                .cloned()
                .collect();
        }
        let Some(root) = self.root.as_ref().filter(|p| {
            self.is_locked_root(p) || (!self.denied.contains(*p) && !self.failed.contains(*p))
        }) else {
            return Vec::new();
        };
        let mut result = Vec::new();
        let mut stack = vec![root.clone()];
        while let Some(path) = stack.pop() {
            if !self.is_locked_root(&path)
                && self.expanded.contains(&path)
                && let Some(children) = self.children.get(&path)
            {
                stack.extend(children.iter().rev().cloned());
            }
            result.push(path);
        }
        result
    }
    pub fn handle_tree_keys(&mut self, ctx: &egui::Context) {
        if !self.has_navigation_focus(ctx) || egui::Popup::is_any_open(ctx) {
            return;
        }
        if !ctx.text_edit_focused()
            && crate::shortcuts::consume(
                ctx,
                &crate::shortcuts::current(ctx),
                crate::shortcuts::Action::ParentFolder,
                false,
            )
        {
            self.request_parent();
            return;
        }
        if self.controls_keys(ctx) || !self.has_keyboard_focus(ctx) || ctx.text_edit_focused() {
            return;
        }
        if crate::shortcuts::consume(
            ctx,
            &crate::shortcuts::current(ctx),
            crate::shortcuts::Action::Favorite,
            false,
        ) {
            if let Some(path) = self.keyboard_anchor.clone() {
                self.toggle_favorite(&path);
            }
            return;
        }
        let mut keys = Vec::new();
        ctx.input_mut(|input| {
            input.events.retain(|event| {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = event
                    && !modifiers.ctrl
                    && !modifiers.alt
                    && !modifiers.mac_cmd
                    && matches!(
                        key,
                        egui::Key::ArrowUp
                            | egui::Key::ArrowDown
                            | egui::Key::ArrowLeft
                            | egui::Key::ArrowRight
                            | egui::Key::PageUp
                            | egui::Key::PageDown
                            | egui::Key::Plus
                            | egui::Key::Minus
                            | egui::Key::Enter
                    )
                {
                    keys.push(*key);
                    return false;
                }
                true
            });
            if keys
                .iter()
                .any(|k| matches!(k, egui::Key::Plus | egui::Key::Minus))
            {
                input.events.retain(
                    |event| !matches!(event, egui::Event::Text(text) if text == "+" || text == "-"),
                );
            }
        });
        if !keys.is_empty() {
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
        }
        for key in keys {
            let visible = self.visible_folders();
            let Some(index) = self
                .keyboard_cursor
                .as_ref()
                .and_then(|cursor| visible.iter().position(|p| p == cursor))
                .or_else(|| (!visible.is_empty()).then_some(0))
            else {
                continue;
            };
            let path = visible[index].clone();
            match key {
                egui::Key::ArrowUp => {
                    if index == 0 {
                        if let Some(control) = self.navigation_controls.iter().max_by(|a, b| {
                            a.response
                                .rect
                                .center()
                                .y
                                .total_cmp(&b.response.rect.center().y)
                        }) {
                            self.focus_control(ctx, control.response.id);
                        }
                    } else {
                        self.keyboard_cursor = Some(visible[index - 1].clone());
                    }
                }
                egui::Key::ArrowDown => {
                    self.keyboard_cursor = Some(visible[(index + 1).min(visible.len() - 1)].clone())
                }
                egui::Key::PageUp | egui::Key::PageDown => {
                    let target = if key == egui::Key::PageUp {
                        index.saturating_sub(self.page_rows)
                    } else {
                        index.saturating_add(self.page_rows).min(visible.len() - 1)
                    };
                    self.keyboard_cursor = Some(visible[target].clone());
                }
                egui::Key::ArrowRight
                    if self.show_favorites
                        || self.expanded.contains(&path)
                        || self.confirmed_leaves.contains(&path)
                        || self.is_locked_root(&path) =>
                {
                    if let Some((_, rect)) = self.navigation_rows.iter().find(|(p, _)| *p == path) {
                        self.spatial_exit = Some((key, *rect));
                    }
                }
                egui::Key::ArrowRight | egui::Key::Plus
                    if !self.show_favorites
                        && !self.confirmed_leaves.contains(&path)
                        && !self.is_locked_root(&path) =>
                {
                    self.expanded.insert(path.clone());
                    self.request(path);
                }
                egui::Key::ArrowLeft | egui::Key::Minus if !self.show_favorites => {
                    if !self.expanded.remove(&path)
                        && key == egui::Key::ArrowLeft
                        && let Some(parent) =
                            path.parent().filter(|p| visible.iter().any(|v| v == p))
                    {
                        self.keyboard_cursor = Some(parent.to_path_buf());
                    }
                }
                egui::Key::Enter => {
                    self.choice = Some(FolderChoice {
                        path,
                        keep_tree_focus: true,
                    });
                }
                _ => {}
            }
            self.keyboard_scroll = true;
        }
    }
    pub fn set_favorites(&mut self, favorites: Vec<PathBuf>) {
        if self.favorites != favorites {
            self.valid_favorites.retain(|p| favorites.contains(p));
            self.rejected_favorites.retain(|p| favorites.contains(p));
            self.favorites = favorites;
        }
    }
    #[cfg(test)]
    pub(crate) fn visual_show_favorites(&mut self) {
        self.show_favorites = true;
    }
    fn remove_favorite(&mut self, path: &Path) {
        self.pending_add_favorites.remove(path);
        self.valid_favorites.remove(path);
        self.rejected_favorites.remove(path);
        self.favorites.retain(|favorite| favorite != path);
        self.favorites_change = Some(self.favorites.clone());
    }
    fn toggle_favorite(&mut self, path: &Path) {
        if self.is_locked_root(path) {
            return;
        }
        if self.favorites.iter().any(|favorite| favorite == path) {
            self.remove_favorite(path);
        } else if !self.pending_add_favorites.remove(path)
            && self.enqueue(path.to_path_buf(), JobKind::AddFavorite)
        {
            self.pending_add_favorites.insert(path.to_path_buf());
        }
    }
    pub fn take_favorites_change(&mut self) -> Option<Vec<PathBuf>> {
        self.favorites_change.take()
    }
    pub fn reset_width(&mut self) {
        self.width = 300.0;
    }
    pub fn width(&self, bounds: egui::Rect) -> f32 {
        self.width.min((bounds.width() - 160.0).max(0.0))
    }
    pub fn resize_width(&mut self, requested: f32, bounds: egui::Rect) {
        if requested <= 8.0 {
            self.open = false;
        } else {
            self.width = requested.min((bounds.width() - 160.0).max(0.0));
        }
    }
    pub fn visible_width(
        &self,
        ctx: &egui::Context,
        bounds: egui::Rect,
        reduce_motion: bool,
    ) -> f32 {
        let animation = ctx.animate_bool_with_time(
            egui::Id::unique("folder-drawer-animation"),
            self.open,
            if reduce_motion { 0.0 } else { 0.24 },
        );
        if animation > 0.0 && animation < 1.0 {
            ctx.request_repaint();
        }
        self.width(bounds) * animation
    }
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        policy: &Arc<RwLock<PrivacySnapshot>>,
        current: Option<&Path>,
        bounds: egui::Rect,
        reduce_motion: bool,
    ) {
        let visible = self.visible_width(ctx, bounds, reduce_motion);
        if visible <= 0.0 {
            return;
        }
        let identity = policy
            .read()
            .ok()
            .map(|p| (p.epoch, p.unlocked, p.folders.clone()));
        if self.identity != identity {
            self.identity = identity;
            self.reset();
        }
        let current = current.map(|path| {
            self.identity
                .as_ref()
                .filter(|(_, unlocked, _)| !unlocked)
                .and_then(|(_, _, roots)| {
                    roots
                        .iter()
                        .filter(|root| crate::privacy::is_under(path, root))
                        .min_by_key(|root| root.components().count())
                })
                .filter(|root| !same_path(root, path))
                .map_or(path, PathBuf::as_path)
                .to_owned()
        });
        let current = current.as_deref();
        if self.current.as_deref() != current {
            self.current = current.map(Path::to_path_buf);
            self.path_input = current
                .map(crate::path_display::display_path)
                .unwrap_or_default();
            let within_root = match (&self.root, current) {
                (Some(root), Some(current)) => current.starts_with(root),
                _ => false,
            };
            if !within_root {
                self.root = self.current.clone();
                self.expanded.clear();
                self.reset();
            }
            if let Some(current) = current
                && let Some(root) = &self.root
            {
                for ancestor in current.ancestors() {
                    if !ancestor.starts_with(root) {
                        break;
                    }
                    self.expanded.insert(ancestor.to_path_buf());
                }
            }
        }
        let mut drained = 0;
        while drained < 8 {
            let Ok(reply) = self.rx.try_recv() else { break };
            self.apply_reply(reply);
            drained += 1;
        }
        if drained == 8 {
            ctx.request_repaint();
        }
        if self.show_favorites {
            for path in self.favorites.clone() {
                if !self.valid_favorites.contains(&path)
                    && !self.rejected_favorites.contains(&path)
                    && !self.pending_favorites.contains(&path)
                    && self.enqueue(path.clone(), JobKind::Favorite)
                {
                    self.pending_favorites.insert(path);
                }
            }
        }
        if self.open && !ctx.text_edit_focused() {
            let shortcuts = crate::shortcuts::current(ctx);
            let text_slash_enabled =
                crate::shortcuts::bindings(&shortcuts, &crate::shortcuts::Action::FolderSearch)
                    .iter()
                    .any(|b| b.key == "Slash" && !b.ctrl && !b.shift && !b.alt);
            let shortcut = crate::shortcuts::consume(
                ctx,
                &shortcuts,
                crate::shortcuts::Action::FolderSearch,
                false,
            ) || text_slash_enabled
                && ctx.input(|i| {
                    i.events
                        .iter()
                        .any(|event| matches!(event,egui::Event::Text(text) if text=="/"))
                });
            if shortcut {
                ctx.input_mut(|i| {
                    i.events
                        .retain(|event| !matches!(event, egui::Event::Text(text) if text == "/"))
                });
                self.search_open = true;
                self.search_focus = true;
            }
        }
        self.update_search(ctx);
        let root = self.root.clone();
        if !self.show_favorites
            && let Some(root) = &root
            && self.expanded.contains(root)
        {
            self.request(root.clone());
        }
        self.keyboard_anchor = self
            .keyboard_cursor
            .as_ref()
            .filter(|cursor| self.cursor_is_visible(cursor))
            .cloned()
            .or_else(|| {
                if self.show_favorites {
                    self.favorites
                        .iter()
                        .find(|p| self.valid_favorites.contains(*p))
                        .cloned()
                } else {
                    root.clone()
                        .filter(|p| !self.denied.contains(p) && !self.failed.contains(p))
                }
            });
        let width = self.width(bounds);
        let mut controls = Vec::new();
        self.navigation_rows.clear();
        self.favorite_remove_ids.clear();
        egui::Area::new(egui::Id::unique("folder-drawer"))
            .order(egui::Order::Foreground)
            .fixed_pos(bounds.left_top() + egui::vec2(visible - width, 0.0))
            .constrain(false)
            .show(ctx, |ui| {
                if self.keyboard_anchor.is_none() {
                    ui.interact(
                        ui.max_rect(),
                        Self::keyboard_id(),
                        egui::Sense::focusable_noninteractive(),
                    );
                }
                ui.set_clip_rect(ui.clip_rect().intersect(bounds).intersect(
                    egui::Rect::from_min_max(
                        bounds.min,
                        egui::pos2(bounds.left() + visible, bounds.bottom()),
                    ),
                ));
                egui::Frame::new()
                    .fill(crate::theme::surface(ui.ctx()))
                    .inner_margin(10)
                    .show(ui, |ui| {
                        ui.set_min_size(egui::vec2(
                            (width - 20.0).max(0.0),
                            (bounds.height() - 20.0).max(0.0),
                        ));
                        ui.set_max_size(egui::vec2(
                            (width - 20.0).max(0.0),
                            (bounds.height() - 20.0).max(0.0),
                        ));
                        let tab_font = egui::TextStyle::Button.resolve(ui.style());
                        let header_height = (ui
                            .painter()
                            .layout_no_wrap(
                                tr("favorites").to_owned(),
                                tab_font,
                                ui.visuals().text_color(),
                            )
                            .size()
                            .y
                            + 2.0 * ui.spacing().button_padding.y)
                            .max(32.0);
                        let (header_rect, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), header_height),
                            egui::Sense::hover(),
                        );
                        let close_rect = egui::Rect::from_min_size(
                            egui::pos2(header_rect.right() - 32.0, header_rect.center().y - 16.0),
                            egui::vec2(32.0, 32.0),
                        );
                        let tabs_rect = egui::Rect::from_min_max(
                            header_rect.min,
                            egui::pos2(
                                (close_rect.left() - 4.0).max(header_rect.left()),
                                header_rect.bottom(),
                            ),
                        );
                        let tab_width = [tr("folders"), tr("favorites")]
                            .iter()
                            .map(|label| {
                                ui.painter()
                                    .layout_no_wrap(
                                        (*label).to_owned(),
                                        egui::TextStyle::Button.resolve(ui.style()),
                                        ui.visuals().text_color(),
                                    )
                                    .size()
                                    .x
                                    + 24.0
                            })
                            .sum::<f32>();
                        let compact_tools = tab_width + 56.0 + 3.0 * ui.spacing().item_spacing.x
                            > tabs_rect.width();
                        ui.scope_builder(
                            egui::UiBuilder::new()
                                .max_rect(tabs_rect)
                                .layout(egui::Layout::left_to_right(egui::Align::Center)),
                            |ui| {
                                ui.set_clip_rect(ui.clip_rect().intersect(tabs_rect));
                                egui::ScrollArea::horizontal()
                                    .id_salt("folder-header-scroll")
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| {
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(ui.available_width(), header_height),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.set_min_height(header_height);
                                                if compact_tools {
                                                    ui.spacing_mut().button_padding.x = 5.0;
                                                    ui.spacing_mut().item_spacing.x = 6.0;
                                                }
                                                let folder = Self::tab_button(
                                                    ui,
                                                    !self.show_favorites,
                                                    tr("folders"),
                                                );
                                                Self::navigation_control(
                                                    &mut controls,
                                                    folder.clone(),
                                                    false,
                                                );
                                                if folder.clicked() && self.show_favorites {
                                                    self.show_favorites = false;
                                                    self.schedule_search();
                                                }
                                                let favorite = Self::tab_button(
                                                    ui,
                                                    self.show_favorites,
                                                    tr("favorites"),
                                                );
                                                Self::navigation_control(
                                                    &mut controls,
                                                    favorite.clone(),
                                                    false,
                                                );
                                                if favorite.clicked() && !self.show_favorites {
                                                    self.show_favorites = true;
                                                    self.schedule_search();
                                                }
                                                let selected = if self.show_favorites {
                                                    favorite.rect
                                                } else {
                                                    folder.rect
                                                };
                                                let line_y = header_rect.bottom();
                                                if selected.bottom() < line_y {
                                                    ui.painter().rect_filled(
                                                        egui::Rect::from_min_max(
                                                            egui::pos2(
                                                                selected.left(),
                                                                selected.bottom() - 1.0,
                                                            ),
                                                            egui::pos2(selected.right(), line_y),
                                                        ),
                                                        0.0,
                                                        crate::theme::accent(ui.ctx()),
                                                    );
                                                }
                                                let keys = crate::shortcuts::bindings(
                                                    &crate::shortcuts::current(ui.ctx()),
                                                    &crate::shortcuts::Action::FolderSearch,
                                                )
                                                .iter()
                                                .map(crate::shortcuts::Binding::display)
                                                .collect::<Vec<_>>()
                                                .join(" / ");
                                                let search_help = if keys.is_empty() {
                                                    tr("find-folder").to_owned()
                                                } else {
                                                    trf(
                                                        "find-folder-2",
                                                        &[("keys", (keys).to_string())],
                                                    )
                                                };
                                                if compact_tools {
                                                    let overflow = Self::navigation_control(
                                                        &mut controls,
                                                        ui.button("…").on_hover_text(tr(
                                                            "folder-more-actions",
                                                        )),
                                                        false,
                                                    );
                                                    crate::menu_navigation::popup(
                                                        &overflow,
                                                        None,
                                                        |ui, menu| {
                                                            if menu
                                                                .item(ui.button(&search_help))
                                                                .clicked()
                                                            {
                                                                self.search_open = true;
                                                                self.search_focus = true;
                                                                ui.close();
                                                            }
                                                            if menu
                                                                .item(ui.button(tr("refresh")))
                                                                .clicked()
                                                            {
                                                                self.reset();
                                                                ui.close();
                                                            }
                                                        },
                                                    );
                                                    #[cfg(test)]
                                                    ui.ctx().data_mut(|d| {
                                                        d.insert_temp(
                                                            egui::Id::unique(
                                                                "folder-header-test-rects",
                                                            ),
                                                            (
                                                                folder.rect,
                                                                favorite.rect,
                                                                overflow.rect,
                                                                overflow.rect,
                                                            ),
                                                        )
                                                    });
                                                } else {
                                                    let search = Self::navigation_control(
                                                        &mut controls,
                                                        Self::header_icon(ui, true, &search_help),
                                                        false,
                                                    );
                                                    if search.clicked() {
                                                        self.search_open = true;
                                                        self.search_focus = true;
                                                    }
                                                    let refresh = Self::navigation_control(
                                                        &mut controls,
                                                        Self::header_icon(ui, false, tr("refresh")),
                                                        false,
                                                    );
                                                    if refresh.clicked() {
                                                        self.reset();
                                                    }
                                                    #[cfg(test)]
                                                    ui.ctx().data_mut(|d| {
                                                        d.insert_temp(
                                                            egui::Id::unique(
                                                                "folder-header-test-rects",
                                                            ),
                                                            (
                                                                folder.rect,
                                                                favorite.rect,
                                                                search.rect,
                                                                refresh.rect,
                                                            ),
                                                        )
                                                    });
                                                }
                                            },
                                        );
                                    });
                            },
                        );
                        ui.scope_builder(
                            egui::UiBuilder::new()
                                .max_rect(close_rect)
                                .layout(egui::Layout::top_down(egui::Align::Min)),
                            |ui| {
                                let close = Self::navigation_control(
                                    &mut controls,
                                    Self::close_button(ui),
                                    false,
                                );
                                #[cfg(test)]
                                ui.ctx().data_mut(|d| {
                                    d.insert_temp(
                                        egui::Id::unique("folder-close-test-rect"),
                                        close.rect,
                                    )
                                });
                                if close.clicked() {
                                    self.open = false;
                                }
                            },
                        );
                        ui.painter().line_segment(
                            [
                                egui::pos2(header_rect.left() - 10.0, header_rect.bottom()),
                                egui::pos2(header_rect.right() + 10.0, header_rect.bottom()),
                            ],
                            egui::Stroke::new(2.0, crate::theme::accent(ui.ctx())),
                        );
                        ui.add_space(2.0);
                        if self.search_open {
                            ui.horizontal(|ui| {
                                let width = (ui.available_width() - 110.0).max(20.0);
                                let response = ui.add_sized(
                                    [width, 28.0],
                                    crate::widgets::text_input(
                                        egui::TextEdit::singleline(&mut self.search_query)
                                            .id(egui::Id::unique("folder-search-input"))
                                            .hint_text(tr("find-folder")),
                                    ),
                                );
                                Self::navigation_control(&mut controls, response.clone(), true);
                                if self.search_focus {
                                    response.request_focus();
                                    self.search_focus = false;
                                }
                                if response.changed() {
                                    self.schedule_search();
                                }
                                if Self::navigation_control(
                                    &mut controls,
                                    Self::search_arrow(ui, false),
                                    false,
                                )
                                .clicked()
                                {
                                    self.move_search(false);
                                }
                                if Self::navigation_control(
                                    &mut controls,
                                    Self::search_arrow(ui, true),
                                    false,
                                )
                                .clicked()
                                {
                                    self.move_search(true);
                                }
                                let n = self.search_results.len();
                                ui.label(if n == 0 {
                                    "0/0".to_owned()
                                } else {
                                    format!(
                                        "{}/{}{}",
                                        crate::number_format::integer(
                                            (self.search_index + 1) as u64
                                        ),
                                        crate::number_format::integer(n as u64),
                                        if self.search_truncated { "+" } else { "" }
                                    )
                                });
                            });
                        }
                        if !self.show_favorites {
                            ui.horizontal(|ui| {
                                let input_width = (ui.available_width() - 34.0).max(20.0);
                                let field = egui::Id::unique("folder-path-input");
                                let color = ui.visuals().text_color();
                                let font = egui::TextStyle::Body.resolve(ui.style());
                                let preview = (!self.path_input.is_empty()
                                    && !ui.memory(|memory| memory.has_focus(field)))
                                .then(|| {
                                    crate::widgets::middle_ellipsize_path(
                                        ui,
                                        &self.path_input,
                                        input_width - 16.0,
                                        &font,
                                    )
                                })
                                .filter(|text| text != &self.path_input);
                                let response = ui.add_sized(
                                    [input_width, 28.0],
                                    crate::widgets::text_input(
                                        egui::TextEdit::singleline(&mut self.path_input)
                                            .id(field)
                                            .text_color(if preview.is_some() {
                                                egui::Color32::TRANSPARENT
                                            } else {
                                                color
                                            })
                                            .hint_text(tr("folder-path")),
                                    ),
                                );
                                if let Some(preview) = preview {
                                    ui.painter().with_clip_rect(response.rect).text(
                                        response.rect.left_center() + egui::vec2(8.0, 0.0),
                                        egui::Align2::LEFT_CENTER,
                                        preview,
                                        font,
                                        color,
                                    );
                                }
                                let response = response.on_hover_text(&self.path_input);
                                Self::navigation_control(&mut controls, response.clone(), true);
                                if response.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                {
                                    let path = PathBuf::from(self.path_input.trim());
                                    self.validate_choice(path);
                                }
                                let favorite =
                                    current.is_some_and(|p| self.favorites.iter().any(|f| f == p));
                                let star = Self::star_button(
                                    ui,
                                    favorite,
                                    tr("add-or-remove-the-current-folder-from-favorites"),
                                )
                                .on_hover_text(tr(
                                    "add-or-remove-the-current-folder-from-favorites",
                                ));
                                if Self::navigation_control(&mut controls, star, false).clicked()
                                    && let Some(path) = current
                                {
                                    self.toggle_favorite(path);
                                }
                            });
                            let parent = self.parent_target();
                            ui.horizontal(|ui| {
                                let enabled = parent.is_some() && self.pending_parent.is_none();
                                let response =
                                    ui.add_enabled_ui(enabled, Self::parent_button).inner;
                                Self::navigation_control(&mut controls, response.clone(), false);
                                if response.clicked() {
                                    self.request_parent();
                                }
                            });
                        }
                        ui.add_space(6.0);
                        ui.separator();
                        if self.show_favorites {
                            let favorites: Vec<_> = self
                                .favorites
                                .iter()
                                .filter(|p| self.valid_favorites.contains(*p))
                                .cloned()
                                .collect();
                            egui::ScrollArea::vertical()
                                .animated(!reduce_motion)
                                .show(ui, |ui| {
                                    self.prepare_folder_scroll(ui, false);
                                    if favorites.is_empty() {
                                        ui.label(tr("no-favorite-folders"));
                                    }
                                    for path in favorites {
                                        if let Some(remove) =
                                            self.folder_row(ui, &path, 0, false, reduce_motion)
                                        {
                                            self.favorite_remove_ids.insert(remove.id, path);
                                            Self::navigation_control(&mut controls, remove, false);
                                        }
                                    }
                                });
                        } else {
                            match root.as_ref() {
                                None => {
                                    ui.label(tr("no-folder-selected"));
                                }
                                Some(root)
                                    if self.denied.contains(root) && !self.is_locked_root(root) =>
                                {
                                    ui.label(tr("the-folder-is-inaccessible"));
                                }
                                Some(root) if self.failed.contains(root) => {
                                    ui.label(tr("could-not-load-the-folder-try-refreshing-it"));
                                }
                                Some(root) => {
                                    egui::ScrollArea::vertical().animated(!reduce_motion).show(
                                        ui,
                                        |ui| {
                                            self.prepare_folder_scroll(ui, true);
                                            self.node(ui, root, 0, reduce_motion);
                                        },
                                    );
                                }
                            }
                        }
                    });
            });
        self.navigation_controls = controls;
        if let Some(control) = self
            .navigation_controls
            .iter()
            .find(|c| c.response.has_focus())
        {
            if !control.text_edit {
                ctx.layer_painter(control.response.layer_id)
                    .with_clip_rect(control.response.interact_rect)
                    .rect_stroke(
                        control.response.rect.shrink(0.5),
                        4.0,
                        egui::Stroke::new(1.5, egui::Color32::WHITE),
                        egui::StrokeKind::Inside,
                    );
            }
            ctx.memory_mut(|m| {
                m.set_focus_lock_filter(
                    control.response.id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        tab: true,
                        ..Default::default()
                    },
                )
            });
        }
    }
    fn search_arrow(ui: &mut egui::Ui, next: bool) -> egui::Response {
        let label = if next {
            tr("next-result")
        } else {
            tr("previous-result")
        };
        let (rect, response) = ui.allocate_exact_size(egui::vec2(24.0, 28.0), egui::Sense::click());
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
        if response.hovered() || response.has_focus() {
            ui.painter()
                .rect_filled(rect, 6.0, ui.visuals().widgets.hovered.bg_fill);
        }
        let c = rect.center();
        let d = if next { 1.0 } else { -1.0 };
        ui.painter().add(egui::Shape::line(
            vec![
                c + egui::vec2(-5.0, -d * 2.5),
                c + egui::vec2(0.0, d * 2.5),
                c + egui::vec2(5.0, -d * 2.5),
            ],
            egui::Stroke::new(1.6, ui.visuals().text_color()),
        ));
        response.on_hover_text(label)
    }
    fn tab_button(ui: &mut egui::Ui, selected: bool, title: &str) -> egui::Response {
        let text = if selected {
            egui::RichText::new(title).color(crate::theme::on_accent(ui.ctx()))
        } else {
            egui::RichText::new(title)
        };
        let mut button = egui::Button::new(text)
            .selected(selected)
            .corner_radius(egui::CornerRadius {
                nw: 6,
                ne: 6,
                sw: 0,
                se: 0,
            })
            .wrap_mode(egui::TextWrapMode::Extend);
        if selected {
            button = button.fill(crate::theme::accent(ui.ctx()));
        }
        ui.add(button)
    }
    fn parent_button(ui: &mut egui::Ui) -> egui::Response {
        let keys = crate::shortcuts::bindings(
            &crate::shortcuts::current(ui.ctx()),
            &crate::shortcuts::Action::ParentFolder,
        )
        .iter()
        .map(crate::shortcuts::Binding::display)
        .collect::<Vec<_>>()
        .join(" / ");
        let label = if keys.is_empty() {
            tr("parent-folder").to_owned()
        } else {
            trf("parent-folder-2", &[("keys", (keys).to_string())])
        };
        let (rect, response) = ui.allocate_exact_size(egui::vec2(32.0, 28.0), egui::Sense::click());
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
        #[cfg(test)]
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::unique("folder-parent-test-rect"), rect));
        if response.hovered() || response.has_focus() {
            ui.painter()
                .rect_filled(rect, 6.0, ui.visuals().widgets.hovered.bg_fill);
        }
        let c = rect.center();
        let stroke = egui::Stroke::new(1.6, ui.visuals().text_color());
        ui.painter().add(egui::Shape::line(
            vec![
                c + egui::vec2(-10.0, -5.0),
                c + egui::vec2(-5.0, -5.0),
                c + egui::vec2(-3.0, -3.0),
                c + egui::vec2(8.0, -3.0),
                c + egui::vec2(8.0, 7.0),
                c + egui::vec2(-10.0, 7.0),
                c + egui::vec2(-10.0, -5.0),
            ],
            stroke,
        ));
        ui.painter().line_segment(
            [c + egui::vec2(1.0, 4.0), c + egui::vec2(1.0, -7.0)],
            stroke,
        );
        ui.painter().add(egui::Shape::line(
            vec![
                c + egui::vec2(-3.0, -3.0),
                c + egui::vec2(1.0, -7.0),
                c + egui::vec2(5.0, -3.0),
            ],
            stroke,
        ));
        response.on_hover_text(label)
    }

    fn header_icon(ui: &mut egui::Ui, search: bool, label: &str) -> egui::Response {
        let (rect, response) = ui.allocate_exact_size(egui::vec2(28.0, 32.0), egui::Sense::click());
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
        if response.hovered() || response.has_focus() {
            ui.painter()
                .rect_filled(rect, 8.0, ui.visuals().widgets.hovered.bg_fill);
        }
        let c = rect.center();
        let stroke = egui::Stroke::new(1.5, ui.visuals().text_color());
        if search {
            ui.painter()
                .circle_stroke(c + egui::vec2(-2.0, -2.0), 5.0, stroke);
            ui.painter()
                .line_segment([c + egui::vec2(2.0, 2.0), c + egui::vec2(7.0, 7.0)], stroke);
        } else {
            let points = (0..=12)
                .map(|i| {
                    let a = -2.5 + i as f32 * 4.7 / 12.0;
                    c + egui::vec2(a.cos() * 7.0, a.sin() * 7.0)
                })
                .collect();
            ui.painter().add(egui::Shape::line(points, stroke));
            ui.painter().line_segment(
                [c + egui::vec2(-7.0, -8.0), c + egui::vec2(-7.0, -3.0)],
                stroke,
            );
            ui.painter().line_segment(
                [c + egui::vec2(-7.0, -3.0), c + egui::vec2(-2.0, -3.0)],
                stroke,
            );
        }
        response.on_hover_text(label)
    }
    pub(crate) fn close_button(ui: &mut egui::Ui) -> egui::Response {
        let (rect, response) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), tr("close"))
        });
        if response.hovered() || response.has_focus() {
            ui.painter()
                .rect_filled(rect, 8.0, ui.visuals().widgets.hovered.bg_fill);
        }
        let c = rect.center();
        let stroke = egui::Stroke::new(1.6, ui.visuals().text_color());
        ui.painter().line_segment(
            [c + egui::vec2(-5.0, -5.0), c + egui::vec2(5.0, 5.0)],
            stroke,
        );
        ui.painter().line_segment(
            [c + egui::vec2(5.0, -5.0), c + egui::vec2(-5.0, 5.0)],
            stroke,
        );
        response.on_hover_text(tr("close"))
    }
    fn star_button(ui: &mut egui::Ui, active: bool, label: &str) -> egui::Response {
        let (rect, response) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::click());
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
        let visuals = ui.style().interact(&response);
        if response.hovered() || active {
            ui.painter().rect_filled(rect, 4.0, visuals.bg_fill);
        }
        let points: Vec<_> = (0..10)
            .map(|i| {
                let angle = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
                let radius = if i % 2 == 0 { 9.0 } else { 4.0 };
                rect.center() + egui::vec2(angle.cos(), angle.sin()) * radius
            })
            .collect();
        let color = if active {
            egui::Color32::from_rgb(237, 190, 95)
        } else {
            visuals.fg_stroke.color
        };
        if active {
            for i in 0..points.len() {
                ui.painter().add(egui::Shape::convex_polygon(
                    vec![rect.center(), points[i], points[(i + 1) % points.len()]],
                    color,
                    egui::Stroke::NONE,
                ));
            }
        }
        let mut outline = points;
        outline.push(outline[0]);
        ui.painter()
            .add(egui::Shape::line(outline, egui::Stroke::new(1.5, color)));
        response
    }
    pub(crate) fn is_locked_root(&self, path: &Path) -> bool {
        self.identity.as_ref().is_some_and(|(_, unlocked, roots)| {
            !unlocked && roots.iter().any(|root| same_path(root, path))
        })
    }

    fn row_height(ui: &egui::Ui, tree: bool) -> f32 {
        (egui::TextStyle::Body.resolve(ui.style()).size + 6.0).max(if tree { 28.0 } else { 32.0 })
    }

    fn prepare_folder_scroll(&mut self, ui: &egui::Ui, tree: bool) {
        let pitch = Self::row_height(ui, tree) + ui.spacing().item_spacing.y;
        self.page_rows = ((ui.clip_rect().height() / pitch) as usize).max(1);
        let manual_scroll = ui.input(|input| {
            input.pointer.any_down()
                || (input.smooth_scroll_delta.y != 0.0
                    && input
                        .pointer
                        .hover_pos()
                        .is_some_and(|pos| ui.clip_rect().contains(pos)))
        });
        if manual_scroll || !self.has_keyboard_focus(ui.ctx()) {
            self.keyboard_scroll = false;
            self.keyboard_scroll_velocity = 0.0;
        }
    }

    fn reveal_keyboard_row(&mut self, ui: &egui::Ui, rect: egui::Rect, reduce_motion: bool) {
        let clip = ui.clip_rect();
        let error = if rect.top() < clip.top() {
            rect.top() - clip.top()
        } else {
            (rect.bottom() - clip.bottom()).max(0.0)
        };
        let step = if reduce_motion || error.abs() < 0.25 {
            self.keyboard_scroll = false;
            self.keyboard_scroll_velocity = 0.0;
            error
        } else {
            // Preserve velocity across key repeats. Restarting an ease-in/out
            // for each row makes the list alternately speed up and stop.
            let dt = ui.input(|input| input.stable_dt.min(0.05));
            let omega = 16.0;
            let decay = (-omega * dt).exp();
            let combined = self.keyboard_scroll_velocity - omega * error;
            self.keyboard_scroll_velocity =
                (self.keyboard_scroll_velocity - combined * omega * dt) * decay;
            ui.ctx().request_repaint();
            (error + (-error + combined * dt) * decay).clamp(error.min(0.0), error.max(0.0))
        };
        if step != 0.0 {
            ui.scroll_with_delta_animation(
                egui::vec2(0.0, -step),
                egui::style::ScrollAnimation::none(),
            );
        }
    }

    fn folder_row(
        &mut self,
        ui: &mut egui::Ui,
        path: &Path,
        depth: usize,
        tree: bool,
        reduce_motion: bool,
    ) -> Option<egui::Response> {
        let locked = tree && self.is_locked_root(path);
        let expanded = self.expanded.contains(path);
        let row_height = Self::row_height(ui, tree);
        let (id, rect) = ui.allocate_space(egui::vec2(ui.available_width(), row_height));
        let action_rect = egui::Rect::from_center_size(
            egui::pos2(rect.right() - 16.0, rect.center().y),
            egui::Vec2::splat(if tree { 28.0 } else { 32.0 }),
        );
        let mut label_rect = rect;
        if !locked {
            label_rect.max.x = (action_rect.left() - ui.spacing().item_spacing.x).max(rect.left());
        }
        let response = ui.interact(label_rect, id, egui::Sense::CLICK);
        if ui.clip_rect().intersects(rect) {
            self.navigation_rows.push((path.to_path_buf(), rect));
        }
        let selected = self.current.as_deref() == Some(path);
        let keyboard_row = self.keyboard_anchor.as_deref() == Some(path);
        if keyboard_row {
            ui.interact(
                rect,
                Self::keyboard_id(),
                egui::Sense::focusable_noninteractive(),
            );
            if self.has_keyboard_focus(ui.ctx()) {
                ui.memory_mut(|memory| {
                    memory.set_focus_lock_filter(
                        Self::keyboard_id(),
                        egui::EventFilter {
                            tab: true,
                            vertical_arrows: true,
                            horizontal_arrows: true,
                            ..Default::default()
                        },
                    )
                });
                if self.keyboard_scroll && self.keyboard_cursor.as_deref() == Some(path) {
                    self.reveal_keyboard_row(ui, rect, reduce_motion);
                }
            }
        }
        if !ui.clip_rect().intersects(rect)
            && !keyboard_row
            && self.search_scroll.as_deref() != Some(path)
        {
            return None;
        }
        let hovered = ui.rect_contains_pointer(rect);
        let search_hit = self.search_results.iter().any(|result| result == path);
        let active_hit = self
            .search_results
            .get(self.search_index)
            .is_some_and(|p| p == path);
        if selected || active_hit || hovered {
            let fill = if selected {
                crate::theme::accent(ui.ctx())
            } else if active_hit {
                ui.visuals().widgets.hovered.bg_fill
            } else {
                ui.visuals().widgets.hovered.weak_bg_fill
            };
            ui.painter().rect_filled(rect, 5.0, fill);
        }
        if keyboard_row && self.has_keyboard_focus(ui.ctx()) {
            ui.painter().rect_stroke(
                rect.shrink(1.0),
                5.0,
                egui::Stroke::new(2.0, egui::Color32::WHITE),
                egui::StrokeKind::Inside,
            );
        }
        let indent = depth.min(12) as f32 * 14.0;
        let arrow = egui::Rect::from_min_size(
            rect.min + egui::vec2(indent, 0.0),
            egui::vec2(20.0, row_height),
        );
        let mut arrow_clicked = false;
        if tree && !locked && !expanded {
            self.request_child_probe(path);
        }
        if tree && !locked && self.has_visible_children(path) {
            let ar = ui.interact(
                arrow,
                ui.scope_id().with(("tree-arrow", path)),
                egui::Sense::click(),
            );
            let c = arrow.center();
            let points = if expanded {
                vec![
                    c + egui::vec2(-4.0, -2.0),
                    c + egui::vec2(0.0, 2.0),
                    c + egui::vec2(4.0, -2.0),
                ]
            } else {
                vec![
                    c + egui::vec2(-2.0, -4.0),
                    c + egui::vec2(2.0, 0.0),
                    c + egui::vec2(-2.0, 4.0),
                ]
            };
            ui.painter().add(egui::Shape::line(
                points,
                egui::Stroke::new(1.6, ui.visuals().text_color()),
            ));
            arrow_clicked = ar.on_hover_text(tr("expand-or-collapse-folder")).clicked();
            if arrow_clicked {
                if expanded {
                    self.expanded.remove(path);
                } else {
                    self.expanded.insert(path.to_path_buf());
                }
            }
        }
        let c = egui::pos2(arrow.right() + 10.0, rect.center().y);
        let color = egui::Color32::from_rgb(225, 177, 91);
        if locked {
            let stroke = egui::Stroke::new(
                1.5,
                if selected {
                    crate::theme::on_accent(ui.ctx())
                } else {
                    ui.visuals().text_color()
                },
            );
            ui.painter().rect_stroke(
                egui::Rect::from_center_size(c + egui::vec2(0.0, 2.5), egui::vec2(12.0, 9.0)),
                2.0,
                stroke,
                egui::StrokeKind::Inside,
            );
            ui.painter().add(egui::Shape::line(
                vec![
                    c + egui::vec2(-3.0, -2.0),
                    c + egui::vec2(-3.0, -5.0),
                    c + egui::vec2(-1.5, -6.5),
                    c + egui::vec2(1.5, -6.5),
                    c + egui::vec2(3.0, -5.0),
                    c + egui::vec2(3.0, -2.0),
                ],
                stroke,
            ));
        } else {
            ui.painter().rect_filled(
                egui::Rect::from_min_max(c + egui::vec2(-8.0, -4.0), c + egui::vec2(8.0, 6.0)),
                2.0,
                color,
            );
            ui.painter().rect_filled(
                egui::Rect::from_min_max(c + egui::vec2(-8.0, -6.0), c + egui::vec2(-1.0, -2.0)),
                1.0,
                color,
            );
        }
        let name = path.file_name().map_or_else(
            || crate::path_display::display_path(path),
            |name| name.to_string_lossy().into_owned(),
        );
        ui.painter().with_clip_rect(label_rect).text(
            egui::pos2(c.x + 13.0, c.y),
            egui::Align2::LEFT_CENTER,
            name,
            egui::TextStyle::Body.resolve(ui.style()),
            if selected {
                crate::theme::on_accent(ui.ctx())
            } else if search_hit {
                crate::theme::accent_text(ui.ctx())
            } else {
                ui.visuals().text_color()
            },
        );
        if self.search_scroll.as_deref() == Some(path) {
            self.keyboard_scroll = false;
            self.keyboard_scroll_velocity = 0.0;
            response.scroll_to_me(Some(egui::Align::Center));
            self.search_scroll = None;
        }
        if response
            .on_hover_text(crate::path_display::display_path(path))
            .clicked()
            && !arrow_clicked
        {
            self.keyboard_cursor = Some(path.to_path_buf());
            ui.memory_mut(|memory| memory.request_focus(Self::keyboard_id()));
            self.choice = Some(FolderChoice {
                path: path.to_path_buf(),
                keep_tree_focus: false,
            });
        }
        if !ui.clip_rect().intersects(rect) {
            return None;
        }
        if !tree {
            let remove = crate::widgets::remove_button_at(
                ui,
                ui.scope_id().with(("remove-favorite-folder", path)),
                action_rect,
                tr("remove-from-favorite-folders"),
            );
            if remove.clicked() {
                self.remove_favorite(path);
                if remove.has_focus() {
                    self.keyboard_cursor = None;
                    self.focus_control(ui.ctx(), Self::keyboard_id());
                }
            }
            return Some(remove);
        }
        if !locked {
            let favorite = self.favorites.iter().any(|p| p == path);
            let star_id = ui.scope_id().with(("favorite-folder-star", path));
            if favorite || hovered {
                let star = ui.interact(action_rect, star_id, egui::Sense::CLICK);
                let label = if favorite {
                    tr("remove-from-favorite-folders")
                } else {
                    tr("add-to-favorite-folders")
                };
                star.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
                let star = if star.hovered() {
                    let hint = crate::shortcuts::bindings(
                        &crate::shortcuts::current(ui.ctx()),
                        &crate::shortcuts::Action::Favorite,
                    )
                    .iter()
                    .map(crate::shortcuts::Binding::display)
                    .collect::<Vec<_>>()
                    .join(" / ");
                    star.on_hover_text(if hint.is_empty() {
                        label.to_owned()
                    } else {
                        format!("{label} · {hint}")
                    })
                } else {
                    star
                };
                if star.clicked() {
                    if ui.memory(|memory| memory.had_focus_last_frame(Self::keyboard_id())) {
                        self.focus_control(ui.ctx(), Self::keyboard_id());
                    }
                    self.toggle_favorite(path);
                }
            }
            crate::gallery::photo_actions::paint_favorite(
                ui,
                star_id,
                action_rect,
                self.favorites.iter().any(|p| p == path),
                hovered,
                reduce_motion,
            );
        }
        None
    }
    fn node(&mut self, ui: &mut egui::Ui, path: &Path, depth: usize, reduce_motion: bool) {
        self.folder_row(ui, path, depth, true, reduce_motion);
        if !self.is_locked_root(path) && self.expanded.contains(path) {
            self.request(path.to_path_buf());
            if let Some(children) = self.children.get(path).cloned() {
                for child in children.iter() {
                    self.node(ui, child, depth + 1, reduce_motion);
                }
            } else if self.pending.contains(path) {
                ui.spinner();
            }
        }
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    crate::privacy::is_under(a, b) && crate::privacy::is_under(b, a)
}

impl Drop for FolderTree {
    fn drop(&mut self) {
        self.search_generation.fetch_add(1, Ordering::AcqRel);
        for slot in self.search_slots.iter().flatten() {
            if let Ok(mut queue) = slot.0.lock() {
                queue.shutdown = true;
                queue.pending = None;
                slot.1.notify_one();
            }
        }
        self.listing_generation.fetch_add(1, Ordering::AcqRel);
        for slot in self.slots.iter().flatten() {
            if let Ok(mut queue) = slot.0.lock() {
                queue.shutdown = true;
                slot.1.notify_one();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn unlocked_policy() -> Arc<RwLock<PrivacySnapshot>> {
        Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: true,
        }))
    }
    fn receive_listing_final(tree: &mut FolderTree) -> Reply {
        loop {
            let reply = tree
                .rx
                .recv_timeout(Duration::from_secs(30))
                .expect("listing reply");
            if reply.complete {
                return reply;
            }
            tree.apply_reply(reply);
        }
    }
    #[test]
    fn keyboard_cursor_visibility_tracks_partial_final_and_denied_children() {
        let root = PathBuf::from("root");
        let first = root.join("a");
        let target = root.join("b");
        let mut tree = FolderTree::new(egui::Context::default(), unlocked_policy());
        tree.root = Some(root.clone());
        tree.expanded.insert(root.clone());
        tree.keyboard_cursor = Some(target.clone());
        tree.pending.insert(root.clone());
        assert!(!tree.cursor_is_visible(&target));
        tree.apply_reply(Reply {
            generation: tree.generation,
            path: root.clone(),
            kind: JobKind::Listing,
            children: Arc::new(vec![first.clone()]),
            allowed: true,
            complete: false,
            failed: false,
        });
        assert!(!tree.cursor_is_visible(&target));
        assert_eq!(tree.keyboard_cursor.as_ref(), Some(&target));
        tree.apply_reply(Reply {
            generation: tree.generation,
            path: root.clone(),
            kind: JobKind::Listing,
            children: Arc::new(vec![first, target.clone()]),
            allowed: true,
            complete: true,
            failed: false,
        });
        assert!(tree.cursor_is_visible(&target));
        tree.denied.insert(target.clone());
        assert!(!tree.cursor_is_visible(&target));
        assert_eq!(tree.keyboard_cursor.as_ref(), Some(&target));
    }

    #[test]
    #[ignore = "optional read-only aggregate listing probe; requires ATOMIMAGEVIEWER_FOLDER_PROBE_ROOT"]
    fn probe_configured_folder_listing() {
        let Some(root) = std::env::var_os("ATOMIMAGEVIEWER_FOLDER_PROBE_ROOT") else {
            eprintln!("folder probe skipped: environment variable absent");
            return;
        };
        let mut tree = FolderTree::new(egui::Context::default(), unlocked_policy());
        tree.request(PathBuf::from(root));
        let mut partial_count = 0usize;
        loop {
            let reply = tree
                .rx
                .recv_timeout(Duration::from_secs(60))
                .expect("folder probe worker timed out");
            if reply.complete {
                eprintln!(
                    "folder probe: final=true allowed={} error={} directories={} partial_snapshots={}",
                    reply.allowed,
                    reply.failed,
                    reply.children.len(),
                    partial_count
                );
                assert!(
                    reply.allowed && !reply.failed,
                    "folder probe could not list the configured root"
                );
                break;
            }
            partial_count += 1;
        }
    }

    #[test]
    fn listing_scans_past_4096_mixed_entries_and_all_subdirectories() {
        let dir = tempfile::tempdir().unwrap();
        for n in 0..4100 {
            std::fs::write(dir.path().join(format!("file-{n:05}")), b"").unwrap();
        }
        for n in 0..5 {
            std::fs::create_dir(dir.path().join(format!("folder-{n}"))).unwrap();
        }
        let mut tree = FolderTree::new(egui::Context::default(), unlocked_policy());
        tree.request(dir.path().to_path_buf());
        let final_reply = receive_listing_final(&mut tree);
        assert!(final_reply.complete && final_reply.allowed && !final_reply.failed);
        assert_eq!(final_reply.children.len(), 5);
        tree.apply_reply(final_reply);
        assert!(!tree.pending.contains(dir.path()));
    }
    #[test]
    fn listing_includes_more_than_4096_directories_sorted() {
        let dir = tempfile::tempdir().unwrap();
        for n in (0..4100).rev() {
            std::fs::create_dir(dir.path().join(format!("folder-{n:05}"))).unwrap();
        }
        let mut tree = FolderTree::new(egui::Context::default(), unlocked_policy());
        tree.request(dir.path().to_path_buf());
        let reply = receive_listing_final(&mut tree);
        assert_eq!(reply.children.len(), 4100);
        assert!(
            reply
                .children
                .windows(2)
                .all(|pair| pair[0].file_name() <= pair[1].file_name())
        );
    }
    #[test]
    fn partial_snapshot_keeps_pending_until_final_and_reset_discards_stale() {
        let dir = tempfile::tempdir().unwrap();
        for n in 0..3 {
            std::fs::create_dir(dir.path().join(format!("sub-{n}"))).unwrap();
        }
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let worker_gate = gate.clone();
        let (ready, wait) = mpsc::channel();
        let mut tree = FolderTree::new(egui::Context::default(), unlocked_policy());
        tree.progress_hook = Some(Arc::new(move || {
            ready.send(()).ok();
            let mut released = worker_gate.0.lock().unwrap();
            while !*released {
                released = worker_gate.1.wait(released).unwrap();
            }
        }));
        let path = dir.path().to_path_buf();
        tree.request(path.clone());
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        let partial = tree.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(!partial.complete && !partial.children.is_empty());
        tree.apply_reply(partial);
        assert!(tree.pending.contains(&path));
        assert!(!tree.children[&path].is_empty());
        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
        let final_reply = receive_listing_final(&mut tree);
        assert_eq!(final_reply.children.len(), 3);
        tree.apply_reply(final_reply);
        assert!(!tree.pending.contains(&path));
        let stale = Reply {
            generation: tree.generation,
            path: path.clone(),
            kind: JobKind::Listing,
            children: Arc::new(vec![path.clone()]),
            allowed: true,
            complete: false,
            failed: false,
        };
        tree.reset();
        tree.apply_reply(stale);
        assert!(tree.children.is_empty());
    }
    #[test]
    fn failed_listing_completes_and_clears_pending() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing");
        let mut tree = FolderTree::new(egui::Context::default(), unlocked_policy());
        tree.request(missing.clone());
        let reply = receive_listing_final(&mut tree);
        assert!(reply.complete && reply.failed);
        tree.apply_reply(reply);
        assert!(!tree.pending.contains(&missing));
        assert!(tree.failed.contains(&missing));
    }

    #[test]
    fn privacy_reset_rejects_partial_reply_from_previous_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let secret = dir.path().join("secret");
        std::fs::create_dir(&secret).unwrap();
        let policy = unlocked_policy();
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let worker_gate = gate.clone();
        let (ready, wait) = mpsc::channel();
        let mut tree = FolderTree::new(egui::Context::default(), policy.clone());
        tree.progress_hook = Some(Arc::new(move || {
            ready.send(()).ok();
            let mut released = worker_gate.0.lock().unwrap();
            while !*released {
                released = worker_gate.1.wait(released).unwrap();
            }
        }));
        tree.request(dir.path().to_path_buf());
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        let stale = tree.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let stale_generation = stale.generation;
        assert!(stale.children.contains(&secret));
        *policy.write().unwrap() = PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 1,
            folders: vec![secret.clone()],
            unlocked: false,
        };
        tree.reset();
        tree.apply_reply(stale);
        assert!(tree.children.is_empty());
        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
        tree.request(dir.path().to_path_buf());
        let final_reply = receive_listing_final(&mut tree);
        assert!(
            final_reply.children.contains(&secret),
            "the protected root remains visible"
        );
        assert_ne!(
            final_reply.generation, stale_generation,
            "only the new policy generation may publish"
        );
    }

    #[test]
    fn full_reply_channel_does_not_block_cancellation_or_next_job() {
        let dir = tempfile::tempdir().unwrap();
        let mut tree = FolderTree::new(egui::Context::default(), unlocked_policy());
        for _ in 0..8 {
            assert!(
                tree.tx
                    .try_send(Reply {
                        generation: tree.generation,
                        path: dir.path().to_path_buf(),
                        kind: JobKind::Listing,
                        children: Arc::new(vec![]),
                        allowed: true,
                        complete: false,
                        failed: false
                    })
                    .is_ok()
            );
        }
        let (ready, wait) = mpsc::channel();
        tree.full_hook = Some(Arc::new(move || {
            ready.send(()).ok();
        }));
        tree.request(dir.path().to_path_buf());
        wait.recv_timeout(Duration::from_secs(5))
            .expect("worker hit full channel");
        tree.reset();
        while tree.rx.try_recv().is_ok() {}
        tree.validate_choice(dir.path().to_path_buf());
        let result = tree
            .rx
            .recv_timeout(Duration::from_secs(5))
            .expect("new job completed after cancellation");
        tree.apply_reply(result);
        let choice = tree.take_choice().unwrap();
        assert_eq!(choice.path, dir.path());
        assert!(!choice.keep_tree_focus);
    }

    #[test]
    fn keyboard_scroll_reveals_the_edge_smoothly_without_centering_each_row() {
        let ctx = egui::Context::default();
        let policy = unlocked_policy();
        let root = PathBuf::from("demo");
        let folders: Vec<_> = std::iter::once(root.clone())
            .chain((1..=40).map(|i| root.join(format!("folder-{i:02}"))))
            .collect();
        let photos: Vec<_> = folders
            .iter()
            .map(|folder| folder.join("photo.jpg"))
            .collect();
        let mut tree = FolderTree::new(ctx.clone(), policy.clone());
        tree.set_product_paths(root.clone(), &photos);
        tree.open = true;
        let mut time = 0.0;
        let mut frame = |tree: &mut FolderTree, event: Option<egui::Key>| {
            time += 1.0 / 60.0;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 390.0),
                    )),
                    time: Some(time),
                    events: event
                        .into_iter()
                        .map(|key| egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed: true,
                            repeat: true,
                            modifiers: egui::Modifiers::NONE,
                        })
                        .collect(),
                    ..Default::default()
                },
                |ui| {
                    tree.handle_tree_keys(ui.ctx());
                    tree.show(
                        ui.ctx(),
                        &policy,
                        Some(&root),
                        ui.ctx().content_rect(),
                        false,
                    );
                },
            );
            output.textures_delta.clear();
        };
        for _ in 0..20 {
            frame(&mut tree, None);
        }
        tree.request_tree_focus(&ctx, Some(&folders[1]));
        frame(&mut tree, None);
        let first_y = tree.navigation_rows[0].1.top();
        let row_pitch = tree.navigation_rows[1].1.top() - first_y;
        let offset = |tree: &FolderTree| {
            let (path, rect) = &tree.navigation_rows[0];
            let index = folders.iter().position(|folder| folder == path).unwrap();
            first_y + row_pitch * index as f32 - rect.top()
        };
        for _ in 0..4 {
            frame(&mut tree, Some(egui::Key::ArrowDown));
            for _ in 0..10 {
                frame(&mut tree, None);
            }
        }
        assert_eq!(tree.keyboard_cursor.as_ref(), Some(&folders[5]));
        assert!(
            offset(&tree).abs() < 0.5,
            "a visible row moved the viewport"
        );

        let mut offsets = vec![offset(&tree)];
        for i in 0..72 {
            frame(&mut tree, (i % 6 == 0).then_some(egui::Key::ArrowDown));
            offsets.push(offset(&tree));
        }
        assert_eq!(tree.keyboard_cursor.as_ref(), Some(&folders[17]));
        assert!(offsets.windows(2).all(|pair| pair[1] >= pair[0] - 0.5));
        assert!(
            offsets[36..]
                .windows(2)
                .all(|pair| pair[1] - pair[0] > 0.25),
            "the viewport should keep moving between key repeats"
        );
        assert!(
            offsets.windows(2).any(|pair| {
                let delta = pair[1] - pair[0];
                delta > 1.0 && delta < row_pitch - 1.0
            }),
            "scrolling should have intermediate frames"
        );
        for _ in 0..36 {
            frame(&mut tree, None);
        }
        let focused = tree
            .navigation_rows
            .iter()
            .find(|(path, _)| path == &folders[17])
            .unwrap()
            .1;
        assert!(focused.bottom() <= 390.0 && focused.bottom() > 390.0 - row_pitch * 2.0);
        let scrolled = offset(&tree);
        for i in 0..48 {
            frame(&mut tree, (i % 3 == 0).then_some(egui::Key::ArrowUp));
        }
        for _ in 0..10 {
            frame(&mut tree, None);
        }
        assert_eq!(tree.keyboard_cursor.as_ref(), Some(&folders[1]));
        assert!(offset(&tree) < scrolled - row_pitch);
        assert!(
            tree.navigation_rows
                .iter()
                .any(|(path, _)| path == &folders[1])
        );
        let page_rows = tree.page_rows;
        assert!(page_rows > 1);
        frame(&mut tree, Some(egui::Key::PageDown));
        assert_eq!(tree.keyboard_cursor.as_ref(), Some(&folders[1 + page_rows]));
        frame(&mut tree, Some(egui::Key::PageUp));
        assert_eq!(tree.keyboard_cursor.as_ref(), Some(&folders[1]));
        frame(&mut tree, Some(egui::Key::PageUp));
        assert_eq!(tree.keyboard_cursor.as_ref(), Some(&folders[0]));
        assert!(tree.has_keyboard_focus(&ctx));
        for _ in 0..folders.len().div_ceil(page_rows) {
            frame(&mut tree, Some(egui::Key::PageDown));
        }
        for _ in 0..55 {
            frame(&mut tree, None);
        }
        assert_eq!(tree.keyboard_cursor.as_ref(), folders.last());
        assert!(!tree.keyboard_scroll, "scroll should settle at the end");
    }

    #[test]
    fn tree_arrows_reach_toolbar_and_parent_shortcut_is_rebindable_without_breaking_text() {
        fn frame(
            tree: &mut FolderTree,
            ctx: &egui::Context,
            policy: &Arc<RwLock<PrivacySnapshot>>,
            root: &Path,
            key: Option<egui::Key>,
        ) {
            let events = key
                .into_iter()
                .flat_map(|key| {
                    [true, false].map(|pressed| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    })
                })
                .collect();
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 700.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    tree.handle_tree_keys(ui.ctx());
                    tree.show(ui.ctx(), policy, Some(root), ui.ctx().content_rect(), true);
                },
            );
            out.textures_delta.clear();
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("child");
        std::fs::create_dir(&root).unwrap();
        let ctx = egui::Context::default();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            unlocked: true,
            folders: vec![],
        }));
        let mut tree = FolderTree::new(ctx.clone(), policy.clone());
        tree.set_product_paths(root.clone(), &[root.join("photo.jpg")]);
        tree.open = true;
        for _ in 0..3 {
            frame(&mut tree, &ctx, &policy, &root, None);
        }
        tree.request_tree_focus(&ctx, Some(&root));
        frame(&mut tree, &ctx, &policy, &root, None);
        let parent_rect = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("folder-parent-test-rect")))
            .unwrap();
        let parent_id = tree
            .navigation_controls
            .iter()
            .find(|c| c.response.rect == parent_rect)
            .unwrap()
            .response
            .id;
        frame(&mut tree, &ctx, &policy, &root, Some(egui::Key::ArrowUp));
        assert_eq!(ctx.memory(|m| m.focused()), Some(parent_id));
        assert!(tree.has_navigation_focus(&ctx));
        frame(&mut tree, &ctx, &policy, &root, Some(egui::Key::ArrowUp));
        assert_eq!(
            ctx.memory(|m| m.focused()),
            Some(egui::Id::unique("folder-path-input"))
        );
        let text = tree.path_input.clone();
        frame(&mut tree, &ctx, &policy, &root, Some(egui::Key::Backspace));
        assert_ne!(
            tree.path_input, text,
            "Backspace must still edit the address"
        );
        assert_eq!(tree.root.as_ref(), Some(&root));
        assert!(tree.pending_parent.is_none());
        frame(&mut tree, &ctx, &policy, &root, Some(egui::Key::ArrowUp));
        assert_ne!(
            ctx.memory(|m| m.focused()),
            Some(egui::Id::unique("folder-path-input"))
        );
        assert!(tree.has_navigation_focus(&ctx));
        frame(&mut tree, &ctx, &policy, &root, Some(egui::Key::ArrowRight));
        assert!(
            !tree.show_favorites,
            "arrows focus tabs without activating them"
        );
        for _ in 0..5 {
            if tree.has_keyboard_focus(&ctx) {
                break;
            }
            frame(&mut tree, &ctx, &policy, &root, Some(egui::Key::ArrowDown));
        }
        assert!(tree.has_keyboard_focus(&ctx));
        for key in [egui::Key::Backspace, egui::Key::F8] {
            tree.root = Some(root.clone());
            tree.request_tree_focus(&ctx, Some(&root));
            frame(&mut tree, &ctx, &policy, &root, None);
            if key == egui::Key::F8 {
                let mut overrides = crate::shortcuts::Overrides::new();
                overrides.insert(
                    crate::shortcuts::Action::ParentFolder,
                    vec![crate::shortcuts::Binding {
                        key: "F8".into(),
                        ..Default::default()
                    }],
                );
                crate::shortcuts::publish(&ctx, &overrides);
                frame(&mut tree, &ctx, &policy, &root, Some(egui::Key::Backspace));
                assert_eq!(
                    tree.root.as_ref(),
                    Some(&root),
                    "old binding must stop navigating"
                );
            }
            frame(&mut tree, &ctx, &policy, &root, Some(key));
            let deadline = Instant::now() + Duration::from_secs(3);
            while tree.root.as_deref() != Some(dir.path()) && Instant::now() < deadline {
                frame(&mut tree, &ctx, &policy, &root, None);
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(tree.root.as_deref(), Some(dir.path()));
            assert!(
                tree.take_choice().is_none(),
                "parent icon changes tree root, not the active photo folder"
            );
        }
    }

    #[test]
    fn keyboard_navigates_visible_folders_and_enter_chooses_without_arrow_selection() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let first = root.join("first");
        let child = first.join("child");
        let second = root.join("second");
        let private = root.join("private");
        std::fs::create_dir(&private).unwrap();
        let ctx = egui::Context::default();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            unlocked: true,
            folders: vec![],
        }));
        let mut tree = FolderTree::new(ctx.clone(), policy.clone());
        tree.set_product_paths(root.clone(), &[child.join("a.jpg"), second.join("b.jpg")]);
        tree.open = true;
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(760.0, 700.0));
        let frame = |tree: &mut FolderTree, key: Option<egui::Key>| {
            let events = key
                .into_iter()
                .map(|key| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .collect();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events,
                    ..Default::default()
                },
                |ui| {
                    tree.handle_tree_keys(ui.ctx());
                    tree.show(ui.ctx(), &policy, Some(&root), bounds, true);
                },
            );
            output.textures_delta.clear();
        };
        frame(&mut tree, None);
        tree.request_tree_focus(&ctx, Some(&root));
        frame(&mut tree, None);
        assert!(tree.has_keyboard_focus(&ctx));
        frame(&mut tree, Some(egui::Key::ArrowDown));
        assert_eq!(tree.keyboard_cursor.as_ref(), Some(&first));
        assert!(
            tree.has_keyboard_focus(&ctx),
            "tree focus lost after moving cursor"
        );
        assert_eq!(tree.current.as_ref(), Some(&root));
        assert!(tree.take_choice().is_none());
        frame(&mut tree, Some(egui::Key::Plus));
        assert!(tree.expanded.contains(&first));
        frame(&mut tree, Some(egui::Key::ArrowDown));
        assert_eq!(tree.keyboard_cursor.as_ref(), Some(&child));
        frame(&mut tree, Some(egui::Key::ArrowLeft));
        assert_eq!(tree.keyboard_cursor.as_ref(), Some(&first));
        frame(&mut tree, Some(egui::Key::Minus));
        assert!(!tree.expanded.contains(&first));
        frame(&mut tree, Some(egui::Key::ArrowDown));
        assert_eq!(tree.keyboard_cursor.as_ref(), Some(&second));
        assert!(!tree.visible_folders().contains(&private));
        tree.request(second.clone());
        assert!(tree.confirmed_leaves.contains(&second));
        frame(&mut tree, Some(egui::Key::Plus));
        frame(&mut tree, Some(egui::Key::ArrowRight));
        assert!(!tree.expanded.contains(&second));
        assert!(matches!(
            tree.take_spatial_exit(),
            Some((egui::Key::ArrowRight, _))
        ));
        frame(&mut tree, Some(egui::Key::Enter));
        let choice = tree.take_choice().unwrap();
        assert_eq!(choice.path, second);
        assert!(choice.keep_tree_focus);

        ctx.memory_mut(|memory| memory.request_focus(egui::Id::unique("folder-path-input")));
        frame(&mut tree, None);
        let previous_cursor = tree.keyboard_cursor.clone();
        let mut retained = false;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(bounds),
                events: vec![egui::Event::Key {
                    key: egui::Key::Minus,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| {
                tree.handle_tree_keys(ui.ctx());
                retained = ui.input(|input| input.key_pressed(egui::Key::Minus));
                tree.show(ui.ctx(), &policy, Some(&root), bounds, true);
            },
        );
        output.textures_delta.clear();
        assert!(retained, "the path input must retain its keys");
        assert_eq!(tree.keyboard_cursor, previous_cursor);
    }

    #[test]
    fn product_tree_uses_only_supplied_paths_without_directory_listing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::create_dir(root.join("private-folder")).unwrap();
        let allowed = root.join("licensed");
        std::fs::create_dir(&allowed).unwrap();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            unlocked: true,
            folders: vec![],
        }));
        let mut tree = FolderTree::new(egui::Context::default(), policy);
        tree.set_product_paths(root.clone(), &[allowed.join("photo.jpg")]);
        tree.request(root.clone());
        assert_eq!(tree.children.get(&root).unwrap().as_ref(), &vec![allowed]);
        assert!(tree.slots.iter().all(Option::is_none));
    }

    #[test]
    fn search_is_bounded_filters_privacy_and_cancels() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..1002 {
            std::fs::create_dir(dir.path().join(format!("match-{i:04}"))).unwrap();
        }
        let hidden = dir.path().join("match-hidden");
        std::fs::create_dir(&hidden).unwrap();
        let policy = PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            unlocked: false,
            folders: vec![hidden.clone()],
        };
        let generation = AtomicU64::new(4);
        let (paths, truncated) = search_folders(dir.path(), "match", &policy, &generation, 4);
        assert!(truncated);
        assert_eq!(paths.len(), 1000);
        assert!(!paths.contains(&hidden));
        generation.store(5, Ordering::Release);
        assert!(
            search_folders(dir.path(), "match", &policy, &generation, 4)
                .0
                .is_empty()
        );
    }
    #[test]
    fn stale_search_reply_is_ignored() {
        let ctx = egui::Context::default();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            unlocked: true,
            folders: vec![],
        }));
        let mut tree = FolderTree::new(ctx.clone(), policy);
        tree.search_open = true;
        tree.search_query = "one".into();
        let id = tree.search_generation.load(Ordering::Acquire);
        tree.schedule_search();
        tree.search_tx
            .send(SearchReply {
                generation: id,
                paths: vec![PathBuf::from("stale")],
                truncated: false,
            })
            .unwrap();
        tree.update_search(&ctx);
        assert!(tree.search_results.is_empty());
        assert!(tree.close_search());
        assert!(!tree.close_search());
    }
    #[test]
    fn slash_text_opens_search_without_intercepting_focused_input() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            unlocked: true,
            folders: vec![],
        }));
        let mut tree = FolderTree::new(ctx.clone(), policy.clone());
        tree.open = true;
        let bounds = egui::Rect::from_min_max(egui::pos2(0.0, 48.0), egui::pos2(760.0, 700.0));
        let raw = |events| egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(760.0, 700.0),
            )),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw(vec![]), |ui| {
            tree.show(ui.ctx(), &policy, Some(dir.path()), bounds, true)
        });
        output.textures_delta.clear();
        let mut output = ctx.run_ui(raw(vec![egui::Event::Text("/".into())]), |ui| {
            tree.show(ui.ctx(), &policy, Some(dir.path()), bounds, true)
        });
        output.textures_delta.clear();
        assert!(tree.search_open);
        assert!(tree.search_query.is_empty());
        let mut output = ctx.run_ui(raw(vec![egui::Event::Text("/".into())]), |ui| {
            tree.show(ui.ctx(), &policy, Some(dir.path()), bounds, true)
        });
        output.textures_delta.clear();
        assert_eq!(tree.search_query, "/");
    }
    #[test]
    fn close_button_stays_at_drawer_right_edge_for_large_fonts() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            unlocked: true,
            folders: vec![],
        }));
        let mut tree = FolderTree::new(ctx.clone(), policy.clone());
        tree.open = true;
        let bounds = egui::Rect::from_min_max(egui::pos2(0.0, 48.0), egui::pos2(760.0, 700.0));
        for size in [14.0, 18.0, 24.0] {
            ctx.all_styles_mut(|style| {
                style.spacing.button_padding = egui::vec2(12.0, 8.0);
                style.spacing.icon_width = 20.0;
                style.spacing.icon_width_inner = 14.0;
                for font in style.text_styles.values_mut() {
                    font.size = size;
                }
            });
            for _ in 0..2 {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(760.0, 700.0),
                        )),
                        ..Default::default()
                    },
                    |ui| tree.show(ui.ctx(), &policy, Some(dir.path()), bounds, true),
                );
                output.textures_delta.clear();
            }
            let close = ctx
                .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("folder-close-test-rect")))
                .unwrap();
            assert!(
                (close.right() - 290.0).abs() < 0.1,
                "font {size}: {close:?}"
            );
            assert!(
                (close.center().x - 274.0).abs() < 0.1,
                "font {size}: {close:?}"
            );
            let (folder, favorite, search, refresh) = ctx
                .data(|d| {
                    d.get_temp::<(egui::Rect, egui::Rect, egui::Rect, egui::Rect)>(
                        egui::Id::unique("folder-header-test-rects"),
                    )
                })
                .unwrap();
            for rect in [folder, favorite, search, refresh] {
                assert!(
                    (rect.center().y - close.center().y).abs() <= 1.0,
                    "font {size}: close {close:?} other {rect:?}"
                );
                assert!(
                    rect.right() <= close.left(),
                    "font {size}: clipped control {rect:?}"
                );
            }
            let parent = ctx
                .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("folder-parent-test-rect")))
                .unwrap();
            assert!(parent.right() <= 290.0, "font {size}: parent {parent:?}");
        }
    }

    #[test]
    fn tabs_and_search_controls_remain_inside_header() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            unlocked: true,
            folders: vec![],
        }));
        let mut tree = FolderTree::new(ctx.clone(), policy.clone());
        tree.open = true;
        tree.search_open = true;
        let bounds = egui::Rect::from_min_max(egui::pos2(0.0, 48.0), egui::pos2(760.0, 700.0));
        for favorites in [false, true] {
            tree.show_favorites = favorites;
            for _ in 0..2 {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(760.0, 700.0),
                        )),
                        ..Default::default()
                    },
                    |ui| tree.show(ui.ctx(), &policy, Some(dir.path()), bounds, true),
                );
                output.textures_delta.clear();
            }
            let search = ctx
                .read_response(egui::Id::unique("folder-search-input"))
                .unwrap()
                .rect;
            assert!(
                search.top() >= bounds.top()
                    && search.bottom() < bounds.top() + 85.0
                    && search.right() <= 300.0,
                "{search:?}"
            );
            if !favorites {
                let path = ctx
                    .read_response(egui::Id::unique("folder-path-input"))
                    .unwrap()
                    .rect;
                assert!(
                    path.top() >= search.bottom()
                        && path.bottom() < bounds.top() + 125.0
                        && path.right() <= 300.0,
                    "{path:?}"
                );
            }
        }
    }
    #[test]
    fn address_row_stays_at_top_of_drawer_and_inside_bounds() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        let ctx = egui::Context::default();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            unlocked: true,
            folders: vec![],
        }));
        let mut tree = FolderTree::new(ctx.clone(), policy.clone());
        tree.open = true;
        let bounds = egui::Rect::from_min_max(egui::pos2(0.0, 48.0), egui::pos2(1280.0, 820.0));
        for frame in 0..3 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 820.0),
                    )),
                    ..Default::default()
                },
                |ui| tree.show(ui.ctx(), &policy, Some(&path), bounds, true),
            );
            output.textures_delta.clear();
            if frame > 0 {
                let input = ctx
                    .read_response(egui::Id::unique("folder-path-input"))
                    .unwrap()
                    .rect;
                assert!(
                    input.top() >= bounds.top() && input.bottom() < bounds.top() + 100.0,
                    "address field pushed below header: {input:?}"
                );
                assert!(
                    input.right() <= 300.0 && input.left() >= 0.0,
                    "input outside drawer: {input:?}"
                );
            }
        }
    }

    #[test]
    fn worker_lists_protected_roots_without_enumerating_their_children() {
        let dir = tempfile::tempdir().unwrap();
        let public = dir.path().join("public");
        let secret = dir.path().join("secret");
        std::fs::create_dir(&public).unwrap();
        std::fs::create_dir(&secret).unwrap();
        let nested = secret.join("nested");
        std::fs::create_dir(&nested).unwrap();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            unlocked: false,
            folders: vec![secret.clone()],
        }));
        let mut tree = FolderTree::new(egui::Context::default(), policy);
        tree.request(dir.path().to_path_buf());
        let result = tree.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(result.allowed);
        assert!(result.children.contains(&public));
        assert!(result.children.contains(&secret));
        assert!(!result.children.contains(&nested));
        tree.request(secret);
        let result = tree.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(!result.allowed);
        assert!(result.children.is_empty());
    }
    #[cfg(windows)]
    fn blocking_hook(
        blocked: PathBuf,
        search: bool,
    ) -> (WorkerHook, TestGate, mpsc::Receiver<PathBuf>) {
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let worker_gate = gate.clone();
        let (tx, rx) = mpsc::channel();
        let hook = Arc::new(move |path: &Path, is_search: bool| {
            if is_search != search {
                return;
            }
            tx.send(path.to_path_buf()).unwrap();
            if path == blocked {
                let mut released = worker_gate.0.lock().unwrap();
                while !*released {
                    released = worker_gate.1.wait(released).unwrap();
                }
            }
        });
        (hook, gate, rx)
    }

    #[test]
    fn lanes_are_selected_without_filesystem_resolution() {
        assert_eq!(search_lane(Path::new(r"C:\images")), 2);
        assert_eq!(search_lane(Path::new(r"\\?\c:\images")), 2);
        assert_eq!(search_lane(Path::new(r"\\server\share")), 26);
        assert_eq!(search_lane(Path::new(r"\\?\UNC\server\share")), 26);
    }

    #[cfg(windows)]
    #[test]
    fn blocked_unc_listing_is_bounded_and_local_lane_progresses() {
        let dir = tempfile::tempdir().unwrap();
        let blocked = PathBuf::from(r"\\server\share\blocked");
        let (hook, gate, events) = blocking_hook(blocked.clone(), false);
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            unlocked: true,
            folders: vec![],
        }));
        let mut tree = FolderTree::new(egui::Context::default(), policy);
        tree.worker_hook = Some(hook);
        tree.request(blocked.clone());
        assert_eq!(
            events.recv_timeout(Duration::from_secs(5)).unwrap(),
            blocked
        );
        let mut last = PathBuf::new();
        for n in 0..100 {
            last = PathBuf::from(format!(r"\\server\share\item{n}"));
            tree.request(last.clone());
        }
        let slot = tree.slots[26].as_ref().unwrap();
        assert_eq!(slot.0.lock().unwrap().jobs.len(), 1);
        assert_eq!(tree.pending.len(), 2);
        tree.request(dir.path().to_path_buf());
        assert_eq!(
            events.recv_timeout(Duration::from_secs(5)).unwrap(),
            dir.path()
        );
        let local = tree.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(local.path, dir.path());
        *gate.0.lock().unwrap() = true;
        gate.1.notify_one();
        assert_eq!(events.recv_timeout(Duration::from_secs(5)).unwrap(), last);
        assert!(events.try_recv().is_err());
        assert_eq!(tree.slots.iter().flatten().count(), 2);
    }

    #[cfg(windows)]
    #[test]
    fn blocked_unc_search_keeps_only_latest_and_local_lane_progresses() {
        let dir = tempfile::tempdir().unwrap();
        let blocked = PathBuf::from(r"\\server\share\blocked");
        let (hook, gate, events) = blocking_hook(blocked.clone(), true);
        let ctx = egui::Context::default();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            unlocked: true,
            folders: vec![],
        }));
        let mut tree = FolderTree::new(ctx.clone(), policy);
        tree.worker_hook = Some(hook);
        tree.search_open = true;
        tree.search_query = "item".into();
        let submit = |tree: &mut FolderTree, path: PathBuf| {
            tree.root = Some(path);
            tree.invalidate_search();
            tree.search_deadline = Some(Instant::now());
            tree.update_search(&ctx);
        };
        submit(&mut tree, blocked.clone());
        assert_eq!(
            events.recv_timeout(Duration::from_secs(5)).unwrap(),
            blocked
        );
        for n in 0..100 {
            submit(&mut tree, PathBuf::from(format!(r"\\server\share\item{n}")));
        }
        assert!(
            tree.search_slots[26]
                .as_ref()
                .unwrap()
                .0
                .lock()
                .unwrap()
                .pending
                .is_some()
        );
        submit(&mut tree, dir.path().to_path_buf());
        assert_eq!(
            events.recv_timeout(Duration::from_secs(5)).unwrap(),
            dir.path()
        );
        let last = PathBuf::from(r"\\server\share\last");
        submit(&mut tree, last.clone());
        *gate.0.lock().unwrap() = true;
        gate.1.notify_one();
        assert_eq!(events.recv_timeout(Duration::from_secs(5)).unwrap(), last);
        assert!(events.try_recv().is_err());
        assert_eq!(tree.search_slots.iter().flatten().count(), 2);
    }

    #[test]
    fn replaced_listing_can_be_requested_again() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("one");
        let second = dir.path().join("two");
        std::fs::create_dir(&first).unwrap();
        std::fs::create_dir(&second).unwrap();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            unlocked: true,
            folders: vec![],
        }));
        let mut tree = FolderTree::new(egui::Context::default(), policy);
        tree.request(first.clone());
        tree.request(second.clone());
        let a = tree.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let missing = if a.path == first {
            second.clone()
        } else {
            first.clone()
        };
        tree.apply_reply(a);
        tree.request(missing.clone());
        let b = tree.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(b.path, missing);
    }
    #[test]
    fn rejected_and_stale_validation_never_selects_or_exposes_paths() {
        let dir = tempfile::tempdir().unwrap();
        let secret = dir.path().join("secret");
        std::fs::create_dir(&secret).unwrap();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            unlocked: false,
            folders: vec![secret.clone()],
        }));
        let mut tree = FolderTree::new(egui::Context::default(), policy);
        tree.favorites.push(secret.clone());
        tree.validate_choice(secret.clone());
        tree.enqueue(secret.clone(), JobKind::Favorite);
        for _ in 0..2 {
            let reply = tree.rx.recv_timeout(Duration::from_secs(5)).unwrap();
            tree.apply_reply(reply);
        }
        assert!(tree.take_choice().is_none());
        assert!(!tree.valid_favorites.contains(&secret));
        assert!(tree.rejected_favorites.contains(&secret));

        tree.pending_choice = Some(secret.clone());
        let stale = Reply {
            generation: tree.generation,
            path: secret.clone(),
            kind: JobKind::Choice,
            children: Arc::new(vec![]),
            allowed: true,
            complete: true,
            failed: false,
        };
        tree.reset();
        tree.apply_reply(stale);
        assert!(tree.take_choice().is_none());
        assert!(tree.valid_favorites.is_empty());
    }
    #[test]
    fn favorite_folder_star_preserves_focus_and_trash_supports_keyboard() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().to_path_buf();
        let ctx = egui::Context::default();
        let policy = unlocked_policy();
        let mut tree = FolderTree::new(ctx.clone(), policy.clone());
        tree.open = true;
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(760.0, 700.0));
        let frame = |tree: &mut FolderTree, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events,
                    ..Default::default()
                },
                |ui| {
                    tree.handle_tree_keys(ui.ctx());
                    tree.show(ui.ctx(), &policy, Some(&root), bounds, true);
                },
            );
            output.textures_delta.clear();
        };
        let key = |key| {
            [true, false]
                .into_iter()
                .map(|pressed| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .collect::<Vec<_>>()
        };
        let wait_for_favorite = |tree: &mut FolderTree| {
            let deadline = Instant::now() + Duration::from_secs(3);
            while !tree.favorites.contains(&root) {
                assert!(Instant::now() < deadline, "favorite verification timed out");
                frame(tree, vec![]);
                std::thread::yield_now();
            }
        };
        frame(&mut tree, vec![]);
        tree.request_tree_focus(&ctx, Some(&root));
        frame(&mut tree, vec![]);
        assert!(tree.has_keyboard_focus(&ctx));
        let (_, rect) = tree
            .navigation_rows
            .iter()
            .find(|(path, _)| path == &root)
            .unwrap();
        let pos = egui::pos2(rect.right() - 16.0, rect.center().y);
        frame(&mut tree, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(
                &mut tree,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        wait_for_favorite(&mut tree);
        assert!(tree.has_keyboard_focus(&ctx));
        assert!(
            tree.take_choice().is_none(),
            "star must not open the folder"
        );
        frame(&mut tree, key(egui::Key::F));
        assert!(tree.favorites.is_empty());
        frame(&mut tree, key(egui::Key::F));
        wait_for_favorite(&mut tree);

        tree.show_favorites = true;
        frame(&mut tree, vec![egui::Event::PointerGone]);
        let remove = *tree.favorite_remove_ids.keys().next().unwrap();
        assert!(tree.tab_ids(&ctx).contains(&remove));
        let row = tree.navigation_rows[0].1;
        let button = ctx.read_response(remove).unwrap().rect;
        assert_eq!(button.center().y, row.center().y);
        assert!(row.contains_rect(button));
        tree.focus_control(&ctx, remove);
        frame(&mut tree, key(egui::Key::Enter));
        assert!(tree.favorites.is_empty());
        assert!(root.is_dir(), "the trash icon only removes the bookmark");
        assert!(tree.take_choice().is_none());
    }

    #[test]
    fn visible_folder_rows_discover_branches_before_expansion() {
        let temp = tempfile::tempdir().unwrap();
        let leaf = temp.path().join("photos");
        let branch = temp.path().join("albums");
        std::fs::create_dir(&leaf).unwrap();
        std::fs::write(leaf.join("one.jpg"), []).unwrap();
        std::fs::create_dir_all(branch.join("trip")).unwrap();
        std::fs::create_dir_all(branch.join("family")).unwrap();

        let ctx = egui::Context::default();
        let mut tree = FolderTree::new(ctx.clone(), unlocked_policy());
        let frame = |tree: &mut FolderTree| {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                tree.folder_row(ui, &leaf, 0, true, true);
                tree.folder_row(ui, &branch, 0, true, true);
            });
            output.textures_delta.clear();
        };
        frame(&mut tree);
        assert!(!tree.has_visible_children(&leaf));
        assert!(!tree.has_visible_children(&branch));
        for _ in 0..2 {
            let reply = tree.rx.recv_timeout(Duration::from_secs(3)).unwrap();
            assert_eq!(reply.kind, JobKind::ProbeChildren);
            assert_eq!(reply.children.len(), usize::from(reply.path == branch));
            tree.apply_reply(reply);
        }
        frame(&mut tree);
        assert!(tree.confirmed_leaves.contains(&leaf));
        assert!(!tree.has_visible_children(&leaf));
        assert!(tree.has_visible_children(&branch));
        assert!(tree.children.is_empty());
        assert!(tree.expanded.is_empty());
    }

    #[test]
    fn only_successful_complete_empty_listings_confirm_leaves() {
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            unlocked: true,
            folders: vec![],
        }));
        let mut tree = FolderTree::new(egui::Context::default(), policy);
        let path = PathBuf::from("folder");
        tree.expanded.insert(path.clone());
        tree.pending.insert(path.clone());
        let reply = |complete, failed, allowed| Reply {
            generation: 0,
            path: path.clone(),
            kind: JobKind::Listing,
            children: Arc::new(vec![]),
            allowed,
            complete,
            failed,
        };
        tree.apply_reply(reply(false, false, true));
        assert!(!tree.confirmed_leaves.contains(&path));
        assert!(tree.expanded.contains(&path));
        tree.apply_reply(reply(true, true, true));
        assert!(!tree.confirmed_leaves.contains(&path));
        tree.apply_reply(reply(true, false, false));
        assert!(!tree.confirmed_leaves.contains(&path));
        tree.apply_reply(reply(true, false, true));
        assert!(tree.confirmed_leaves.contains(&path));
        assert!(!tree.expanded.contains(&path));
        tree.reset();
        assert!(!tree.confirmed_leaves.contains(&path));
    }
    #[test]
    fn latest_path_request_wins() {
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            unlocked: true,
            folders: vec![],
        }));
        let mut tree = FolderTree::new(egui::Context::default(), policy);
        let first = PathBuf::from("first");
        let second = PathBuf::from("second");
        tree.pending_choice = Some(second.clone());
        tree.apply_reply(Reply {
            generation: tree.generation,
            path: first,
            kind: JobKind::Choice,
            children: Arc::new(vec![]),
            allowed: true,
            complete: true,
            failed: false,
        });
        assert!(tree.take_choice().is_none());
        tree.apply_reply(Reply {
            generation: tree.generation,
            path: second.clone(),
            kind: JobKind::Choice,
            children: Arc::new(vec![]),
            allowed: true,
            complete: true,
            failed: false,
        });
        let choice = tree.take_choice().unwrap();
        assert_eq!(choice.path, second);
        assert!(!choice.keep_tree_focus);
    }
    #[test]
    fn open_drawer_renders_while_root_is_pending() {
        let ctx = egui::Context::default();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            unlocked: true,
            folders: vec![],
        }));
        let mut tree = FolderTree::new(ctx.clone(), policy.clone());
        let path = PathBuf::from("pending-root");
        tree.root = Some(path.clone());
        tree.current = Some(path.clone());
        tree.identity = Some((0, true, vec![]));
        tree.pending.insert(path.clone());
        tree.open = true;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let ctx = ui.ctx();
            tree.show(ctx, &policy, Some(&path), ctx.content_rect(), true);
        });
        output.textures_delta.clear();
        assert!(
            !output.shapes.is_empty(),
            "drawer must render before filesystem reply"
        );
        assert!(tree.pending.contains(&path));
        assert!(!tree.children.contains_key(&path));
    }
}
