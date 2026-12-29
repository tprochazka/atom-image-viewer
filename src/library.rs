//! Folder and SQLite operations live off the render thread, including all SMB I/O.
use crate::localization::{format as trf, text as tr};
use crate::{
    catalog::{Catalog, CatalogOrder},
    files,
    privacy::PrivacySnapshot,
    settings::SlideshowSource,
    slideshow::{
        DeleteAction, MixedSlideshow, PlaybackPreview, PreviewPhoto, SourceProgress,
        update_catalog_delete,
    },
    slideshow_options::SlideshowOrder,
};
use eframe::egui;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc,
    },
    time::UNIX_EPOCH,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Name,
    Path,
    Modified,
    Created,
    Exif,
    Size,
    Shuffle,
    Favorites,
}
impl Sort {
    pub const ALL: [Self; 8] = [
        Self::Name,
        Self::Path,
        Self::Modified,
        Self::Created,
        Self::Exif,
        Self::Size,
        Self::Shuffle,
        Self::Favorites,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Name => tr("name"),
            Self::Path => tr("path"),
            Self::Modified => tr("date-modified"),
            Self::Created => tr("date-created"),
            Self::Exif => tr("date-taken-exif"),
            Self::Size => tr("size"),
            Self::Shuffle => tr("random"),
            Self::Favorites => tr("favorites-first"),
        }
    }
    fn order(self) -> CatalogOrder {
        match self {
            Self::Name => CatalogOrder::Name,
            Self::Path => CatalogOrder::Path,
            Self::Modified => CatalogOrder::Modified,
            Self::Created => CatalogOrder::Created,
            Self::Exif => CatalogOrder::Exif,
            Self::Size => CatalogOrder::Size,
            Self::Shuffle => CatalogOrder::Shuffle,
            Self::Favorites => CatalogOrder::Favorites,
        }
    }
}
#[derive(Clone)]
struct Entry {
    path: PathBuf,
    name: String,
    modified: u64,
    created: u64,
    // The outer option distinguishes unread EXIF from a file without a date.
    exif: Option<Option<i64>>,
    size: u64,
}
pub enum Command {
    GalleryGuarded(Box<Command>, std::sync::Mutex<mpsc::Receiver<()>>),
    Open(PathBuf, Sort, bool, bool),
    OpenFolder {
        root: PathBuf,
        current: Option<PathBuf>,
        recursive: bool,
        sort: Sort,
        descending: bool,
    },
    Catalog {
        root: PathBuf,
        scan: bool,
        exif: bool,
        order: SlideshowOrder,
        descending: bool,
        favorites: Vec<PathBuf>,
    },
    Mix {
        fresh: bool,
        sources: Vec<SlideshowSource>,
        exif: bool,
        favorites: Vec<PathBuf>,
    },
    GalleryMix {
        sources: Vec<SlideshowSource>,
        exif: bool,
        favorites: Vec<PathBuf>,
        target: (PathBuf, PathBuf, u64),
    },
    SourceOrder {
        root: PathBuf,
        order: SlideshowOrder,
        descending: bool,
        reshuffle: bool,
        exif: bool,
        favorites: Vec<PathBuf>,
    },
    StageDelete(PathBuf, Vec<PathBuf>),
    StageDeleteDirected {
        path: PathBuf,
        roots: Vec<PathBuf>,
        direction: i64,
    },
    RemoveMoved {
        path: PathBuf,
        roots: Vec<PathBuf>,
        direction: i64,
    },
    /// Persist a completed move without changing the active session or sending a view reply.
    CommitMovedMaintenance {
        path: PathBuf,
        roots: Vec<PathBuf>,
    },
    /// Return the current view after background structural maintenance.
    RefreshCurrent,
    /// Reconcile an already completed rename without accepting an old UI reply.
    RelocateMaintenance {
        old: PathBuf,
        new: PathBuf,
        roots: Vec<PathBuf>,
    },
    UndoDelete(PathBuf, Vec<PathBuf>),
    UndoDeleteKeepingSelection(PathBuf, Vec<PathBuf>),
    CommitDelete(PathBuf, Vec<PathBuf>),
    ReadSourceProgress(Vec<PathBuf>),
    PrepareSlideshowSource {
        root: PathBuf,
        exif: bool,
        completed: mpsc::Sender<Result<SourceProgress, String>>,
    },
    PlaybackPreview {
        before: usize,
        after: usize,
    },
    PlaybackGrid {
        start: u64,
        origin: u64,
        count: usize,
    },
    GalleryFolderSnapshot {
        path: Option<PathBuf>,
        root: Option<PathBuf>,
        recursive: bool,
        sort: Sort,
        descending: bool,
    },
    ResetSource(PathBuf),
    Favorites(Vec<PathBuf>),
    FavoritesAt(Vec<PathBuf>, PathBuf, Vec<PathBuf>),
    FavoritesInOrder(crate::photo_favorites::Query, Option<PathBuf>),
    RepeatPolicy {
        folder: bool,
        presentation: bool,
    },
    Step(i64),
    StepPlaybackGrid {
        version: u64,
        current: PreviewPhoto,
        target: PreviewPhoto,
    },
    StepPreview {
        version: u64,
        current: PreviewPhoto,
        target: PreviewPhoto,
    },
    Jump(u64),
    GalleryJump {
        path: PathBuf,
        root: Option<PathBuf>,
        position: u64,
    },
    Sort(Sort, bool),
    Star(PathBuf, bool),
    Relocate(PathBuf, PathBuf),
    Clear,
    Shutdown,
}
pub struct Reply {
    pub id: u64,
    pub result: Result<View, String>,
}
pub struct PlaybackGridReply {
    pub id: u64,
    pub version: u64,
    pub start: u64,
    pub origin: u64,
    pub known_end: u64,
    pub backward_limit: Option<u64>,
    pub items: Vec<PreviewPhoto>,
    pub pending: bool,
    pub truncated: bool,
    pub complete: bool,
    pub error: Option<String>,
}
pub struct PreviewReply {
    pub policy: Option<PrivacySnapshot>,
    pub id: u64,
    pub version: u64,
    pub generation: u64,
    pub complete: bool,
    pub result: Result<PlaybackPreview, String>,
}
pub struct View {
    pub playback_warning: Option<String>,
    pub source_progress: Vec<SourceProgress>,
    pub path: Option<PathBuf>,
    pub next: Vec<PathBuf>,
    pub total: u64,
    pub collection_total: Option<u64>,
    pub position: u64,
    pub root: PathBuf,
    pub catalog: bool,
    pub mixed: bool,
    pub forward_end: bool,
    pub backward_end: bool,
}
#[cfg(test)]
type MaintenanceBlockHook = (PathBuf, mpsc::Sender<()>, mpsc::Receiver<()>);
#[cfg(test)]
static MAINTENANCE_BLOCK_HOOK: Mutex<Option<MaintenanceBlockHook>> = Mutex::new(None);
#[cfg(test)]
static GALLERY_SCAN_BLOCK_HOOK: Mutex<Option<MaintenanceBlockHook>> = Mutex::new(None);
#[cfg(test)]
static ACTIVE_DELETE_FAIL_ONCE: Mutex<Option<PathBuf>> = Mutex::new(None);

#[derive(Clone)]
struct DeleteRecord {
    path: PathBuf,
    action: DeleteAction,
    relocated_to: Option<PathBuf>,
}

// The global locks protect only maps/log snapshots; filesystem work is done
// under the lock belonging to one canonical root, never under a global lock.
#[derive(Default)]
struct MaintenanceCoordinator {
    log: Mutex<Vec<DeleteRecord>>,
    roots: Mutex<std::collections::HashMap<PathBuf, Arc<Mutex<usize>>>>,
}
impl MaintenanceCoordinator {
    fn root_lock(&self, root: &Path) -> Arc<Mutex<usize>> {
        self.roots
            .lock()
            .expect("maintenance root map")
            .entry(root.to_owned())
            .or_default()
            .clone()
    }
    fn append(&self, path: PathBuf, action: DeleteAction) -> usize {
        let mut log = self.log.lock().expect("maintenance log");
        log.push(DeleteRecord {
            path,
            action,
            relocated_to: None,
        });
        log.len()
    }
    fn append_relocate(&self, old: PathBuf, new: PathBuf) -> usize {
        let mut log = self.log.lock().expect("maintenance log");
        log.push(DeleteRecord {
            path: old,
            action: DeleteAction::Commit,
            relocated_to: Some(new),
        });
        log.len()
    }
    fn replay(
        &self,
        root: &Path,
        applied: &mut usize,
        policy: &RwLock<PrivacySnapshot>,
    ) -> anyhow::Result<()> {
        let start = *applied;
        let records = self.log.lock().expect("maintenance log")[start..].to_vec();
        for (offset, record) in records.iter().enumerate() {
            let index = start + offset;
            if record.path.starts_with(root) {
                anyhow::ensure!(
                    progress_allowed(policy, &record.path) && progress_allowed(policy, root),
                    tr("the-index-is-protected-or-unavailable")
                );
                if !crate::catalog::has_index(root) {
                    *applied = index + 1;
                    continue;
                }
                let mut db = Catalog::open(root)?;
                if let Some(new) = &record.relocated_to {
                    anyhow::ensure!(
                        progress_allowed(policy, new),
                        tr("the-index-is-protected-or-unavailable")
                    );
                    if db.position_of(&record.path)?.is_some() {
                        db.relocate(&record.path, new)?;
                    }
                } else {
                    let mut last = crate::slideshow::load_cursor(root);
                    update_catalog_delete(&mut db, root, &record.path, record.action, &mut last)?;
                }
            }
            *applied = index + 1;
        }
        Ok(())
    }
    fn reconcile(&self, root: &Path, policy: &RwLock<PrivacySnapshot>) -> anyhow::Result<()> {
        let lock = self.root_lock(root);
        let mut applied = lock.lock().expect("maintenance root");
        self.replay(root, &mut applied, policy)
    }
}

#[derive(Default)]
struct FolderRequests {
    open: AtomicU64,
    preview: AtomicU64,
    stopped: AtomicBool,
}

impl FolderRequests {
    fn active(&self, generation: &AtomicU64, id: u64) -> bool {
        !self.stopped.load(Ordering::Acquire) && {
            let current = generation.load(Ordering::Acquire);
            current == 0 || current == id
        }
    }
}

struct SlideshowScan<'a> {
    active: &'a AtomicBool,
    ctx: &'a egui::Context,
}

impl<'a> SlideshowScan<'a> {
    fn start(active: &'a AtomicBool, ctx: &'a egui::Context) -> Self {
        active.store(true, Ordering::Release);
        ctx.request_repaint();
        Self { active, ctx }
    }
}

impl Drop for SlideshowScan<'_> {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
        self.ctx.request_repaint();
    }
}

pub struct Worker {
    pub tx: mpsc::Sender<(u64, Command)>,
    pub rx: mpsc::Receiver<Reply>,
    pub maintenance_warning_rx: mpsc::Receiver<()>,
    pub maintenance_refresh_rx: mpsc::Receiver<()>,
    pub source_progress_rx: mpsc::Receiver<(u64, Vec<SourceProgress>)>,
    pub playback_preview_rx: mpsc::Receiver<PreviewReply>,
    pub preview_generation: Arc<AtomicU64>,
    pub playback_grid_rx: mpsc::Receiver<PlaybackGridReply>,
    pub gallery_folder_rx: mpsc::Receiver<(u64, crate::gallery::Source, bool)>,
    pub progress: Arc<std::sync::atomic::AtomicU64>,
    pub folder_exif_requested: Arc<AtomicBool>,
    pub reading_folder_exif: Arc<AtomicUsize>,
    pub(crate) scanning_slideshow: Arc<AtomicBool>,
    pub cancel: Arc<AtomicBool>,
    folder_requests: Arc<FolderRequests>,
    thread: Option<std::thread::JoinHandle<()>>,
}
#[derive(Clone, Copy)]
struct RepeatPolicy {
    folder: bool,
    presentation: bool,
}
impl Default for RepeatPolicy {
    fn default() -> Self {
        Self {
            folder: true,
            presentation: true,
        }
    }
}
fn removal_position(index: u64, len: u64, direction: i64, repeat: bool) -> u64 {
    if len == 0 {
        return 0;
    }
    if direction < 0 {
        if index > 0 {
            (index - 1).min(len - 1)
        } else if repeat {
            len - 1
        } else {
            0
        }
    } else if index < len {
        index
    } else if repeat {
        0
    } else {
        len - 1
    }
}

fn step_position(pos: u64, delta: i64, len: u64, repeat: bool) -> u64 {
    if len == 0 {
        return 0;
    }
    let value = pos as i128 + delta as i128;
    if repeat {
        value.rem_euclid(len as i128) as u64
    } else {
        value.clamp(0, len as i128 - 1) as u64
    }
}
enum Session {
    Empty,
    OrderedFavorites {
        reader: Arc<crate::photo_favorites::Reader>,
        pos: u64,
    },
    Folder {
        root: PathBuf,
        entries: Arc<Vec<Entry>>,
        pos: usize,
    },
    Index {
        root: PathBuf,
        db: Catalog,
        pos: u64,
    },
    Mixed(MixedSlideshow),
}
fn allowed(policy: &RwLock<PrivacySnapshot>, path: &Path) -> bool {
    crate::privacy::allows_worker(policy, path)
}
fn seconds(t: std::io::Result<std::time::SystemTime>) -> u64 {
    t.ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|t| t.as_secs())
        .unwrap_or(0)
}
fn scan_folder(
    root: &Path,
    policy: &RwLock<PrivacySnapshot>,
    cancel: &dyn Fn() -> bool,
) -> anyhow::Result<Vec<Entry>> {
    anyhow::ensure!(!cancel(), tr("cancelled"));
    let mut entries = vec![];
    for entry in std::fs::read_dir(root)? {
        if cancel() {
            anyhow::bail!(tr("cancelled"))
        }
        let entry = entry?;
        let path = entry.path();
        if !files::is_image(&path) || !entry.file_type()?.is_file() || !allowed(policy, &path) {
            continue;
        }
        let meta = entry.metadata()?;
        entries.push(Entry {
            name: entry.file_name().to_string_lossy().to_lowercase(),
            modified: seconds(meta.modified()),
            created: seconds(meta.created()),
            exif: None,
            size: meta.len(),
            path,
        });
    }
    Ok(entries)
}
fn scan_folder_recursive(
    root: &Path,
    policy: &RwLock<PrivacySnapshot>,
    cancel: &dyn Fn() -> bool,
    progress: impl Fn(u64),
) -> anyhow::Result<Vec<Entry>> {
    if cancel() {
        anyhow::bail!(tr("cancelled"));
    }
    anyhow::ensure!(
        allowed(policy, root) && root.is_dir(),
        tr("the-folder-is-locked-or-unavailable")
    );
    let mut entries = Vec::new();
    for entry in walkdir::WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| !cancel() && allowed(policy, e.path()))
    {
        if cancel() {
            anyhow::bail!(tr("cancelled"));
        }
        let Ok(entry) = entry else {
            continue;
        };
        if !entry.file_type().is_file() || !files::is_image(entry.path()) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let path = entry.path().to_path_buf();
        entries.push(Entry {
            name: entry.file_name().to_string_lossy().to_lowercase(),
            modified: seconds(meta.modified()),
            created: seconds(meta.created()),
            size: meta.len(),
            exif: None,
            path,
        });
        if entries.len().is_multiple_of(256) {
            progress(entries.len() as u64);
        }
    }
    if cancel() {
        anyhow::bail!(tr("cancelled"));
    }
    progress(entries.len() as u64);
    Ok(entries)
}

fn read_folder_exif(
    entries: &mut [Entry],
    keep_reading: impl Fn() -> bool,
    mut read: impl FnMut(&Path) -> Option<Option<i64>>,
    progress: impl Fn(u64),
) -> bool {
    progress(0);
    for (index, entry) in entries.iter_mut().enumerate() {
        if !keep_reading() {
            return false;
        }
        if entry.exif.is_none() {
            entry.exif = read(&entry.path);
        }
        if (index + 1).is_multiple_of(256) {
            progress((index + 1) as u64);
        }
    }
    progress(entries.len() as u64);
    keep_reading()
}

// Windows background mode lowers I/O as well as CPU priority. A recursive
// walk can otherwise saturate the same volume the photo decoder is reading.
#[cfg(windows)]
struct BackgroundScan;

#[cfg(windows)]
impl BackgroundScan {
    fn enter() -> Option<Self> {
        use windows::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
        };
        // The pseudo-handle is for this thread, as required by background mode.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) }
            .ok()
            .map(|()| Self)
    }
}

#[cfg(windows)]
impl Drop for BackgroundScan {
    fn drop(&mut self) {
        use windows::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_END,
        };
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_END) };
    }
}

#[derive(Clone, Copy)]
struct FolderOrder {
    recursive: bool,
    sort: Sort,
    descending: bool,
}

#[derive(Clone)]
struct FolderScanner {
    ctx: egui::Context,
    policy: Arc<RwLock<PrivacySnapshot>>,
    progress: Arc<AtomicU64>,
    exif_requested: Arc<AtomicBool>,
    reading_exif: Arc<AtomicUsize>,
}

impl FolderScanner {
    fn report(&self, count: u64) {
        self.progress.store(count, Ordering::Relaxed);
        self.ctx.request_repaint();
    }

    fn fill_exif(&self, entries: &mut [Entry], cancel: &dyn Fn() -> bool) -> bool {
        let keep_reading = || self.exif_requested.load(Ordering::Acquire) && !cancel();
        if !keep_reading() {
            return false;
        }
        self.reading_exif.fetch_add(1, Ordering::AcqRel);
        let filled = read_folder_exif(
            entries,
            keep_reading,
            |path| allowed(&self.policy, path).then(|| crate::metadata::read(path).taken),
            |count| self.report(count),
        );
        self.reading_exif.fetch_sub(1, Ordering::AcqRel);
        self.ctx.request_repaint();
        filled
    }

    fn scan(
        &self,
        root: &Path,
        order: FolderOrder,
        cancel: &dyn Fn() -> bool,
    ) -> anyhow::Result<(Vec<Entry>, Sort)> {
        #[cfg(windows)]
        let _background = order.recursive.then(BackgroundScan::enter).flatten();
        self.report(0);
        let mut entries = if order.recursive {
            scan_folder_recursive(root, &self.policy, cancel, |count| self.report(count))?
        } else {
            scan_folder(root, &self.policy, cancel)?
        };
        // Preserve the listing if only its EXIF sort was superseded.
        let sort = if order.sort == Sort::Exif && !self.fill_exif(&mut entries, cancel) {
            Sort::Name
        } else {
            order.sort
        };
        anyhow::ensure!(!cancel(), tr("cancelled"));
        sort_entries(&mut entries, sort, order.descending);
        Ok((entries, sort))
    }
}

struct GalleryFolderJob {
    id: u64,
    requested: Option<PathBuf>,
    order: FolderOrder,
    cached: Option<(PathBuf, Arc<Vec<Entry>>)>,
}

fn start_gallery_folder_worker(
    scanner: FolderScanner,
    requests: Arc<FolderRequests>,
    results: mpsc::Sender<(u64, crate::gallery::Source, bool)>,
) -> mpsc::Sender<GalleryFolderJob> {
    let (send, receive) = mpsc::channel::<GalleryFolderJob>();
    std::thread::Builder::new()
        .name("gallery-folder-scan".into())
        .spawn(move || {
            while let Ok(job) = receive.recv() {
                let job = receive.try_iter().last().unwrap_or(job);
                let cancelled = || !requests.active(&requests.preview, job.id);
                if cancelled() {
                    continue;
                }
                let snapshot = scanner.policy.read().ok().map(|policy| policy.clone());
                let access = job.requested.as_ref().map(|folder| {
                    snapshot
                        .as_ref()
                        .and_then(|policy| policy.check(folder).ok())
                });
                let locked = access == Some(Some(false));
                let folder = job
                    .requested
                    .filter(|_| access == Some(Some(true)))
                    .map(|root| root.canonicalize().unwrap_or(root));
                #[cfg(test)]
                {
                    let hook = {
                        let mut slot = GALLERY_SCAN_BLOCK_HOOK.lock().unwrap();
                        if slot
                            .as_ref()
                            .is_some_and(|(path, _, _)| folder.as_ref() == Some(path))
                        {
                            slot.take()
                        } else {
                            None
                        }
                    };
                    if let Some((_, entered, resume)) = hook {
                        let _ = entered.send(());
                        let _ = resume.recv();
                    }
                }
                let paths = match (folder, job.cached) {
                    (Some(folder), Some((root, entries))) if folder == root => {
                        entries.iter().map(|entry| entry.path.clone()).collect()
                    }
                    (Some(folder), _) => scanner
                        .scan(&folder, job.order, &cancelled)
                        .map(|(entries, _)| entries.into_iter().map(|entry| entry.path).collect())
                        .unwrap_or_default(),
                    _ => Vec::new(),
                };
                if !cancelled()
                    && snapshot.is_some_and(|expected| {
                        scanner
                            .policy
                            .read()
                            .is_ok_and(|policy| crate::privacy::same_policy(&expected, &policy))
                    })
                {
                    if results
                        .send((
                            job.id,
                            crate::gallery::Source::Paths(Arc::new(paths)),
                            locked,
                        ))
                        .is_err()
                    {
                        break;
                    }
                    scanner.ctx.request_repaint();
                }
            }
        })
        .expect("gallery folder scanner");
    send
}

fn sort_entries(entries: &mut [Entry], sort: Sort, descending: bool) {
    match sort {
        Sort::Path => entries.sort_by_cached_key(|entry| crate::path_order::Key::new(&entry.path)),
        Sort::Favorites => {
            let favorites: std::collections::HashSet<_> =
                crate::photo_favorites::stored_paths().into_iter().collect();
            entries.sort_by_key(|e| !favorites.contains(&e.path));
        }
        Sort::Shuffle => {
            use rand::seq::SliceRandom;
            entries.shuffle(&mut rand::rng());
        }
        _ => entries.sort_by(|a, b| {
            let cmp = match sort {
                Sort::Name => natord::compare(&a.name, &b.name),
                Sort::Modified => a.modified.cmp(&b.modified),
                Sort::Created => a.created.cmp(&b.created),
                Sort::Exif => a.exif.flatten().cmp(&b.exif.flatten()),
                Sort::Size => a.size.cmp(&b.size),
                _ => std::cmp::Ordering::Equal,
            };
            cmp.then_with(|| natord::compare(&a.name, &b.name))
        }),
    }
    if descending {
        entries.reverse()
    }
}
fn save_cursor(root: &Path, pos: u64) {
    let _ = crate::slideshow::save_cursor(root, pos);
}
fn load_cursor(root: &Path) -> u64 {
    crate::slideshow::load_cursor(root).unwrap_or(0)
}
impl Session {
    // Keep detail navigation on the indexed snapshot shared with the gallery.
    // Only the existing edit/undo handlers need a mutable folder list.
    fn materialize_favorites(&mut self, policy: &RwLock<PrivacySnapshot>) -> anyhow::Result<()> {
        let Self::OrderedFavorites { reader, pos } = self else {
            return Ok(());
        };
        anyhow::ensure!(reader.permitted(policy), tr("privacy-policy-unavailable"));
        let cached = reader.metadata();
        let entries = reader
            .page(0, reader.total)?
            .into_iter()
            .map(|path| {
                let meta = cached.get(&path).cloned().unwrap_or_default();
                Entry {
                    name: path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_lowercase(),
                    modified: meta.modified,
                    created: meta.created,
                    exif: None,
                    size: meta.size,
                    path,
                }
            })
            .collect();
        anyhow::ensure!(reader.permitted(policy), tr("privacy-policy-unavailable"));
        *self = Self::Folder {
            root: PathBuf::new(),
            entries: Arc::new(entries),
            pos: *pos as usize,
        };
        Ok(())
    }

    fn item_path(&self, index: u64) -> anyhow::Result<Option<PathBuf>> {
        match self {
            Self::Folder { entries, .. } => Ok(entries.get(index as usize).map(|e| e.path.clone())),
            Self::OrderedFavorites { reader, .. } => reader.get(index),
            Self::Index { db, .. } => db.get(index),
            Self::Empty => Ok(None),
            Self::Mixed(_) => unreachable!("mixed slideshows have a separate planner"),
        }
    }

    fn playback_preview(
        &self,
        before: usize,
        after: usize,
        policy: &RwLock<PrivacySnapshot>,
        repeat: RepeatPolicy,
    ) -> anyhow::Result<PlaybackPreview> {
        self.playback_preview_budget(
            before,
            after,
            policy,
            crate::slideshow::PreviewBudget::new(),
            repeat,
        )
    }
    fn playback_preview_budget(
        &self,
        before: usize,
        after: usize,
        policy: &RwLock<PrivacySnapshot>,
        mut budget: crate::slideshow::PreviewBudget,
        repeat: RepeatPolicy,
    ) -> anyhow::Result<PlaybackPreview> {
        if let Session::Mixed(mixed) = self {
            return mixed.preview(before, after, policy);
        }
        let before = before.min(127);
        let after = after.min(127 - before);
        let (root, len, current, catalog): (&Path, u64, u64, bool) = match self {
            Session::Folder { root, entries, pos } => {
                (root, entries.len() as u64, *pos as u64, false)
            }
            Session::Index { root, db, pos } => (root, db.len(), *pos, true),
            Session::OrderedFavorites { reader, pos } => {
                anyhow::ensure!(reader.permitted(policy), tr("privacy-policy-unavailable"));
                (Path::new(""), reader.total, *pos, false)
            }
            _ => anyhow::bail!(tr("no-active-library")),
        };
        anyhow::ensure!(len > 0, tr("no-photos"));
        let repeating = if catalog {
            repeat.presentation
        } else {
            repeat.folder
        };
        let path = self
            .item_path(current)?
            .filter(|p| allowed(policy, p))
            .ok_or_else(|| anyhow::anyhow!(tr("the-current-photo-is-unavailable")))?;
        let mut previous = Vec::new();
        let mut next = Vec::new();
        for (direction, limit, out) in [(-1i64, before, &mut previous), (1, after, &mut next)] {
            let mut pos = current;
            for _ in 0..limit {
                if budget.truncated {
                    break;
                }
                let mut found = None;
                for _ in 0..len {
                    if !budget.take() {
                        break;
                    }
                    let next = step_position(pos, direction, len, repeating);
                    if !repeating && next == pos {
                        break;
                    }
                    pos = next;
                    if let Some(path) = self.item_path(pos)?
                        && allowed(policy, &path)
                    {
                        found = Some((pos, path));
                        break;
                    }
                    // Folder stepping does not skip locked paths.
                    if !catalog {
                        break;
                    }
                }
                let Some((position, path)) = found else { break };
                out.push(PreviewPhoto {
                    path,
                    root: root.to_owned(),
                    position,
                    offset: 0,
                });
            }
        }
        previous.reverse();
        let current_index = previous.len();
        let mut photos = previous;
        photos.push(PreviewPhoto {
            path,
            root: root.to_owned(),
            position: current,
            offset: 0,
        });
        photos.extend(next);
        for (i, photo) in photos.iter_mut().enumerate() {
            photo.offset = i as i32 - current_index as i32;
        }
        Ok(PlaybackPreview {
            photos,
            current_index,
            truncated: budget.truncated,
        })
    }
    fn advance_preview(
        &mut self,
        delta: i64,
        policy: &RwLock<PrivacySnapshot>,
        repeat: RepeatPolicy,
    ) -> anyhow::Result<()> {
        let direction = delta.signum();
        for _ in 0..delta.unsigned_abs() {
            match self {
                Session::OrderedFavorites { reader, pos } => {
                    *pos = step_position(*pos, direction, reader.total, repeat.folder);
                }
                Session::Folder { entries, pos, .. } if !entries.is_empty() => {
                    *pos =
                        step_position(*pos as u64, direction, entries.len() as u64, repeat.folder)
                            as usize
                }
                Session::Index { db, pos, root } if !db.is_empty() => {
                    *pos = step_position(*pos, direction, db.len(), repeat.presentation);
                    for _ in 0..db.len() {
                        if db.get(*pos)?.is_some_and(|p| allowed(policy, &p)) {
                            break;
                        }
                        let next = step_position(*pos, direction, db.len(), repeat.presentation);
                        if next == *pos {
                            break;
                        }
                        *pos = next;
                    }
                    save_cursor(root, *pos);
                }
                Session::Mixed(mixed) => mixed.step(direction, policy)?,
                _ => {}
            }
        }
        Ok(())
    }
    fn skip_locked(
        &mut self,
        policy: &RwLock<PrivacySnapshot>,
        direction: i64,
        repeat: RepeatPolicy,
    ) -> anyhow::Result<()> {
        if let Self::Index { db, pos, .. } = self {
            for _ in 0..db.len() {
                if db.get(*pos)?.is_some_and(|p| allowed(policy, &p)) {
                    return Ok(());
                }
                let next = step_position(*pos, direction, db.len(), repeat.presentation);
                if next == *pos {
                    break;
                }
                *pos = next;
            }
        }
        Ok(())
    }
    fn view(&self, policy: &RwLock<PrivacySnapshot>, repeat: RepeatPolicy) -> anyhow::Result<View> {
        if let Self::Mixed(mixed) = self {
            let view = mixed.view(policy)?;
            let (backward_end, forward_end) = mixed.boundary_flags();
            return Ok(View {
                backward_end,
                forward_end,
                playback_warning: None,
                source_progress: view.source_progress,
                path: view.path,
                next: view.next,
                total: view.total,
                collection_total: Some(view.collection_total),
                position: view.position,
                root: view.root,
                catalog: true,
                mixed: true,
            });
        }
        let (root, total, pos, catalog): (&Path, u64, u64, bool) = match self {
            Self::Empty => {
                return Ok(View {
                    backward_end: false,
                    forward_end: false,
                    playback_warning: None,
                    source_progress: vec![],
                    path: None,
                    next: vec![],
                    root: PathBuf::new(),
                    total: 0,
                    collection_total: None,
                    position: 0,
                    catalog: false,
                    mixed: false,
                });
            }
            Self::Folder { root, entries, pos } => (root, entries.len() as u64, *pos as u64, false),
            Self::OrderedFavorites { reader, pos } => {
                anyhow::ensure!(reader.permitted(policy), tr("privacy-policy-unavailable"));
                (Path::new(""), reader.total, *pos, false)
            }
            Self::Index { root, db, pos } => (root, db.len(), *pos, true),
            Self::Mixed(_) => unreachable!("mixed view handled above"),
        };
        let path = self.item_path(pos)?.filter(|p| allowed(policy, p));
        let repeating = if catalog {
            repeat.presentation
        } else {
            repeat.folder
        };
        // Hints are untrusted: the decoder validates privacy and source identity.
        // In particular, do not resolve offline favorites on this actor merely
        // to warm their cache. Wrap exactly like Next/Previous navigation.
        let mut next = Vec::new();
        if total > 1 {
            for i in [
                step_position(pos, 1, total, repeating),
                step_position(pos, -1, total, repeating),
            ] {
                if i == pos {
                    continue;
                }
                let candidate = self.item_path(i).ok().flatten();
                if let Some(candidate) = candidate
                    && !next.contains(&candidate)
                {
                    next.push(candidate);
                }
            }
        }
        Ok(View {
            backward_end: !repeating && total > 0 && pos == 0,
            forward_end: !repeating && total > 0 && pos + 1 >= total,
            playback_warning: None,
            source_progress: match self {
                Self::Index { root, db, .. } if allowed(policy, root) => vec![SourceProgress::new(
                    root.clone(),
                    Some(db.len()),
                    crate::slideshow::load_cursor(root),
                )],
                _ => vec![],
            },
            path,
            next,
            root: root.to_owned(),
            total,
            collection_total: None,
            position: pos,
            catalog,
            mixed: false,
        })
    }
}

// Separate queues prevent a sleeping UNC or mapped network drive from occupying
// the workers reserved for local folders. Workers are reused across refreshes.
struct ProgressJob {
    id: u64,
    root: PathBuf,
    active: Option<SourceProgress>,
}
type ProgressRead = Arc<dyn Fn(&ProgressJob) -> Option<SourceProgress> + Send + Sync>;
struct ProgressQueue {
    jobs: std::sync::Mutex<Option<std::collections::VecDeque<ProgressJob>>>,
    ready: std::sync::Condvar,
}
impl ProgressQueue {
    fn new() -> Self {
        Self {
            jobs: std::sync::Mutex::new(Some(Default::default())),
            ready: std::sync::Condvar::new(),
        }
    }
    fn replace(&self, jobs: std::collections::VecDeque<ProgressJob>) {
        if let Ok(mut queue) = self.jobs.lock() {
            *queue = Some(jobs);
            self.ready.notify_all();
        }
    }
    fn next(&self) -> Option<ProgressJob> {
        let mut queue = self.jobs.lock().ok()?;
        loop {
            if let Some(job) = queue.as_mut()?.pop_front() {
                return Some(job);
            }
            queue = self.ready.wait(queue).ok()?;
        }
    }
    fn close(&self) {
        if let Ok(mut queue) = self.jobs.lock() {
            *queue = None;
            self.ready.notify_all();
        }
    }
}
struct ProgressReader {
    local: Arc<ProgressQueue>,
    network: Arc<ProgressQueue>,
    generation: Arc<AtomicU64>,
}
impl Drop for ProgressReader {
    fn drop(&mut self) {
        self.local.close();
        self.network.close();
    }
}
fn progress_allowed(policy: &RwLock<PrivacySnapshot>, path: &Path) -> bool {
    crate::privacy::allows_worker(policy, path)
}
pub(crate) fn network_path(path: &Path) -> bool {
    #[cfg(windows)]
    {
        let text = path.as_os_str().to_string_lossy();
        // Extended-length drive paths are local or mapped drives, while extended
        // UNC paths are network paths just like ordinary UNC paths.
        let text = if let Some(rest) = text.strip_prefix(r"\\?\") {
            if rest
                .get(..4)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("UNC\\"))
            {
                return true;
            }
            rest
        } else {
            if text.starts_with(r"\\") || text.starts_with("//") {
                return true;
            }
            &text
        };
        if text.as_bytes().get(1) == Some(&b':') {
            let root: Vec<u16> = text[..2].encode_utf16().chain([b'\\' as u16, 0]).collect();
            unsafe extern "system" {
                fn GetDriveTypeW(root: *const u16) -> u32;
            }
            return unsafe { GetDriveTypeW(root.as_ptr()) } == 4;
        }
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        crate::network_mounts::Mounts::read().is_network(path)
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = path;
        false
    }
    #[cfg(windows)]
    false
}

impl ProgressReader {
    fn new(
        ctx: egui::Context,
        policy: Arc<RwLock<PrivacySnapshot>>,
        tx: mpsc::Sender<(u64, Vec<SourceProgress>)>,
    ) -> Self {
        let read = Arc::new(move |job: &ProgressJob| {
            if !progress_allowed(&policy, &job.root) {
                return None;
            }
            let row = if let Some(row) = &job.active {
                row.clone()
            } else if let Ok(root) = job.root.canonicalize() {
                if !progress_allowed(&policy, &root) {
                    return None;
                }
                let index = crate::catalog::existing_index_path(&root);
                let total = Catalog::open_read_only_at(&root, &index)
                    .ok()
                    .map(|db| db.len());
                SourceProgress::new(
                    job.root.clone(),
                    total,
                    crate::slideshow::load_cursor(&root),
                )
            } else {
                SourceProgress::new(job.root.clone(), None, None)
            };
            progress_allowed(&policy, &job.root).then_some(row)
        });
        Self::with_reader(ctx, tx, read)
    }
    fn with_reader(
        ctx: egui::Context,
        tx: mpsc::Sender<(u64, Vec<SourceProgress>)>,
        read: ProgressRead,
    ) -> Self {
        let generation = Arc::new(AtomicU64::new(0));
        let make_pool = |name: &str| {
            let queue = Arc::new(ProgressQueue::new());
            for n in 0..2 {
                let queue = queue.clone();
                let tx = tx.clone();
                let ctx = ctx.clone();
                let generation = generation.clone();
                let read = read.clone();
                std::thread::Builder::new()
                    .name(format!("progress-{name}-{n}"))
                    .spawn(move || {
                        while let Some(job) = queue.next() {
                            if generation.load(Ordering::Acquire) != job.id {
                                continue;
                            }
                            if let Some(row) = read(&job)
                                && generation.load(Ordering::Acquire) == job.id
                            {
                                if tx.send((job.id, vec![row])).is_err() {
                                    break;
                                }
                                ctx.request_repaint();
                            }
                        }
                    })
                    .expect("progress worker");
            }
            queue
        };
        Self {
            local: make_pool("local"),
            network: make_pool("network"),
            generation,
        }
    }
    fn submit(&self, id: u64, roots: &[PathBuf], active: &[SourceProgress]) {
        self.generation.store(id, Ordering::Release);
        let mut local = std::collections::VecDeque::new();
        let mut network = std::collections::VecDeque::new();
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let mut mounts = crate::network_mounts::Mounts::read();
        for root in roots {
            let active = active
                .iter()
                .find(|row| crate::settings::same_folder(&row.root, root))
                .cloned()
                .map(|mut row| {
                    row.root = root.clone();
                    row
                });
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            let remote = mounts.is_network(root);
            #[cfg(not(any(target_os = "linux", target_os = "macos")))]
            let remote = network_path(root);
            let jobs = if remote { &mut network } else { &mut local };
            jobs.push_back(ProgressJob {
                id,
                root: root.clone(),
                active,
            });
        }
        self.local.replace(local);
        self.network.replace(network);
    }
}

enum PreviewSource {
    Mixed(crate::slideshow::MixedPreviewSnapshot),
    Index {
        root: PathBuf,
        db: PathBuf,
        pos: u64,
    },
}
struct PreviewJob {
    source: PreviewSource,
    id: u64,
    version: u64,
    generation: u64,
    before: usize,
    after: usize,
    repeat: RepeatPolicy,
}

type PendingPreview = Arc<(std::sync::Mutex<Option<PreviewJob>>, std::sync::Condvar)>;

fn start_preview_worker(
    ctx: egui::Context,
    policy: Arc<RwLock<PrivacySnapshot>>,
    tx: mpsc::Sender<PreviewReply>,
    generation: Arc<AtomicU64>,
) -> PendingPreview {
    let pending_preview = Arc::new((
        std::sync::Mutex::new(None::<PreviewJob>),
        std::sync::Condvar::new(),
    ));
    let worker_pending = pending_preview.clone();
    let preview_policy = policy;
    let preview_ctx = ctx;
    let preview_tx = tx;
    let worker_generation = generation;
    std::thread::Builder::new()
        .name("playback-preview".into())
        .spawn(move || {
            loop {
                let (lock, ready) = &*worker_pending;
                let mut slot = match lock.lock() {
                    Ok(slot) => slot,
                    Err(_) => break,
                };
                while slot.is_none() {
                    if Arc::strong_count(&worker_pending) == 1 {
                        return;
                    }
                    slot = match ready.wait_timeout(slot, std::time::Duration::from_secs(1)) {
                        Ok((slot, _)) => slot,
                        Err(_) => return,
                    };
                }
                let job = slot.take().unwrap();
                drop(slot);
                if worker_generation.load(Ordering::Acquire) != job.generation {
                    continue;
                }
                let session = match job.source {
                    PreviewSource::Mixed(snapshot) => snapshot.open().map(Session::Mixed),
                    PreviewSource::Index { root, db, pos } => {
                        Catalog::open_read_only_at(&root, &db).map(|db| Session::Index {
                            root,
                            db,
                            pos,
                        })
                    }
                };
                let result = session.map_err(|e| e.to_string());
                let mut size = 8usize;
                loop {
                    if worker_generation.load(Ordering::Acquire) != job.generation {
                        break;
                    }
                    let before = job.before.min(size);
                    let after = job.after.min(size);
                    let expected_policy = preview_policy.read().ok().map(|p| p.clone());
                    let preview = match &result {
                        Ok(Session::Mixed(mixed)) => mixed
                            .preview_on_worker(
                                before,
                                after,
                                &preview_policy,
                                worker_generation.clone(),
                                job.generation,
                            )
                            .map_err(|e| e.to_string()),
                        Ok(session) => session
                            .playback_preview_budget(
                                before,
                                after,
                                &preview_policy,
                                crate::slideshow::PreviewBudget::worker(
                                    worker_generation.clone(),
                                    job.generation,
                                ),
                                job.repeat,
                            )
                            .map_err(|e| e.to_string()),
                        Err(error) => Err(error.clone()),
                    };
                    if worker_generation.load(Ordering::Acquire) != job.generation {
                        break;
                    }
                    let failed = preview.as_ref().map_or(true, |preview| preview.truncated);
                    let complete = failed || size >= job.before.max(job.after);
                    if preview_tx
                        .send(PreviewReply {
                            policy: expected_policy.filter(|expected| {
                                preview_policy.read().is_ok_and(|current| {
                                    crate::privacy::same_policy(expected, &current)
                                })
                            }),
                            id: job.id,
                            version: job.version,
                            generation: job.generation,
                            complete,
                            result: preview,
                        })
                        .is_err()
                    {
                        return;
                    }
                    preview_ctx.request_repaint();
                    if complete {
                        break;
                    }
                    size = size.saturating_mul(2);
                }
            }
        })
        .expect("preview worker");
    pending_preview
}

impl Worker {
    pub fn new(ctx: egui::Context, policy: Arc<RwLock<PrivacySnapshot>>) -> Self {
        let (tx, commands) = mpsc::channel::<(u64, Command)>();
        let (results, rx) = mpsc::channel();
        let (maintenance_warning_tx, maintenance_warning_rx) = mpsc::channel();
        let (maintenance_refresh_tx, maintenance_refresh_rx) = mpsc::channel();
        let (source_progress_tx, source_progress_rx) = mpsc::channel();
        let (playback_preview_tx, playback_preview_rx) = mpsc::channel();
        let preview_generation = Arc::new(AtomicU64::new(0));
        let actor_generation = preview_generation.clone();
        let (playback_grid_tx, playback_grid_rx) = mpsc::channel();
        let (gallery_folder_tx, gallery_folder_rx) = mpsc::channel();
        let progress = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let mut progress_reader: Option<ProgressReader> = None;
        let cancel = Arc::new(AtomicBool::new(false));
        let cancelled = cancel.clone();
        let scanning_slideshow = Arc::new(AtomicBool::new(false));
        let slideshow_scan = scanning_slideshow.clone();
        let folder_requests = Arc::new(FolderRequests::default());
        let requests = folder_requests.clone();
        let folder_exif_requested = Arc::new(AtomicBool::new(true));
        let reading_folder_exif = Arc::new(AtomicUsize::new(0));
        let scanner = FolderScanner {
            ctx: ctx.clone(),
            policy: policy.clone(),
            progress: progress.clone(),
            exif_requested: folder_exif_requested.clone(),
            reading_exif: reading_folder_exif.clone(),
        };
        let thread = std::thread::Builder::new()
            .name("photo-library".into())
            .spawn(move || {
                let progress = |count| scanner.report(count);
                let build_slideshow_catalog = |root: &Path, exif| {
                    let _scan = SlideshowScan::start(&slideshow_scan, &ctx);
                    progress(0);
                    Catalog::build_filtered(root, exif, progress, &cancelled, |path| allowed(&policy, path))?;
                    Ok(())
                };
                let coordinator = Arc::new(MaintenanceCoordinator::default());
                let mut maintenance_tx: Option<mpsc::Sender<PathBuf>> = None;
                let mut maintenance_thread: Option<std::thread::JoinHandle<()>> = None;
                let mut pending_preview: Option<PendingPreview> = None;
                let mut gallery_scanner = None;
                let mut session = Session::Empty;
                let mut folder_order: Option<(Sort, bool)> = None;
                let mut repeat = RepeatPolicy::default();
                let mut session_version = 0u64;
                let mut grid: Option<crate::slideshow::PlaybackGridPlanner> = None;
                let mut grid_policy: Option<(u64, bool, Vec<PathBuf>)> = None;
                let mut deleted_folder_entries: std::collections::HashMap<
                    PathBuf,
                    (PathBuf, Entry, usize),
                > = std::collections::HashMap::new();
                let mut pending = None;
                let mut jump: Option<(u64, i32, PreviewPhoto)> = None;
                loop {
                    let incoming = if jump.is_some() {
                        if let Some(command) = pending.take() {
                            Some(command)
                        } else {
                            match commands.try_recv() {
                                Ok(command) => Some(command),
                                Err(mpsc::TryRecvError::Empty) => None,
                                Err(mpsc::TryRecvError::Disconnected) => break,
                            }
                        }
                    } else {
                        pending.take().or_else(|| commands.recv().ok())
                    };
                    let Some((mut id, mut command)) = incoming else {
                        if let Some((jump_id, remaining, target)) = jump.take() {
                            if cancelled.load(Ordering::Relaxed) {
                                let result = session
                                    .view(&policy, repeat)
                                    .map(|mut v| {
                                        v.playback_warning = Some(tr("navigation-was-cancelled").into());
                                        v
                                    })
                                    .map_err(|e| e.to_string());
                                if results
                                    .send(Reply {
                                        id: jump_id,
                                        result,
                                    })
                                    .is_err()
                                {
                                    break;
                                }
                                ctx.request_repaint();
                                continue;
                            }
                            let step_result = match &mut session {
                                Session::Mixed(mix) => mix.step(remaining.signum() as i64, &policy),
                                _ => Err(anyhow::anyhow!(tr("the-slideshow-is-no-longer-active"))),
                            };
                            match step_result {
                                Ok(()) if remaining.unsigned_abs() > 1 => {
                                    jump = Some((jump_id, remaining - remaining.signum(), target));
                                }
                                Ok(()) => {
                                    let result=session.view(&policy, repeat).map(|mut view|{
                                    if view.path.as_ref()!=Some(&target.path) || view.root!=target.root || view.position!=target.position {view.playback_warning=Some(tr("the-playback-order-changed-during-navigation-showing-the").into());}
                                    view
                                }).map_err(|e|e.to_string());
                                    if results
                                        .send(Reply {
                                            id: jump_id,
                                            result,
                                        })
                                        .is_err()
                                    {
                                        break;
                                    }
                                    ctx.request_repaint();
                                }
                                Err(error) => {
                                    let result = session
                                        .view(&policy, repeat)
                                        .map(|mut view| {
                                            view.playback_warning =
                                                Some(trf("navigation-interrupted", &[("error", (error).to_string())]));
                                            view
                                        })
                                        .map_err(|e| e.to_string());
                                    if results
                                        .send(Reply {
                                            id: jump_id,
                                            result,
                                        })
                                        .is_err()
                                    {
                                        break;
                                    }
                                    ctx.request_repaint();
                                }
                            }
                            continue;
                        }
                        break;
                    };
                    if let Command::RelocateMaintenance { old, new, roots } = &command {
                        let permitted = allowed(&policy, old) && allowed(&policy, new);
                        let mut active_roots = match &session {
                            Session::Index { root, .. } if old.starts_with(root) => vec![root.clone()],
                            Session::Mixed(mixed) => mixed.active_roots().into_iter().filter(|root| old.starts_with(root)).collect(),
                            _ => vec![],
                        };
                        active_roots.retain(|root| permitted && allowed(&policy, root));
                        active_roots.sort();
                        active_roots.dedup();
                        let locks: Vec<_> = active_roots.iter().map(|root| coordinator.root_lock(root)).collect();
                        let mut guards: Vec<_> = locks.iter().map(|lock| lock.lock().expect("maintenance root")).collect();
                        let sequence = coordinator.append_relocate(old.clone(), new.clone());
                        let result = (|| -> anyhow::Result<bool> {
                            if permitted {
                                session.materialize_favorites(&policy)?;
                            }
                            let mut changed = false;
                            match &mut session {
                                Session::Folder { entries, pos, .. } if permitted => {
                                    let current = entries.get(*pos).map(|entry| if entry.path == *old { new.clone() } else { entry.path.clone() });
                                    if let Some(index) = entries.iter().position(|entry| entry.path == *old) {
                                        let entries = Arc::make_mut(entries);
                                        let entry = &mut entries[index];
                                        entry.path = new.clone();
                                        entry.name = new.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
                                        if let Some((sort, descending)) = folder_order { sort_entries(entries, sort, descending); }
                                        *pos = current.and_then(|path| entries.iter().position(|entry| entry.path == path)).unwrap_or(0);
                                        changed = true;
                                    }
                                }
                                Session::Index { root, db, pos } if active_roots.contains(root) => {
                                    let current = db.get(*pos)?;
                                    if db.position_of(old)?.is_some() {
                                        db.relocate(old, new)?;
                                        let selected = current.map(|path| if path == *old { new.clone() } else { path });
                                        *pos = selected.as_ref().map(|path| db.position_of(path)).transpose()?.flatten().unwrap_or(0);
                                        changed = true;
                                    }
                                }
                                Session::Mixed(mixed) if !active_roots.is_empty() && mixed.contains_catalog_path(old)? => {
                                    mixed.relocate(old, new, &policy)?;
                                    changed = true;
                                }
                                _ => {}
                            }
                            Ok(changed)
                        })();
                        if result.is_ok() { for guard in &mut guards { **guard = sequence; } }
                        drop(guards);
                        match result {
                            Ok(true) => {
                                session_version = session_version.wrapping_add(1);
                                actor_generation.fetch_add(1, Ordering::AcqRel);
                                grid = None;
                                grid_policy = None;
                                let _ = maintenance_refresh_tx.send(());
                                ctx.request_repaint();
                            }
                            Ok(false) => {}
                            Err(_) => {
                                session = Session::Empty;
                                grid = None;
                                grid_policy = None;
                                let _ = maintenance_warning_tx.send(());
                                let _ = maintenance_refresh_tx.send(());
                                ctx.request_repaint();
                            }
                        }
                        if !roots.is_empty() || !active_roots.is_empty() {
                                    let sender = maintenance_tx.get_or_insert_with(|| {
                                        let (tx, rx) = mpsc::channel::<PathBuf>();
                                        let coordinator = coordinator.clone();
                                        let policy = policy.clone();
                                        let warnings = maintenance_warning_tx.clone();
                                        let repaint = ctx.clone();
                                        maintenance_thread = Some(std::thread::Builder::new().name("catalog-delete-maintenance".into()).spawn(move || {
                                            while let Ok(requested) = rx.recv() {
                                                #[cfg(test)]
                                                {
                                                    let hook = {
                                                        let mut hook = MAINTENANCE_BLOCK_HOOK.lock().unwrap();
                                                        if hook.as_ref().is_some_and(|(path, _, _)| *path == requested) { hook.take() } else { None }
                                                    };
                                                    if let Some((_, entered, release)) = hook { let _ = entered.send(()); let _ = release.recv(); }
                                                }
                                                let result = (|| -> anyhow::Result<()> {
                                                    anyhow::ensure!(progress_allowed(&policy, &requested), tr("the-index-is-protected-or-unavailable"));
                                                    let root = requested.canonicalize()?;
                                                    anyhow::ensure!(progress_allowed(&policy, &root), tr("the-index-is-protected-or-unavailable"));
                                                    coordinator.reconcile(&root, &policy)
                                                })();
                                                if result.is_err() { let _ = warnings.send(()); repaint.request_repaint(); }
                                            }
                                        }).expect("catalog maintenance worker"));
                                        tx
                                    });
                            for requested in roots.iter().chain(active_roots.iter()) { let _ = sender.send(requested.clone()); }
                        }
                        continue;
                    }
                    if let Command::CommitMovedMaintenance { path, roots } = &command {
                        let mut active_roots = match &session {
                            Session::Index { root, .. } if path.starts_with(root) => vec![root.clone()],
                            Session::Mixed(mixed) => mixed.active_roots().into_iter().filter(|root| path.starts_with(root)).collect(),
                            _ => vec![],
                        };
                        active_roots.retain(|root| allowed(&policy, root) && allowed(&policy, path));
                        active_roots.sort();
                        active_roots.dedup();
                        let locks: Vec<_> = active_roots.iter().map(|root| coordinator.root_lock(root)).collect();
                        let mut guards: Vec<_> = locks.iter().map(|lock| lock.lock().expect("maintenance root")).collect();
                        coordinator.append(path.clone(), DeleteAction::Stage);
                        let sequence = coordinator.append(path.clone(), DeleteAction::Commit);
                        let result = (|| -> anyhow::Result<bool> {
                            session.materialize_favorites(&policy)?;
                            let mut changed = false;
                            match &mut session {
                                Session::Index { root, db, pos } if active_roots.contains(root) && allowed(&policy, root) => {
                                    let current = db.get(*pos)?;
                                    let removed = db.position_of(path)?;
                                    if let Some(index) = removed {
                                        let mut last = crate::slideshow::load_cursor(root);
                                        update_catalog_delete(db, root, path, DeleteAction::Stage, &mut last)?;
                                        update_catalog_delete(db, root, path, DeleteAction::Commit, &mut last)?;
                                        *pos = match current {
                                            Some(current) if current != *path => db.position_of(&current)?.unwrap_or(0),
                                            _ => removal_position(index, db.len(), 1, repeat.presentation),
                                        };
                                        if !db.is_empty() { save_cursor(root, *pos); }
                                        changed = true;
                                    } else {
                                        let mut last = crate::slideshow::load_cursor(root);
                                        update_catalog_delete(db, root, path, DeleteAction::Commit, &mut last)?;
                                    }
                                }
                                Session::Mixed(mixed) if !active_roots.is_empty() => {
                                    if mixed.contains_catalog_path(path)? {
                                        mixed.delete_catalogs(path, DeleteAction::Stage, &policy)?;
                                        changed = true;
                                    }
                                    mixed.delete_catalogs(path, DeleteAction::Commit, &policy)?;
                                }
                                Session::Folder { entries, pos, .. } => {
                                    if let Some(index) = entries.iter().position(|entry| entry.path == *path) {
                                        Arc::make_mut(entries).remove(index);
                                        if index < *pos { *pos -= 1; }
                                        else if index == *pos { *pos = removal_position(index as u64, entries.len() as u64, 1, repeat.folder) as usize; }
                                        changed = true;
                                    }
                                }
                                _ => {}
                            }
                            Ok(changed)
                        })();
                        if result.is_ok() {
                            for guard in &mut guards { **guard = sequence; }
                        }
                        drop(guards);
                        match result {
                            Ok(true) => {
                                session_version = session_version.wrapping_add(1);
                                actor_generation.fetch_add(1, Ordering::AcqRel);
                                grid = None;
                                grid_policy = None;
                                let _ = maintenance_refresh_tx.send(());
                                ctx.request_repaint();
                            }
                            Ok(false) => {}
                            Err(_) => {
                                session = Session::Empty;
                                grid = None;
                                grid_policy = None;
                                let _ = maintenance_warning_tx.send(());
                                let _ = maintenance_refresh_tx.send(());
                                ctx.request_repaint();
                            }
                        }
                        if !roots.is_empty() || !active_roots.is_empty() {
                                    let sender = maintenance_tx.get_or_insert_with(|| {
                                        let (tx, rx) = mpsc::channel::<PathBuf>();
                                        let coordinator = coordinator.clone();
                                        let policy = policy.clone();
                                        let warnings = maintenance_warning_tx.clone();
                                        let repaint = ctx.clone();
                                        maintenance_thread = Some(std::thread::Builder::new().name("catalog-delete-maintenance".into()).spawn(move || {
                                            while let Ok(requested) = rx.recv() {
                                                #[cfg(test)]
                                                {
                                                    let hook = {
                                                        let mut hook = MAINTENANCE_BLOCK_HOOK.lock().unwrap();
                                                        if hook.as_ref().is_some_and(|(path, _, _)| *path == requested) { hook.take() } else { None }
                                                    };
                                                    if let Some((_, entered, release)) = hook { let _ = entered.send(()); let _ = release.recv(); }
                                                }
                                                let result = (|| -> anyhow::Result<()> {
                                                    anyhow::ensure!(progress_allowed(&policy, &requested), tr("the-index-is-protected-or-unavailable"));
                                                    let root = requested.canonicalize()?;
                                                    anyhow::ensure!(progress_allowed(&policy, &root), tr("the-index-is-protected-or-unavailable"));
                                                    coordinator.reconcile(&root, &policy)
                                                })();
                                                if result.is_err() { let _ = warnings.send(()); repaint.request_repaint(); }
                                            }
                                        }).expect("catalog maintenance worker"));
                                        tx
                                    });
                            for requested in roots.iter().chain(active_roots.iter()) { let _ = sender.send(requested.clone()); }
                        }
                        continue;
                    }
                    if jump.is_some() {
                        match &command {
                            Command::PlaybackPreview { .. } => {
                                let _ = playback_preview_tx.send(PreviewReply {
                                    policy: policy.read().ok().map(|p|p.clone()),
                                    id,
                                    version: session_version,
                                    generation: actor_generation.load(Ordering::Acquire),
                                    complete: true,
                                    result: Err(tr("navigating").into()),
                                });
                                ctx.request_repaint();
                                continue;
                            }
                            Command::PlaybackGrid { start, origin, .. } => {
                                let _ = playback_grid_tx.send(PlaybackGridReply {
                                    id,
                                    version: session_version,
                                    start: *start,
                                    origin: *origin,
                                    known_end: 0,
                                    backward_limit: None,
                                    items: vec![],
                                    pending: false,
                                    truncated: false,
                                    complete: false,
                                    error: Some(tr("navigating").into()),
                                });
                                ctx.request_repaint();
                                continue;
                            }
                            _ => {}
                        }
                        if !matches!(
                            &command,
                            Command::ReadSourceProgress(..) | Command::PrepareSlideshowSource { .. }
                                | Command::GalleryFolderSnapshot { .. }
                        ) && let Some((jump_id, _, _)) = jump.take()
                        {
                            let result = session
                                .view(&policy, repeat)
                                .map(|mut view| {
                                    view.playback_warning = Some(tr("navigation-was-interrupted").into());
                                    view
                                })
                                .map_err(|e| e.to_string());
                            let _ = results.send(Reply {
                                id: jump_id,
                                result,
                            });
                        }
                    }
                    if matches!(&command, Command::Shutdown) { break; }
                    if matches!(&command, Command::PlaybackPreview { .. }) {
                        while let Ok((next_id, next)) = commands.try_recv() {
                            if matches!(&next, Command::PlaybackPreview { .. }) {
                                id = next_id;
                                command = next;
                            } else {
                                pending = Some((next_id, next));
                                break;
                            }
                        }
                    }
                    let folder_cancelled = || !requests.active(&requests.open, id);
                    let command = match command {
                        Command::GalleryGuarded(command, ack) => {
                            let _timing = matches!(&*command, Command::StageDeleteDirected { .. } | Command::CommitDelete(..))
                                .then(|| crate::support_log::delete_library_phase("delete_library_guard", id));
                            let opens_folder = matches!(&*command, Command::Open(..) | Command::OpenFolder { .. });
                            let released = ack.into_inner().is_ok_and(|ack| loop {
                                if opens_folder && folder_cancelled() {
                                    break false;
                                }
                                match ack.recv_timeout(std::time::Duration::from_millis(25)) {
                                    Ok(()) => break true,
                                    Err(mpsc::RecvTimeoutError::Disconnected) => break false,
                                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                                }
                            });
                            if !released {
                                if opens_folder && folder_cancelled() {
                                    continue;
                                }
                                let _ = results.send(Reply {
                                    id,
                                    result: Err(tr("could-not-release-the-gallery-index").into()),
                                });
                                ctx.request_repaint();
                                continue;
                            }
                            *command
                        }
                        command => command,
                    };
                    if let Command::PlaybackGrid { start, origin, count } = &command {
                        let start = *start;
                        let origin = *origin;
                        let count = *count;
                        let identity = policy.read().ok().map(|p| (p.epoch, p.unlocked, p.folders.clone()));
                        if identity != grid_policy {
                            grid = None;
                            grid_policy = identity;
                        }
                        let result = (|| -> anyhow::Result<_> {
                            let Session::Mixed(mix) = &session else {
                                anyhow::bail!(tr("the-weighted-slideshow-is-not-active"))
                            };
                            if grid.is_none() {
                                grid =
                                    Some(crate::slideshow::PlaybackGridPlanner::new(mix, &policy)?);
                            }
                            grid.as_mut().unwrap().window(mix, start as i64-origin as i64, count, &policy)
                        })();
                        let reply = match result {
                            Ok(page) => PlaybackGridReply {
                                id,
                                version: session_version,
                                start,
                                origin,
                                known_end: page.known_end,
                                backward_limit: page.backward_limit,
                                items: page.items,
                                pending: page.pending,
                                truncated: page.truncated,
                                complete: page.complete,
                                error: None,
                            },
                            Err(e) => PlaybackGridReply {
                                id,
                                version: session_version,
                                start,
                                origin,
                                known_end: 0,
                                backward_limit: None,
                                items: vec![],
                                pending: false,
                                truncated: false,
                                complete: true,
                                error: Some(e.to_string()),
                            },
                        };
                        if playback_grid_tx.send(reply).is_err() {
                            break;
                        }
                        ctx.request_repaint();
                        continue;
                    }
                    if let Command::PlaybackPreview { before, after } = &command {
                        let source = match &session {
                            Session::Mixed(mixed) => Some(PreviewSource::Mixed(mixed.preview_snapshot())),
                            Session::Index { root, db, pos } => Some(PreviewSource::Index { root: root.clone(), db: db.path().to_path_buf(), pos: *pos }),
                            _ => None,
                        };
                        let generation = actor_generation.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
                        if let Some(source) = source {
                            let pending = pending_preview.get_or_insert_with(|| start_preview_worker(ctx.clone(), policy.clone(), playback_preview_tx.clone(), actor_generation.clone()));
                            let (lock, ready) = &**pending;
                            if let Ok(mut slot) = lock.lock() {
                                *slot = Some(PreviewJob { source, id, version: session_version, generation, before: *before, after: *after, repeat });
                                ready.notify_one();
                            }
                        } else {
                            let expected = policy.read().ok().map(|p|p.clone());
                            let result = session.playback_preview(*before, *after, &policy, repeat).map_err(|e| e.to_string());
                            let checked_policy = expected.filter(|expected|policy.read().is_ok_and(|current|crate::privacy::same_policy(expected, &current)));
                            let _ = playback_preview_tx.send(PreviewReply { policy: checked_policy, id, version: session_version, generation, complete: true, result });
                            ctx.request_repaint();
                        }
                        continue;
                    }
                    if let Command::GalleryFolderSnapshot {
                        path,
                        root: requested_root,
                        recursive,
                        sort,
                        descending,
                    } = &command
                    {
                        if !requests.active(&requests.preview, id) {
                            continue;
                        }
                        let requested = requested_root.clone().or_else(|| path.as_ref().and_then(|p| p.parent()).map(Path::to_owned));
                        // Compare canonical paths on the scanner thread. A cheap shared
                        // snapshot lets aliases reuse the session without blocking Step.
                        let cached = match &session {
                            Session::Folder { root, entries, .. } if !root.as_os_str().is_empty() =>
                                Some((root.clone(), entries.clone())),
                            _ => None,
                        };
                        // A gallery listing must never make Step wait behind a filesystem walk.
                        let sender = gallery_scanner.get_or_insert_with(|| {
                            start_gallery_folder_worker(scanner.clone(), requests.clone(), gallery_folder_tx.clone())
                        });
                        let _ = sender.send(GalleryFolderJob {
                            id,
                            requested,
                            order: FolderOrder { recursive: *recursive, sort: *sort, descending: *descending },
                            cached,
                        });
                        continue;
                    }
                    if let Command::PrepareSlideshowSource { root, exif, completed } = &command {
                        let result = (|| -> anyhow::Result<SourceProgress> {
                            let original = root.clone();
                            anyhow::ensure!(allowed(&policy, root), tr("the-folder-is-locked-or-unavailable"));
                            let root = root.canonicalize()?;
                            anyhow::ensure!(allowed(&policy, &root), tr("the-folder-is-locked-or-unavailable"));
                            coordinator.reconcile(&root, &policy)?;
                            if !crate::catalog::has_index(root.as_ref()) {
                                cancelled.store(false, Ordering::Relaxed);
                                build_slideshow_catalog(&root, *exif)?;
                            }
                            anyhow::ensure!(allowed(&policy, &root), tr("the-folder-is-locked-or-unavailable"));
                            let total = Catalog::open(&root)?.len();
                            Ok(SourceProgress::new(original, Some(total), crate::slideshow::load_cursor(&root)))
                        })().map_err(|error| error.to_string());
                        let _ = completed.send(result);
                        ctx.request_repaint();
                        continue;
                    }
                    if let Command::ReadSourceProgress(roots) = &command {
                        let active = match &session {
                            Session::Mixed(mixed) => mixed.source_progress_snapshot(),
                            _ => vec![],
                        };
                        if roots.is_empty() {
                            if let Some(reader) = &progress_reader { reader.submit(id, roots, &active); }
                            let _ = source_progress_tx.send((id, vec![]));
                        } else {
                            progress_reader.get_or_insert_with(|| ProgressReader::new(ctx.clone(), policy.clone(), source_progress_tx.clone())).submit(id, roots, &active);
                        }
                        continue;
                    }
                    if let Command::StepPlaybackGrid {
                        version,
                        current,
                        target,
                    } = &command
                    {
                        let valid = (|| -> anyhow::Result<()> {
                            anyhow::ensure!(*version == session_version, tr("the-preview-is-out-of-date"));
                            anyhow::ensure!(target.offset != 0, tr("invalid-destination-position"));
                            let check = session.playback_preview(0, 0, &policy, repeat)?;
                            let actual = &check.photos[check.current_index];
                            anyhow::ensure!(
                                actual.path == current.path
                                    && actual.root == current.root
                                    && actual.position == current.position,
                                tr("the-current-photo-has-changed")
                            );
                            anyhow::ensure!(
                                grid.as_ref().is_some_and(|g| g.contains(target)),
                                tr("the-destination-is-no-longer-in-the-loaded")
                            );
                            anyhow::ensure!(
                                allowed(&policy, &target.root)
                                    && allowed(&policy, &target.path)
                                    && target.path.is_file(),
                                tr("the-destination-photo-is-unavailable")
                            );
                            Ok(())
                        })();
                        if let Err(error) = valid {
                            let _ = results.send(Reply {
                                id,
                                result: Err(error.to_string()),
                            });
                            ctx.request_repaint();
                            continue;
                        }
                        let target = target.clone();
                        cancelled.store(false, Ordering::Relaxed);
                        session_version = session_version.wrapping_add(1);
                        actor_generation.fetch_add(1, Ordering::AcqRel);
                        grid = None;
                        jump = Some((id, target.offset, target));
                        continue;
                    }
                    let command = if let Command::StepPreview {
                        version,
                        current,
                        target,
                    } = command
                    {
                        let valid = (|| -> anyhow::Result<i64> {
                            anyhow::ensure!(version == session_version, tr("the-preview-is-out-of-date"));
                            let offset = target.offset as i64;
                            anyhow::ensure!(
                                (-127..=127).contains(&offset),
                                tr("invalid-preview-offset")
                            );
                            let check = session.playback_preview(
                                (-offset).max(0) as usize,
                                offset.max(0) as usize,
                                &policy,
                                repeat,
                            )?;
                            let actual = &check.photos[check.current_index];
                            anyhow::ensure!(
                                actual.path == current.path
                                    && actual.root == current.root
                                    && actual.position == current.position,
                                tr("the-current-photo-has-changed")
                            );
                            anyhow::ensure!(
                                check.photos.iter().any(|p| p.offset == target.offset
                                    && p.path == target.path
                                    && p.root == target.root
                                    && p.position == target.position),
                                tr("the-preview-target-changed")
                            );
                            Ok(offset)
                        })();
                        match valid {
                            Ok(delta) => {
                                session_version = session_version.wrapping_add(1);
                                actor_generation.fetch_add(1, Ordering::AcqRel);
                                grid = None;
                                let result = session
                                    .advance_preview(delta, &policy, repeat)
                                    .and_then(|_| session.view(&policy, repeat))
                                    .map_err(|error| error.to_string());
                                if results.send(Reply { id, result }).is_err() {
                                    break;
                                }
                                ctx.request_repaint();
                                continue;
                            }
                            Err(error) => {
                                let _ = results.send(Reply {
                                    id,
                                    result: Err(error.to_string()),
                                });
                                ctx.request_repaint();
                                continue;
                            }
                        }
                    } else {
                        command
                    };
                    session_version = session_version.wrapping_add(1);
                    actor_generation.fetch_add(1, Ordering::AcqRel);
                    grid = None;
                    let direction = match &command {
                        Command::Step(d) | Command::StageDeleteDirected { direction: d, .. }
                        | Command::RemoveMoved { direction: d, .. } if *d < 0 => -1,
                        _ => 1,
                    };
                    let directed = matches!(&command, Command::StageDeleteDirected { .. } | Command::RemoveMoved { .. });
                    let gallery_target = match &command {
                        Command::GalleryMix { target, .. } => Some(target.clone()),
                        _ => None,
                    };
                    let gallery_mix = gallery_target.is_some();
                    let fresh_mix = matches!(&command, Command::Mix { fresh: true, .. });
                    let command_kind = match &command {
                        Command::StageDelete(..) => 0,
                        Command::StageDeleteDirected { .. } => 0,
                        Command::RemoveMoved { .. } => 5,
                        Command::UndoDelete(..) => 1,
                        Command::UndoDeleteKeepingSelection(..) => 4,
                        Command::CommitDelete(..) => 2,
                        _ => 3,
                    };
                    let delete_timing = matches!(&command, Command::StageDeleteDirected { .. } | Command::CommitDelete(..))
                        .then(|| crate::support_log::delete_library_phase("delete_library_select", id));
                    let result = (|| -> anyhow::Result<View> {
                        if matches!(&command,
                            Command::StageDelete(..) | Command::StageDeleteDirected { .. }
                            | Command::RemoveMoved { .. } | Command::UndoDelete(..)
                            | Command::UndoDeleteKeepingSelection(..) | Command::CommitDelete(..)
                            | Command::Sort(..) | Command::Star(_, false) | Command::Relocate(..))
                        {
                            session.materialize_favorites(&policy)?;
                        }
                        match command {
                            Command::StageDelete(path, roots)
                            | Command::StageDeleteDirected { path, roots, .. }
                            | Command::RemoveMoved { path, roots, .. }
                            | Command::UndoDelete(path, roots)
                            | Command::UndoDeleteKeepingSelection(path, roots)
                            | Command::CommitDelete(path, roots) => {
                                let action = match &command_kind {
                                    0 | 5 => DeleteAction::Stage,
                                    1 | 4 => DeleteAction::Undo,
                                    _ => DeleteAction::Commit,
                                };
                                anyhow::ensure!(
                                    allowed(&policy, &path),
                                    tr("the-file-is-locked-or-unavailable")
                                );
                                let mut active_roots = match &session {
                                    Session::Index { root, .. } => vec![root.clone()],
                                    Session::Mixed(mixed) => mixed.active_roots(),
                                    _ => vec![],
                                };
                                active_roots.retain(|root| path.starts_with(root));
                                active_roots.sort();
                                active_roots.dedup();
                                let locks: Vec<_> = active_roots.iter().map(|root| coordinator.root_lock(root)).collect();
                                let mut guards: Vec<_> = locks.iter().map(|lock| lock.lock().expect("maintenance root")).collect();
                                let sequence = coordinator.append(path.clone(), action);
                                let sequence = if command_kind == 5 { coordinator.append(path.clone(), DeleteAction::Commit) } else { sequence };
                                if !roots.is_empty() || !active_roots.is_empty() {
                                    let sender = maintenance_tx.get_or_insert_with(|| {
                                        let (tx, rx) = mpsc::channel::<PathBuf>();
                                        let coordinator = coordinator.clone();
                                        let policy = policy.clone();
                                        let warnings = maintenance_warning_tx.clone();
                                        let repaint = ctx.clone();
                                        maintenance_thread = Some(std::thread::Builder::new().name("catalog-delete-maintenance".into()).spawn(move || {
                                            while let Ok(requested) = rx.recv() {
                                                #[cfg(test)]
                                                {
                                                    let hook = {
                                                        let mut hook = MAINTENANCE_BLOCK_HOOK.lock().unwrap();
                                                        if hook.as_ref().is_some_and(|(path, _, _)| *path == requested) { hook.take() } else { None }
                                                    };
                                                    if let Some((_, entered, release)) = hook { let _ = entered.send(()); let _ = release.recv(); }
                                                }
                                                let result = (|| -> anyhow::Result<()> {
                                                    anyhow::ensure!(progress_allowed(&policy, &requested), tr("the-index-is-protected-or-unavailable"));
                                                    let root = requested.canonicalize()?;
                                                    anyhow::ensure!(progress_allowed(&policy, &root), tr("the-index-is-protected-or-unavailable"));
                                                    coordinator.reconcile(&root, &policy)
                                                })();
                                                if result.is_err() { let _ = warnings.send(()); repaint.request_repaint(); }
                                            }
                                        }).expect("catalog maintenance worker"));
                                        tx
                                    });
                                    for requested in roots.into_iter().chain(active_roots.iter().cloned()) { let _ = sender.send(requested); }
                                }
                                let mut handled = Vec::new();
                                match &mut session {
                                    Session::Mixed(mixed) => {
                                        if directed && mixed.current_path_is(&path) {
                                            let _ = mixed.step(direction, &policy);
                                            if mixed.current_path_is(&path) { let _ = mixed.step(-direction, &policy); }
                                        }
                                        let current = if command_kind == 4 { mixed.view(&policy).ok().and_then(|view| view.path.map(|path| (view.root, path))) } else { None };
                                        handled = mixed.delete_catalogs(&path, action, &policy)?;
                                        if command_kind == 5 { mixed.delete_catalogs(&path, DeleteAction::Commit, &policy)?; }
                                        if let Some((root, current)) = current { mixed.jump_source(&root, 0, Some(&current), &policy)?; }
                                    }
                                    Session::Index { root, db, pos }
                                        if path.starts_with(&*root) && allowed(&policy, root) =>
                                    {
                                        let was_current = db.get(*pos)?.as_ref() == Some(&path);
                                        let current = db.get(*pos)?;
                                        let mut last = crate::slideshow::load_cursor(root);
                                        update_catalog_delete(db, root, &path, action, &mut last)?;
                                        if command_kind == 5 { update_catalog_delete(db, root, &path, DeleteAction::Commit, &mut last)?; }
                                        #[cfg(test)]
                                        {
                                            let mut hook = ACTIVE_DELETE_FAIL_ONCE.lock().unwrap();
                                            if hook.as_ref() == Some(root) { hook.take(); anyhow::bail!("injected active cursor failure"); }
                                        }
                                        if matches!(action, DeleteAction::Undo) {
                                            let selected = if command_kind == 4 { current.as_ref() } else { Some(&path) };
                                            if let Some(selected) = selected && let Some(position) = db.position_of(selected)? { *pos = position; }
                                        } else if matches!(action, DeleteAction::Stage) {
                                            if was_current {
                                                *pos = if directed { removal_position(*pos, db.len(), direction, repeat.presentation) } else { (*pos).min(db.len().saturating_sub(1)) };
                                                if !db.is_empty() {
                                                    save_cursor(root, *pos);
                                                }
                                            } else if let Some(p) = current {
                                                *pos = db.position_of(&p)?.unwrap_or(0);
                                            }
                                        }
                                        handled.push(root.clone());
                                    }
                                    Session::Folder { root, entries, pos } => match action {
                                        DeleteAction::Stage => {
                                            if let Some(i) =
                                                entries.iter().position(|e| e.path == path)
                                            {
                                                let entry = Arc::make_mut(entries).remove(i);
                                                if command_kind != 5 {
                                                    deleted_folder_entries.insert(path.clone(), (root.clone(), entry, i));
                                                }
                                                if i < *pos {
                                                    *pos -= 1;
                                                } else if directed && i == *pos {
                                                    *pos = removal_position(i as u64, entries.len() as u64, direction, repeat.folder) as usize;
                                                }
                                                *pos = (*pos).min(entries.len().saturating_sub(1));
                                            }
                                        }
                                        DeleteAction::Undo => {
                                            if let Some((saved_root, entry, i)) =
                                                deleted_folder_entries.get(&path).cloned()
                                                && crate::settings::same_folder(root, &saved_root)
                                            {
                                                let i = i.min(entries.len());
                                                let current = entries.get(*pos).map(|e| e.path.clone());
                                                Arc::make_mut(entries).insert(i, entry);
                                                *pos = if command_kind == 4 { current.and_then(|p| entries.iter().position(|e| e.path == p)).unwrap_or(i) } else { i };
                                            }
                                            deleted_folder_entries.remove(&path);
                                        }
                                        DeleteAction::Commit => {
                                            deleted_folder_entries.remove(&path);
                                        }
                                    },
                                    _ => {}
                                }
                                for (root, guard) in active_roots.iter().zip(guards.iter_mut()) {
                                    if handled.iter().any(|done| crate::settings::same_folder(done, root)) { **guard = sequence; }
                                }
                                drop(guards);

                            }
                            Command::RefreshCurrent => {},
                            Command::ReadSourceProgress(_) => unreachable!(),
                            Command::PrepareSlideshowSource { .. } => unreachable!(),
                            Command::ResetSource(requested) => {
                                anyhow::ensure!(
                                    allowed(&policy, &requested),
                                    tr("the-folder-is-locked-or-unavailable")
                                );
                                let root = requested.canonicalize()?;
                                anyhow::ensure!(
                                    allowed(&policy, &root),
                                    tr("the-folder-is-locked-or-unavailable")
                                );
                                coordinator.reconcile(&root, &policy)?;
                                let handled = match &mut session {
                                    Session::Mixed(mixed) => mixed.reset_source(&root, &policy)?,
                                    Session::Index {
                                        root: active,
                                        db,
                                        pos,
                                    } if crate::settings::same_folder(active, &root) => {
                                        crate::slideshow::clear_cursor(active)?;
                                        *pos = 0;
                                        for i in 0..db.len() {
                                            if db.get(i)?.is_some_and(|p| {
                                                allowed(&policy, &p) && p.is_file()
                                            }) {
                                                *pos = i;
                                                crate::slideshow::save_cursor(active, i)?;
                                                break;
                                            }
                                        }
                                        true
                                    }
                                    _ => false,
                                };
                                if !handled {
                                    crate::slideshow::clear_cursor(&root)?;
                                }
                            }
                            Command::Clear => session = Session::Empty,
                            Command::RepeatPolicy { folder, presentation } => {
                                repeat = RepeatPolicy { folder, presentation };
                                if let Session::Mixed(mixed) = &mut session { mixed.set_repeat(presentation); }
                            },
                            Command::Shutdown => unreachable!("shutdown handled by actor loop"),
                            Command::OpenFolder {root,current,recursive,sort,descending} => {
                                anyhow::ensure!(!folder_cancelled(), tr("cancelled"));
                                let root = root.canonicalize()?;
                                let current = current.map(|path| path.canonicalize().unwrap_or(path));
                                let (entries, sort) = scanner.scan(&root, FolderOrder { recursive, sort, descending }, &folder_cancelled)?;
                                anyhow::ensure!(!folder_cancelled(), tr("cancelled"));
                                let pos=current.as_ref().and_then(|p|entries.iter().position(|e|e.path==*p)).unwrap_or(0);
                                folder_order = Some((sort, descending));
                                session=Session::Folder{root,entries: Arc::new(entries),pos};
                            }
                            Command::Open(requested, sort, desc, recursive) => {
                                anyhow::ensure!(!folder_cancelled(), tr("cancelled"));
                                let path = requested.canonicalize()?;
                                anyhow::ensure!(
                                    crate::privacy::allows_resolved_worker(&policy, &requested, &path),
                                    tr("the-folder-is-locked-or-unavailable")
                                );
                                let root = if path.is_dir() {
                                    path.clone()
                                } else {
                                    path.parent().unwrap_or(Path::new(".")).to_owned()
                                };
                                let (entries, sort) = scanner.scan(&root, FolderOrder { recursive, sort, descending: desc }, &folder_cancelled)?;
                                anyhow::ensure!(!folder_cancelled(), tr("cancelled"));
                                let pos = if path == root {
                                    0
                                } else {
                                    entries.iter().position(|e| e.path == path)
                                        .ok_or_else(|| anyhow::anyhow!(tr("the-item-is-no-longer-in-the-folder")))?
                                };
                                folder_order = Some((sort, desc));
                                session = Session::Folder { root, entries: Arc::new(entries), pos };
                            }
                            Command::Favorites(paths) => {
                                folder_order = None;
                                let cached = crate::favorites_metadata::snapshot(&paths, &policy);
                                let entries = paths.into_iter().map(|path| {
                                    let meta = cached.get(&path).cloned().unwrap_or_default();
                                    Entry {
                                        name: path.file_name().unwrap_or_default().to_string_lossy().to_lowercase(),
                                        modified: meta.modified,
                                        created: meta.created,
                                        exif: None,
                                        size: meta.size,
                                        path,
                                    }
                                }).collect();
                                session = Session::Folder { root: PathBuf::new(), entries: Arc::new(entries), pos: 0 };
                            }
                            Command::FavoritesAt(paths, target, all_favorites) => {
                                folder_order = None;
                                let target = Some(target);
                                let cached = crate::favorites_metadata::snapshot(&all_favorites, &policy);
                                let entries: Vec<Entry> = paths.into_iter().map(|path| {
                                    let meta = cached.get(&path).cloned().unwrap_or_default();
                                    Entry {
                                        name: path.file_name().unwrap_or_default().to_string_lossy().to_lowercase(),
                                        modified: meta.modified,
                                        created: meta.created,
                                        exif: None,
                                        size: meta.size,
                                        path,
                                    }
                                }).collect();
                                let pos = target.as_ref().and_then(|p| entries.iter().position(|e: &Entry| &e.path == p)).ok_or_else(|| anyhow::anyhow!(tr("the-item-is-no-longer-in-favorites")))?;
                                anyhow::ensure!(allowed(&policy, target.as_ref().unwrap()) && target.as_ref().unwrap().is_file(), tr("the-item-is-locked-or-unavailable"));
                                session = Session::Folder { root: PathBuf::new(), entries: Arc::new(entries), pos };
                            }
                            Command::FavoritesInOrder(query, target) => {
                                folder_order = None;
                                anyhow::ensure!(query.permitted(&policy), tr("privacy-policy-unavailable"));
                                let reader = crate::photo_favorites::Reader::open(&query)?;
                                let pos = if let Some(target) = &target {
                                    anyhow::ensure!(allowed(&policy, target) && target.is_file(), tr("the-item-is-locked-or-unavailable"));
                                    reader.position(target)?.ok_or_else(|| anyhow::anyhow!(tr("the-item-is-no-longer-in-favorites")))?
                                } else {
                                    0
                                };
                                anyhow::ensure!(query.permitted(&policy), tr("privacy-policy-unavailable"));
                                session = Session::OrderedFavorites { reader, pos };
                            }
                            Command::Catalog {
                                root,
                                scan,
                                exif,
                                order,
                                descending,
                                favorites,
                            } => {
                                anyhow::ensure!(
                                    allowed(&policy, &root),
                                    tr("the-folder-is-locked-or-unavailable")
                                );
                                let root = root.canonicalize()?;
                                coordinator.reconcile(&root, &policy)?;
                                let resume = if scan && crate::catalog::has_index(root.as_ref()) {
                                    Catalog::open(&root)
                                        .ok()
                                        .and_then(|db| db.get(load_cursor(&root)).ok().flatten())
                                } else {
                                    None
                                };
                                session = Session::Empty;
                                cancelled.store(false, Ordering::Relaxed);
                                scanner.progress.store(0, Ordering::Relaxed);
                                if scan || !crate::catalog::has_index(root.as_ref()) {
                                    build_slideshow_catalog(&root, exif || order == SlideshowOrder::Exif)?;
                                }
                                let mut db = Catalog::open(&root)?;
                                db.set_favorites(&favorites)?;
                                if let Some(path) = resume.as_ref()
                                    && let Some(position) = db.position_of(path)?
                                {
                                    save_cursor(&root, position);
                                }
                                crate::slideshow::configure_order(
                                    &mut db, &root, order, descending, false,
                                )?;
                                let pos = load_cursor(&root).min(db.len().saturating_sub(1));
                                save_cursor(&root, pos);
                                session = Session::Index { root, db, pos };
                            }
                            Command::Mix {
                                fresh: _,
                                mut sources,
                                exif,
                                favorites,
                            }
                            | Command::GalleryMix {
                                mut sources,
                                exif,
                                favorites,
                                target: _,
                            } => {
                                for source in &sources {
                                    if source.enabled && source.weight > 0 && allowed(&policy, &source.root)
                                        && let Ok(root) = source.root.canonicalize() && allowed(&policy, &root) {
                                            coordinator.reconcile(&root, &policy)?;
                                        }
                                }
                                if gallery_mix {
                                    sources.retain(|s| {
                                        allowed(&policy, &s.root) && Catalog::open(&s.root).is_ok()
                                    });
                                    anyhow::ensure!(
                                        !sources.is_empty(),
                                        tr("no-slideshow-index-is-available")
                                    );
                                }
                                if sources.is_empty() {
                                    session = Session::Empty;
                                    return session.view(&policy, repeat);
                                }
                                cancelled.store(false, Ordering::Relaxed);
                                scanner.progress.store(0, Ordering::Relaxed);
                                if let Session::Mixed(mixed) = &mut session && !fresh_mix {
                                    mixed.update_with_catalog_builder(
                                        sources, exif, &favorites, &policy, &cancelled, build_slideshow_catalog,
                                    )?;
                                } else {
                                    session = Session::Mixed(MixedSlideshow::open_with_catalog_builder(
                                        sources, exif, &favorites, &policy, &cancelled, repeat.presentation, build_slideshow_catalog,
                                    )?);
                                }
                                if let Some((path, root, position)) = gallery_target {
                                    let Session::Mixed(mixed) = &mut session else {
                                        anyhow::bail!(tr("the-slideshow-is-unavailable"))
                                    };
                                    mixed.jump_source(&root, position, Some(&path), &policy)?;
                                }
                            }
                            Command::SourceOrder {
                                root,
                                order,
                                descending,
                                reshuffle,
                                exif,
                                favorites,
                            } => {
                                let root = root.canonicalize()?;
                                anyhow::ensure!(
                                    allowed(&policy, &root),
                                    tr("the-folder-is-locked-or-unavailable")
                                );
                                coordinator.reconcile(&root, &policy)?;
                                let handled = match &mut session {
                                    Session::Mixed(mixed) => mixed.configure_source(
                                        &root, order, descending, reshuffle, &policy,
                                    )?,
                                    Session::Index {
                                        db,
                                        pos,
                                        root: active,
                                    } if *active == root => {
                                        let current = db.get(*pos)?;
                                        let changed = crate::slideshow::configure_order(
                                            db, &root, order, descending, reshuffle,
                                        )?;
                                        if changed {
                                            *pos = if reshuffle {
                                                0
                                            } else {
                                                current
                                                    .as_ref()
                                                    .and_then(|p| db.position_of(p).ok().flatten())
                                                    .unwrap_or(0)
                                            };
                                            save_cursor(&root, *pos);
                                        }
                                        true
                                    }
                                    _ => false,
                                };
                                if !handled
                                    && (crate::catalog::has_index(root.as_ref()) || reshuffle)
                                {
                                    cancelled.store(false, Ordering::Relaxed);
                                    if !crate::catalog::has_index(root.as_ref()) {
                                        build_slideshow_catalog(&root, exif || order == SlideshowOrder::Exif)?;
                                    }
                                    let mut db = Catalog::open(&root)?;
                                    db.set_favorites(&favorites)?;
                                    crate::slideshow::configure_order(
                                        &mut db, &root, order, descending, reshuffle,
                                    )?;
                                }
                            }
                            Command::Step(delta) => match &mut session {
                                Session::OrderedFavorites { reader, pos } => {
                                    *pos = step_position(*pos, delta, reader.total, repeat.folder);
                                }
                                Session::Folder { entries, pos, .. } => {
                                    if !entries.is_empty() {
                                        *pos = step_position(*pos as u64, delta, entries.len() as u64, repeat.folder) as usize;
                                    }
                                }
                                Session::Index { db, pos, root } if !db.is_empty() => {
                                    *pos = step_position(*pos, delta, db.len(), repeat.presentation);
                                    save_cursor(root, *pos);
                                }
                                Session::Mixed(mixed) => mixed.step(delta, &policy)?,
                                _ => {}
                            },
                            Command::Jump(value) => match &mut session {
                                Session::OrderedFavorites { reader, pos } => {
                                    *pos = value.min(reader.total.saturating_sub(1));
                                }
                                Session::Folder { entries, pos, .. } => {
                                    *pos = (value as usize).min(entries.len().saturating_sub(1))
                                }
                                Session::Index { db, pos, root } => {
                                    *pos = value.min(db.len().saturating_sub(1));
                                    save_cursor(root, *pos);
                                }
                                Session::Mixed(mixed) => mixed.jump(value, &policy)?,
                                _ => {}
                            },
                            Command::GalleryJump {
                                path,
                                root,
                                position,
                            } => {
                                anyhow::ensure!(
                                    allowed(&policy, &path) && path.is_file(),
                                    tr("the-item-is-locked-or-unavailable")
                                );
                                match &mut session {
                                    Session::OrderedFavorites { reader, pos } => {
                                        *pos = reader.position(&path)?.ok_or_else(|| anyhow::anyhow!(tr("the-item-is-no-longer-in-favorites")))?;
                                    }
                                    Session::Folder { entries, pos, .. } => {
                                        *pos =
                                            entries.iter().position(|e| e.path == path).ok_or_else(
                                                || anyhow::anyhow!(tr("the-item-is-no-longer-in-the-folder")),
                                            )?
                                    }
                                    Session::Index { db, pos, root } => {
                                        *pos = db.position_of(&path)?.ok_or_else(|| {
                                            anyhow::anyhow!(tr("the-item-is-no-longer-in-the-index"))
                                        })?;
                                        save_cursor(root, *pos);
                                    }
                                    Session::Mixed(mixed) => {
                                        if let Some(root) = root {
                                            mixed.jump_source(
                                                &root,
                                                position,
                                                Some(&path),
                                                &policy,
                                            )?;
                                        } else {
                                            mixed.jump_path(&path, &policy)?;
                                        }
                                    }
                                    Session::Empty => {
                                        anyhow::bail!(tr("open-a-folder-or-slideshow-first"))
                                    }
                                }
                            }
                            Command::PlaybackPreview { .. }
                            | Command::PlaybackGrid { .. }
                            | Command::StepPlaybackGrid { .. }
                            | Command::StepPreview { .. } => {
                                unreachable!("handled before navigation")
                            }
                            Command::GalleryGuarded(..) | Command::CommitMovedMaintenance { .. } | Command::RelocateMaintenance { .. } => {
                                unreachable!("handled before navigation")
                            }
                            Command::GalleryFolderSnapshot { .. } => {
                                unreachable!("handled before navigation")
                            }
                            Command::Sort(sort, desc) => match &mut session {
                                Session::Folder { entries, pos, .. } => {
                                    cancelled.store(false, Ordering::Relaxed);
                                    let entries = Arc::make_mut(entries);
                                    if sort != Sort::Exif || scanner.fill_exif(entries, &|| cancelled.load(Ordering::Relaxed)) {
                                        folder_order = Some((sort, desc));
                                        let current = entries.get(*pos).map(|e| e.path.clone());
                                        sort_entries(entries, sort, desc);
                                        *pos = current
                                            .and_then(|p| entries.iter().position(|e| e.path == p))
                                            .unwrap_or(0);
                                    }
                                }
                                Session::Index { db, pos, root } => {
                                    if sort == Sort::Shuffle {
                                        crate::slideshow::configure_order(
                                            db, root, SlideshowOrder::Random, desc, false,
                                        )?;
                                        *pos = load_cursor(root).min(db.len().saturating_sub(1));
                                    } else {
                                        db.reorder(sort.order(), desc)?;
                                        *pos = 0;
                                        save_cursor(root, 0);
                                    }
                                }
                                Session::Mixed(mixed) => {
                                    mixed.reorder(sort.order(), desc, &policy)?
                                }
                                _ => {}
                            },
                            Command::Star(path, value) => {
                                if allowed(&policy, &path) {
                                    match &mut session {
                                        Session::Folder { root, entries, pos } if root.as_os_str().is_empty() && !value => {
                                            if let Some(index) = entries.iter().position(|entry| entry.path == path) {
                                                Arc::make_mut(entries).remove(index);
                                                if index < *pos { *pos -= 1; }
                                                else if index == *pos { *pos = index.min(entries.len().saturating_sub(1)); }
                                            }
                                        }
                                        Session::Index { db, .. } => {
                                            db.set_favorite(&path, value)?
                                        }
                                        Session::Mixed(mixed) => mixed.star(&path, value)?,
                                        _ => {}
                                    }
                                }
                            }
                            Command::Relocate(old, new) => match &mut session {
                                Session::Folder { entries, pos, .. } => {
                                    let current = entries.get(*pos).map(|entry| {
                                        if entry.path == old { new.clone() } else { entry.path.clone() }
                                    });
                                    if let Some(index) = entries.iter().position(|entry| entry.path == old) {
                                        let entries = Arc::make_mut(entries);
                                        let entry = &mut entries[index];
                                        entry.path = new.clone();
                                        entry.name = new.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
                                        if let Some((sort, descending)) = folder_order {
                                            sort_entries(entries, sort, descending);
                                        }
                                        *pos = current.and_then(|path| entries.iter().position(|entry| entry.path == path)).unwrap_or(0);
                                    }
                                }
                                Session::Index { db, pos, root } => {
                                    db.relocate(&old, &new)?;
                                    *pos = (*pos).min(db.len().saturating_sub(1));
                                    save_cursor(root, *pos);
                                }
                                Session::Mixed(mixed) => mixed.relocate(&old, &new, &policy)?,
                                _ => {}
                            },
                        }
                        session.skip_locked(&policy, direction, repeat)?;
                        session.view(&policy, repeat)
                    })()
                    .map_err(|e| e.to_string());
                    drop(delete_timing);
                    if result.is_err() && command_kind != 3 {
                        // Catalog mutation can partially succeed before cursor I/O fails;
                        // discard cached session counts rather than navigate stale rows.
                        session = Session::Empty;
                        grid = None;
                    }
                    if results.send(Reply { id, result }).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
                drop(maintenance_tx);
                if let Some(thread) = maintenance_thread { let _ = thread.join(); }
            })
            .expect("library worker");
        Self {
            tx,
            rx,
            maintenance_warning_rx,
            maintenance_refresh_rx,
            source_progress_rx,
            playback_preview_rx,
            preview_generation,
            playback_grid_rx,
            gallery_folder_rx,
            progress,
            folder_exif_requested,
            reading_folder_exif,
            scanning_slideshow,
            cancel,
            folder_requests,
            thread: Some(thread),
        }
    }
    pub(crate) fn track_folder_request(&self, id: u64) {
        self.folder_requests.open.store(id, Ordering::Release);
    }

    pub(crate) fn track_gallery_request(&self, id: u64) {
        self.folder_requests.preview.store(id, Ordering::Release);
    }

    pub(crate) fn cancel_gallery_request(&self) {
        self.track_gallery_request(u64::MAX);
    }

    pub(crate) fn slideshow_scan_running(&self) -> bool {
        self.scanning_slideshow.load(Ordering::Acquire) && !self.cancel.load(Ordering::Acquire)
    }

    pub(crate) fn cancel_slideshow_scan(&self) {
        if self.slideshow_scan_running() {
            self.cancel.store(true, Ordering::Release);
        }
    }

    pub(crate) fn cancel_scans(&self) {
        self.track_folder_request(u64::MAX);
        self.cancel_gallery_request();
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn shutdown(&mut self) {
        self.folder_requests.stopped.store(true, Ordering::Release);
        self.cancel_scans();
        if let Some(thread) = self.thread.take() {
            let _ = self.tx.send((0, Command::Shutdown));
            let _ = thread.join();
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod preview_tests {
    use super::*;

    #[test]
    fn slow_gallery_listing_does_not_queue_a_photo_step() {
        let temp = tempfile::tempdir().unwrap();
        let album = temp.path().join("album");
        let gallery = temp.path().join("gallery");
        std::fs::create_dir(&album).unwrap();
        std::fs::create_dir(&gallery).unwrap();
        std::fs::write(album.join("a.jpg"), []).unwrap();
        let next = album.join("b.jpg");
        std::fs::write(&next, []).unwrap();
        let policy = Arc::new(RwLock::new(crate::privacy::snapshot(
            &Default::default(),
            false,
        )));
        let worker = Worker::new(egui::Context::default(), policy);
        worker
            .tx
            .send((
                1,
                Command::Open(album.join("a.jpg"), Sort::Name, false, false),
            ))
            .unwrap();
        worker
            .rx
            .recv_timeout(Duration::from_secs(3))
            .unwrap()
            .result
            .unwrap();

        let (entered, wait) = mpsc::channel();
        let (resume, paused) = mpsc::channel();
        *GALLERY_SCAN_BLOCK_HOOK.lock().unwrap() =
            Some((gallery.canonicalize().unwrap(), entered, paused));
        worker
            .tx
            .send((
                2,
                Command::GalleryFolderSnapshot {
                    path: None,
                    root: Some(gallery),
                    recursive: true,
                    sort: Sort::Name,
                    descending: false,
                },
            ))
            .unwrap();
        wait.recv_timeout(Duration::from_secs(3)).unwrap();
        worker.tx.send((3, Command::Step(1))).unwrap();
        let result = worker.rx.recv_timeout(Duration::from_secs(3));
        resume.send(()).unwrap();
        let reply = result.expect("navigation must not wait for the gallery scan");
        assert_eq!(
            reply.result.unwrap().path,
            Some(next.canonicalize().unwrap())
        );
        worker
            .gallery_folder_rx
            .recv_timeout(Duration::from_secs(3))
            .unwrap();
    }
    #[test]
    fn new_folder_request_does_not_wait_for_superseded_gallery_release() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("photo.jpg");
        std::fs::write(&file, []).unwrap();
        let worker = Worker::new(
            egui::Context::default(),
            Arc::new(RwLock::new(PrivacySnapshot {
                canonical_locations: Default::default(),
                epoch: 0,
                folders: vec![],
                unlocked: false,
            })),
        );
        let (_held_ack, release) = mpsc::channel();
        worker.track_folder_request(1);
        worker
            .tx
            .send((
                1,
                Command::GalleryGuarded(
                    Box::new(Command::Open(file.clone(), Sort::Name, false, false)),
                    std::sync::Mutex::new(release),
                ),
            ))
            .unwrap();
        worker.track_folder_request(2);
        worker
            .tx
            .send((2, Command::Open(file.clone(), Sort::Name, false, false)))
            .unwrap();
        let result = worker
            .rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert_eq!(result.id, 2);
        assert_eq!(
            result.result.unwrap().path,
            Some(file.canonicalize().unwrap())
        );
    }

    #[cfg(unix)]
    #[test]
    fn recursive_open_uses_the_canonical_photo_parent() {
        let temp = tempfile::tempdir().unwrap();
        let other = temp.path().join("other");
        let target_folder = temp.path().join("target");
        std::fs::create_dir(&other).unwrap();
        std::fs::create_dir(&target_folder).unwrap();
        std::fs::write(other.join("other.jpg"), []).unwrap();
        let target = target_folder.join("target.jpg");
        std::fs::write(&target, []).unwrap();
        let alias = other.join("alias.jpg");
        std::os::unix::fs::symlink(&target, &alias).unwrap();
        let worker = Worker::new(
            egui::Context::default(),
            Arc::new(RwLock::new(PrivacySnapshot {
                canonical_locations: Default::default(),
                epoch: 0,
                folders: vec![],
                unlocked: false,
            })),
        );
        worker
            .tx
            .send((1, Command::Open(alias, Sort::Name, false, true)))
            .unwrap();
        let view = worker
            .rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap()
            .result
            .unwrap();
        assert_eq!(view.path, Some(target.canonicalize().unwrap()));
        assert_eq!(view.root, target_folder.canonicalize().unwrap());
    }

    #[test]
    fn path_sort_groups_folders_and_reverses_the_complete_order() {
        let paths = [
            "root/b/1.jpg",
            "root/a/10.jpg",
            "root/a/2.jpg",
            "root/root.jpg",
            "root/a/sub/1.jpg",
        ];
        let mut entries: Vec<_> = paths
            .into_iter()
            .map(|path| {
                let path = PathBuf::from(path);
                Entry {
                    name: path.file_name().unwrap().to_string_lossy().to_lowercase(),
                    path,
                    modified: 0,
                    created: 0,
                    exif: None,
                    size: 0,
                }
            })
            .collect();
        let expected: Vec<_> = [
            "root/root.jpg",
            "root/a/2.jpg",
            "root/a/10.jpg",
            "root/a/sub/1.jpg",
            "root/b/1.jpg",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect();
        sort_entries(&mut entries, Sort::Path, false);
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.path.clone())
                .collect::<Vec<_>>(),
            expected
        );
        sort_entries(&mut entries, Sort::Path, true);
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.path.clone())
                .collect::<Vec<_>>(),
            expected.into_iter().rev().collect::<Vec<_>>()
        );
    }
    #[test]
    fn actor_normalizes_open_paths_and_reuses_folder_snapshot() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("photo.jpg");
        std::fs::write(&path, b"fixture").unwrap();
        let policy = Arc::new(RwLock::new(crate::privacy::snapshot(
            &crate::privacy::PrivacyConfig::default(),
            false,
        )));
        let worker = Worker::new(egui::Context::default(), policy);
        worker
            .tx
            .send((1, Command::Open(path.clone(), Sort::Name, false, false)))
            .unwrap();
        let view = worker
            .rx
            .recv_timeout(std::time::Duration::from_secs(3))
            .unwrap()
            .result
            .unwrap();
        assert_eq!(view.path, Some(path.canonicalize().unwrap()));
        assert_eq!(view.root, temp.path().canonicalize().unwrap());
        worker
            .tx
            .send((
                2,
                Command::OpenFolder {
                    root: temp.path().to_owned(),
                    current: Some(path.clone()),
                    recursive: false,
                    sort: Sort::Name,
                    descending: false,
                },
            ))
            .unwrap();
        let view = worker
            .rx
            .recv_timeout(std::time::Duration::from_secs(3))
            .unwrap()
            .result
            .unwrap();
        assert_eq!(view.path, Some(path.canonicalize().unwrap()));
        let added = temp.path().join("added-after-scan.jpg");
        std::fs::write(&added, b"fixture").unwrap();
        let alias_component = temp.path().join("child");
        std::fs::create_dir(&alias_component).unwrap();
        worker
            .tx
            .send((
                3,
                Command::GalleryFolderSnapshot {
                    path: Some(path),
                    root: Some(alias_component.join("..")),
                    recursive: false,
                    sort: Sort::Name,
                    descending: false,
                },
            ))
            .unwrap();
        let (_, source, locked) = worker
            .gallery_folder_rx
            .recv_timeout(std::time::Duration::from_secs(3))
            .unwrap();
        assert!(!locked);
        let crate::gallery::Source::Paths(paths) = source else {
            panic!("folder snapshot expected")
        };
        assert_eq!(
            paths.len(),
            1,
            "snapshot must reuse canonical session without rescanning aliases"
        );
    }

    use std::time::Duration;

    #[test]
    fn stale_move_maintenance_preserves_other_folder_and_mixed_session() {
        for mixed in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let roots: Vec<_> = ["old", "one", "two"]
                .iter()
                .map(|name| {
                    let root = dir.path().join(name);
                    std::fs::create_dir(&root).unwrap();
                    std::fs::write(root.join("a.jpg"), b"fixture").unwrap();
                    std::fs::write(root.join("b.jpg"), b"fixture").unwrap();
                    let root = root.canonicalize().unwrap();
                    Catalog::build(&root, false, |_| {}, &AtomicBool::new(false)).unwrap();
                    root
                })
                .collect();
            let path = roots[0].join("a.jpg");
            let policy = Arc::new(RwLock::new(PrivacySnapshot {
                canonical_locations: Default::default(),
                epoch: 0,
                folders: vec![],
                unlocked: false,
            }));
            let mut worker = Worker::new(egui::Context::default(), policy);
            let send = |worker: &Worker, id, command| {
                worker.tx.send((id, command)).unwrap();
                worker
                    .rx
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap()
                    .result
                    .unwrap()
            };
            let open = if mixed {
                Command::Mix {
                    fresh: true,
                    sources: roots[1..]
                        .iter()
                        .cloned()
                        .map(|root| SlideshowSource {
                            root,
                            weight: 1,
                            ..Default::default()
                        })
                        .collect(),
                    exif: false,
                    favorites: vec![],
                }
            } else {
                Command::OpenFolder {
                    root: roots[1].clone(),
                    current: Some(roots[1].join("b.jpg")),
                    recursive: false,
                    sort: Sort::Name,
                    descending: false,
                }
            };
            let before = send(&worker, 1, open);
            let cursors: Vec<_> = roots[1..]
                .iter()
                .map(|root| crate::slideshow::load_cursor(root))
                .collect();
            std::fs::rename(&path, dir.path().join("moved.jpg")).unwrap();
            worker
                .tx
                .send((
                    2,
                    Command::CommitMovedMaintenance {
                        path: path.clone(),
                        roots: vec![roots[0].clone()],
                    },
                ))
                .unwrap();
            let after = send(&worker, 3, Command::Step(0));
            assert_eq!(after.path, before.path);
            assert_eq!(after.root, before.root);
            assert_eq!(after.position, before.position);
            assert!(worker.rx.try_recv().is_err());
            assert_eq!(
                roots[1..]
                    .iter()
                    .map(|root| crate::slideshow::load_cursor(root))
                    .collect::<Vec<_>>(),
                cursors
            );
            worker.shutdown();
            assert!(
                Catalog::open(&roots[0])
                    .unwrap()
                    .position_of(&path)
                    .unwrap()
                    .is_none()
            );
        }
    }

    #[test]
    fn moving_noncurrent_mixed_item_keeps_selection() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for name in ["a.jpg", "b.jpg", "c.jpg"] {
            std::fs::write(root.join(name), b"fixture").unwrap();
        }
        Catalog::build(&root, false, |_| {}, &AtomicBool::new(false)).unwrap();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        }));
        let mut worker = Worker::new(egui::Context::default(), policy);
        let send = |worker: &Worker, id, command| {
            worker.tx.send((id, command)).unwrap();
            worker
                .rx
                .recv_timeout(Duration::from_secs(10))
                .unwrap()
                .result
                .unwrap()
        };
        let source = SlideshowSource {
            root: root.clone(),
            weight: 1,
            ..Default::default()
        };
        let before = send(
            &worker,
            1,
            Command::Mix {
                fresh: true,
                sources: vec![source],
                exif: false,
                favorites: vec![],
            },
        );
        let path = ["a.jpg", "b.jpg", "c.jpg"]
            .iter()
            .map(|name| root.join(name))
            .find(|path| Some(path) != before.path.as_ref())
            .unwrap();
        std::fs::rename(&path, dir.path().join("moved.tmp")).unwrap();
        let after = send(
            &worker,
            2,
            Command::RemoveMoved {
                path,
                roots: vec![],
                direction: 1,
            },
        );
        assert_eq!(after.path, before.path);
        assert_eq!(after.root, before.root);
        worker.shutdown();
    }

    #[test]
    fn unfavorite_updates_live_favorites_navigation_and_count() {
        for remove_current in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().canonicalize().unwrap();
            let paths: Vec<_> = ["a.jpg", "b.jpg", "c.jpg"]
                .iter()
                .map(|name| root.join(name))
                .collect();
            for path in &paths {
                std::fs::write(path, b"fixture").unwrap();
            }
            let policy = Arc::new(RwLock::new(PrivacySnapshot {
                canonical_locations: Default::default(),
                epoch: 0,
                folders: vec![],
                unlocked: false,
            }));
            let mut worker = Worker::new(egui::Context::default(), policy);
            let send = |worker: &Worker, id, command| {
                worker.tx.send((id, command)).unwrap();
                worker
                    .rx
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap()
                    .result
                    .unwrap()
            };
            send(
                &worker,
                1,
                Command::FavoritesAt(paths.clone(), paths[1].clone(), paths.clone()),
            );
            let removed = paths[if remove_current { 1 } else { 0 }].clone();
            let view = send(&worker, 2, Command::Star(removed.clone(), false));
            assert_eq!(view.total, 2);
            assert_eq!(
                view.path,
                Some(paths[if remove_current { 2 } else { 1 }].clone())
            );
            let next = send(&worker, 3, Command::Step(1));
            assert_eq!(
                next.path,
                Some(paths[if remove_current { 0 } else { 2 }].clone())
            );
            let same = send(&worker, 4, Command::Star(removed, true));
            assert_eq!(same.total, 2);
            assert_eq!(same.path, next.path);
            worker.shutdown();
        }
    }

    #[test]
    fn stale_rename_updates_original_catalog_and_preserves_new_session() {
        for same_root in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let old_root = dir.path().join("old");
            let other_root = dir.path().join("other");
            for root in [&old_root, &other_root] {
                std::fs::create_dir(root).unwrap();
                for name in ["a.jpg", "b.jpg"] {
                    std::fs::write(root.join(name), b"fixture").unwrap();
                }
                Catalog::build(root, false, |_| {}, &AtomicBool::new(false)).unwrap();
            }
            let old_root = old_root.canonicalize().unwrap();
            let other_root = other_root.canonicalize().unwrap();
            let policy = Arc::new(RwLock::new(PrivacySnapshot {
                canonical_locations: Default::default(),
                epoch: 0,
                folders: vec![],
                unlocked: false,
            }));
            let mut worker = Worker::new(egui::Context::default(), policy);
            let send = |worker: &Worker, id, command| {
                worker.tx.send((id, command)).unwrap();
                worker
                    .rx
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap()
                    .result
                    .unwrap()
            };
            let active_root = if same_root {
                old_root.clone()
            } else {
                other_root.clone()
            };
            let before = send(
                &worker,
                1,
                Command::Catalog {
                    root: active_root,
                    scan: false,
                    exif: false,
                    order: SlideshowOrder::Name,
                    descending: false,
                    favorites: vec![],
                },
            );
            let old = old_root.join("b.jpg");
            let new = old_root.join("renamed.jpg");
            std::fs::rename(&old, &new).unwrap();
            worker
                .tx
                .send((
                    2,
                    Command::RelocateMaintenance {
                        old: old.clone(),
                        new: new.clone(),
                        roots: vec![old_root.clone()],
                    },
                ))
                .unwrap();
            if same_root {
                worker
                    .maintenance_refresh_rx
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap();
            }
            let after = send(&worker, 3, Command::RefreshCurrent);
            assert_eq!(after.path, before.path);
            assert_eq!(after.total, 2);
            assert!(worker.rx.try_recv().is_err());
            worker.shutdown();
            let db = Catalog::open(&old_root).unwrap();
            assert!(db.position_of(&old).unwrap().is_none());
            assert!(db.position_of(&new).unwrap().is_some());
        }
    }

    #[test]
    fn stale_move_reconciles_reopened_active_index_without_changing_current() {
        for mixed in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().canonicalize().unwrap();
            for name in ["a.jpg", "b.jpg", "c.jpg"] {
                std::fs::write(root.join(name), b"fixture").unwrap();
            }
            Catalog::build(&root, false, |_| {}, &AtomicBool::new(false)).unwrap();
            let policy = Arc::new(RwLock::new(PrivacySnapshot {
                canonical_locations: Default::default(),
                epoch: 0,
                folders: vec![],
                unlocked: false,
            }));
            let mut worker = Worker::new(egui::Context::default(), policy);
            let send = |worker: &Worker, id, command| {
                worker.tx.send((id, command)).unwrap();
                worker
                    .rx
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap()
                    .result
                    .unwrap()
            };
            let open = if mixed {
                Command::Mix {
                    fresh: true,
                    sources: vec![SlideshowSource {
                        root: root.clone(),
                        weight: 1,
                        ..Default::default()
                    }],
                    exif: false,
                    favorites: vec![],
                }
            } else {
                Command::Catalog {
                    root: root.clone(),
                    scan: false,
                    exif: false,
                    order: SlideshowOrder::Name,
                    descending: false,
                    favorites: vec![],
                }
            };
            let before = send(&worker, 1, open);
            let removed = ["a.jpg", "b.jpg", "c.jpg"]
                .iter()
                .map(|name| root.join(name))
                .find(|path| Some(path) != before.path.as_ref())
                .unwrap();
            std::fs::rename(&removed, dir.path().join("moved.tmp")).unwrap();
            worker
                .tx
                .send((
                    2,
                    Command::CommitMovedMaintenance {
                        path: removed.clone(),
                        roots: vec![root.clone()],
                    },
                ))
                .unwrap();
            worker
                .maintenance_refresh_rx
                .recv_timeout(Duration::from_secs(10))
                .unwrap();
            let after = send(&worker, 3, Command::RefreshCurrent);
            assert_eq!(after.path, before.path);
            assert_eq!(after.total, 2);
            assert!(worker.rx.try_recv().is_err());
            worker.shutdown();
            assert!(
                Catalog::open(&root)
                    .unwrap()
                    .position_of(&removed)
                    .unwrap()
                    .is_none()
            );
        }
    }

    #[test]
    fn folder_relocate_preserves_current_and_reorders_without_rescan() {
        for sort in [Sort::Name, Sort::Path] {
            for descending in [false, true] {
                for rename_current in [false, true] {
                    let dir = tempfile::tempdir().unwrap();
                    let root = dir.path().canonicalize().unwrap();
                    let a = root.join("a.jpg");
                    let b = root.join("b.jpg");
                    let c = root.join("c.jpg");
                    for path in [&a, &b, &c] {
                        std::fs::write(path, b"fixture").unwrap();
                    }
                    let policy = Arc::new(RwLock::new(PrivacySnapshot {
                        canonical_locations: Default::default(),
                        epoch: 0,
                        folders: vec![],
                        unlocked: false,
                    }));
                    let mut worker = Worker::new(egui::Context::default(), policy);
                    let send = |worker: &Worker, id, command| {
                        worker.tx.send((id, command)).unwrap();
                        worker
                            .rx
                            .recv_timeout(Duration::from_secs(10))
                            .unwrap()
                            .result
                            .unwrap()
                    };
                    send(
                        &worker,
                        1,
                        Command::OpenFolder {
                            root: root.clone(),
                            current: Some(b.clone()),
                            recursive: false,
                            sort,
                            descending,
                        },
                    );
                    // A file added after scanning must not appear during rename.
                    std::fs::write(root.join("new-after-open.jpg"), b"fixture").unwrap();
                    let old = if rename_current { &b } else { &a };
                    let renamed = root.join("z.jpg");
                    std::fs::rename(old, &renamed).unwrap();
                    let view = send(&worker, 2, Command::Relocate(old.clone(), renamed.clone()));
                    assert_eq!(view.root, root);
                    assert_eq!(view.total, 3);
                    assert_eq!(view.path, Some(if rename_current { renamed } else { b }));
                    let expected = if rename_current == descending { 0 } else { 2 };
                    assert_eq!(view.position, expected);
                    worker.shutdown();
                }
            }
        }
    }

    #[test]
    fn directed_removal_obeys_repeat_boundaries() {
        for (index, len, direction, repeat, expected) in [
            (1, 2, 1, true, 1),
            (1, 2, -1, true, 0),
            (2, 2, 1, true, 0),
            (2, 2, 1, false, 1),
            (0, 2, -1, true, 1),
            (0, 2, -1, false, 0),
            (0, 0, 1, true, 0),
        ] {
            assert_eq!(removal_position(index, len, direction, repeat), expected);
        }
    }

    #[test]
    fn directed_delete_and_move_keep_folder_or_index_and_choose_neighbor() {
        for catalog in [false, true] {
            for direction in [-1, 1] {
                for moved in [false, true] {
                    let dir = tempfile::tempdir().unwrap();
                    let root = dir.path().join("album");
                    std::fs::create_dir(&root).unwrap();
                    let root = root.canonicalize().unwrap();
                    let paths: Vec<_> = ["a.jpg", "b.jpg", "c.jpg"]
                        .iter()
                        .map(|name| root.join(name))
                        .collect();
                    for path in &paths {
                        std::fs::write(path, b"fixture").unwrap();
                    }
                    if catalog {
                        Catalog::build(&root, false, |_| {}, &AtomicBool::new(false)).unwrap();
                    }
                    let policy = Arc::new(RwLock::new(PrivacySnapshot {
                        canonical_locations: Default::default(),
                        epoch: 0,
                        folders: vec![],
                        unlocked: false,
                    }));
                    let mut worker = Worker::new(egui::Context::default(), policy);
                    let send = |worker: &Worker, id, command| {
                        worker.tx.send((id, command)).unwrap();
                        worker
                            .rx
                            .recv_timeout(Duration::from_secs(5))
                            .unwrap()
                            .result
                            .unwrap()
                    };
                    let open = if catalog {
                        Command::Catalog {
                            root: root.clone(),
                            scan: false,
                            exif: false,
                            order: SlideshowOrder::Name,
                            descending: false,
                            favorites: vec![],
                        }
                    } else {
                        Command::OpenFolder {
                            root: root.clone(),
                            current: Some(paths[1].clone()),
                            recursive: true,
                            sort: Sort::Name,
                            descending: false,
                        }
                    };
                    send(&worker, 1, open);
                    if catalog {
                        send(&worker, 2, Command::Jump(1));
                    }
                    let held = dir.path().join("outside.jpg");
                    std::fs::rename(&paths[1], &held).unwrap();
                    let command = if moved {
                        Command::RemoveMoved {
                            path: paths[1].clone(),
                            roots: vec![],
                            direction,
                        }
                    } else {
                        Command::StageDeleteDirected {
                            path: paths[1].clone(),
                            roots: vec![],
                            direction,
                        }
                    };
                    let view = send(&worker, 3, command);
                    assert_eq!(view.root, root);
                    assert_eq!(view.total, 2);
                    assert_eq!(
                        view.path,
                        Some(paths[if direction < 0 { 0 } else { 2 }].clone())
                    );
                    if !moved {
                        std::fs::rename(&held, &paths[1]).unwrap();
                        let undo = send(&worker, 4, Command::UndoDelete(paths[1].clone(), vec![]));
                        assert_eq!(undo.path, Some(paths[1].clone()));
                        assert_eq!(undo.total, 3);
                    } else if catalog {
                        let db = Catalog::open(&root).unwrap();
                        assert!(db.position_of(&paths[1]).unwrap().is_none());
                        let check = rusqlite::Connection::open(
                            crate::catalog::existing_index_path(root.as_ref()),
                        )
                        .unwrap();
                        let pending: i64 = check
                            .query_row("SELECT count(*) FROM pending_deletes", [], |r| r.get(0))
                            .unwrap();
                        assert_eq!(pending, 0);
                    }
                    worker.shutdown();
                }
            }
        }
    }

    #[test]
    fn directed_mixed_removal_selects_preview_neighbor_without_extra_preview_advance() {
        for direction in [-1, 1] {
            let dir = tempfile::tempdir().unwrap();
            let roots: Vec<_> = ["one", "two"]
                .iter()
                .map(|name| {
                    let root = dir.path().join(name);
                    std::fs::create_dir(&root).unwrap();
                    for i in 0..4 {
                        std::fs::write(root.join(format!("{i}.jpg")), b"fixture").unwrap();
                    }
                    let root = root.canonicalize().unwrap();
                    Catalog::build(&root, false, |_| {}, &AtomicBool::new(false)).unwrap();
                    root
                })
                .collect();
            let policy = Arc::new(RwLock::new(PrivacySnapshot {
                canonical_locations: Default::default(),
                epoch: 0,
                folders: vec![],
                unlocked: false,
            }));
            let mut worker = Worker::new(egui::Context::default(), policy);
            let send = |worker: &Worker, id, command| {
                worker.tx.send((id, command)).unwrap();
                worker
                    .rx
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap()
                    .result
                    .unwrap()
            };
            let sources = roots
                .iter()
                .cloned()
                .map(|root| SlideshowSource {
                    root,
                    weight: 1,
                    ..Default::default()
                })
                .collect();
            send(
                &worker,
                1,
                Command::Mix {
                    fresh: true,
                    sources,
                    exif: false,
                    favorites: vec![],
                },
            );
            let current = send(&worker, 2, Command::Step(1)).path.unwrap();
            worker
                .tx
                .send((
                    3,
                    Command::PlaybackPreview {
                        before: 1,
                        after: 1,
                    },
                ))
                .unwrap();
            let preview = loop {
                let reply = worker
                    .playback_preview_rx
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap();
                if reply.id == 3 && reply.complete {
                    break reply.result.unwrap();
                }
            };
            let expected = preview
                .photos
                .iter()
                .find(|photo| photo.offset == direction as i32)
                .unwrap()
                .path
                .clone();
            assert_ne!(current, expected);
            std::fs::rename(&current, dir.path().join("removed.jpg")).unwrap();
            let view = send(
                &worker,
                4,
                Command::RemoveMoved {
                    path: current,
                    roots: vec![],
                    direction,
                },
            );
            assert_eq!(view.path, Some(expected));
            let cursors: Vec<_> = roots
                .iter()
                .map(|root| crate::slideshow::load_cursor(root))
                .collect();
            worker
                .tx
                .send((
                    5,
                    Command::PlaybackPreview {
                        before: 1,
                        after: 1,
                    },
                ))
                .unwrap();
            loop {
                let reply = worker
                    .playback_preview_rx
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap();
                if reply.id == 5 && reply.complete {
                    reply.result.unwrap();
                    break;
                }
            }
            assert_eq!(
                roots
                    .iter()
                    .map(|root| crate::slideshow::load_cursor(root))
                    .collect::<Vec<_>>(),
                cursors
            );
            worker.shutdown();
        }
    }

    #[test]
    fn moving_one_catalog_item_preserves_another_pending_delete() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let a = root.join("a.jpg");
        let b = root.join("b.jpg");
        let c = root.join("c.jpg");
        for path in [&a, &b, &c] {
            std::fs::write(path, b"fixture").unwrap();
        }
        Catalog::build(&root, false, |_| {}, &AtomicBool::new(false)).unwrap();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        }));
        let mut worker = Worker::new(egui::Context::default(), policy);
        let send = |worker: &Worker, id, command| {
            worker.tx.send((id, command)).unwrap();
            worker
                .rx
                .recv_timeout(Duration::from_secs(10))
                .unwrap()
                .result
                .unwrap()
        };
        send(
            &worker,
            1,
            Command::Catalog {
                root: root.clone(),
                scan: false,
                exif: false,
                order: SlideshowOrder::Name,
                descending: false,
                favorites: vec![],
            },
        );
        send(&worker, 2, Command::Jump(1));
        let holding = tempfile::tempdir().unwrap();
        std::fs::rename(&a, holding.path().join("a.jpg")).unwrap();
        assert_eq!(
            send(
                &worker,
                3,
                Command::StageDeleteDirected {
                    path: a.clone(),
                    roots: vec![],
                    direction: 1
                }
            )
            .path,
            Some(b.clone())
        );
        std::fs::rename(&b, holding.path().join("b.jpg")).unwrap();
        assert_eq!(
            send(
                &worker,
                4,
                Command::RemoveMoved {
                    path: b,
                    roots: vec![],
                    direction: 1
                }
            )
            .path,
            Some(c)
        );
        std::fs::rename(holding.path().join("a.jpg"), &a).unwrap();
        let restored = send(&worker, 5, Command::UndoDelete(a.clone(), vec![]));
        assert_eq!(restored.path, Some(a));
        assert_eq!(restored.total, 2);
        worker.shutdown();
    }

    #[test]
    fn failed_background_root_reports_separately_from_main_reply() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let first = root.join("a.jpg");
        std::fs::write(&first, b"a").unwrap();
        std::fs::write(root.join("b.jpg"), b"b").unwrap();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        }));
        let mut worker = Worker::new(egui::Context::default(), policy);
        worker
            .tx
            .send((1, Command::Open(root.clone(), Sort::Name, false, false)))
            .unwrap();
        worker
            .rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .result
            .unwrap();
        worker
            .tx
            .send((2, Command::StageDelete(first, vec![root.join("offline")])))
            .unwrap();
        let reply = worker.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(reply.id, 2);
        assert_eq!(reply.result.unwrap().total, 1);
        worker
            .maintenance_warning_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("failed maintenance must warn separately");
        worker.shutdown();
    }

    #[test]
    fn partial_active_delete_error_queues_repair_and_reopen_reconciles() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let first = root.join("a.jpg");
        std::fs::write(&first, b"a").unwrap();
        std::fs::write(root.join("b.jpg"), b"b").unwrap();
        Catalog::build(&root, false, |_| {}, &AtomicBool::new(false)).unwrap();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        }));
        let mut worker = Worker::new(egui::Context::default(), policy);
        worker
            .tx
            .send((
                1,
                Command::Catalog {
                    root: root.clone(),
                    scan: false,
                    exif: false,
                    order: SlideshowOrder::Name,
                    descending: false,
                    favorites: vec![],
                },
            ))
            .unwrap();
        assert_eq!(
            worker
                .rx
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .result
                .unwrap()
                .total,
            2
        );
        *ACTIVE_DELETE_FAIL_ONCE.lock().unwrap() = Some(root.clone());
        worker
            .tx
            .send((2, Command::StageDelete(first.clone(), vec![])))
            .unwrap();
        assert!(
            worker
                .rx
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .result
                .is_err(),
            "partial active error must terminate the request"
        );
        worker
            .tx
            .send((
                3,
                Command::Catalog {
                    root: root.clone(),
                    scan: false,
                    exif: false,
                    order: SlideshowOrder::Name,
                    descending: false,
                    favorites: vec![],
                },
            ))
            .unwrap();
        let view = worker
            .rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .result
            .unwrap();
        assert_eq!(view.total, 1);
        assert_ne!(view.path.as_ref(), Some(&first));
        worker.shutdown();
        assert!(
            Catalog::open(&root)
                .unwrap()
                .position_of(&first)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn denied_maintenance_record_is_retried_after_unlock() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let path = root.join("photo.jpg");
        std::fs::write(&path, b"photo").unwrap();
        Catalog::build(&root, false, |_| {}, &AtomicBool::new(false)).unwrap();
        let policy = RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![root.clone()],
            unlocked: false,
        });
        let coordinator = MaintenanceCoordinator::default();
        coordinator.append(path.clone(), DeleteAction::Stage);
        assert!(coordinator.reconcile(&root, &policy).is_err());
        assert_eq!(*coordinator.root_lock(&root).lock().unwrap(), 0);
        policy.write().unwrap().unlocked = true;
        coordinator.reconcile(&root, &policy).unwrap();
        assert_eq!(Catalog::open(&root).unwrap().len(), 0);
        coordinator.append(path.clone(), DeleteAction::Undo);
        coordinator.reconcile(&root, &policy).unwrap();
        assert!(
            Catalog::open(&root)
                .unwrap()
                .position_of(&path)
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn blocked_background_root_does_not_block_reply_and_replay_preserves_fifo() {
        // SQLite itself can wait five seconds for I/O and locks. The blocked
        // probe remains held until every foreground reply arrives.
        const REPLY_TIMEOUT: Duration = Duration::from_secs(15);

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let first = root.join("a.jpg");
        let second = root.join("b.jpg");
        std::fs::write(&first, b"a").unwrap();
        std::fs::write(&second, b"b").unwrap();
        Catalog::build(&root, false, |_| {}, &AtomicBool::new(false)).unwrap();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        }));
        let worker = Worker::new(egui::Context::default(), policy);
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        *MAINTENANCE_BLOCK_HOOK.lock().unwrap() = Some((root.clone(), entered_tx, release_rx));
        worker
            .tx
            .send((1, Command::Open(root.clone(), Sort::Name, false, false)))
            .unwrap();
        let opened = worker
            .rx
            .recv_timeout(REPLY_TIMEOUT)
            .unwrap()
            .result
            .unwrap();
        assert_eq!(opened.total, 2);
        worker
            .tx
            .send((2, Command::StageDelete(first.clone(), vec![root.clone()])))
            .unwrap();
        let staged = worker
            .rx
            .recv_timeout(REPLY_TIMEOUT)
            .expect("main reply cannot wait for background root")
            .result
            .unwrap();
        assert_eq!(staged.path.as_ref(), Some(&second));
        entered_rx
            .recv_timeout(REPLY_TIMEOUT)
            .expect("background worker entered blocked root");
        worker
            .tx
            .send((
                20,
                Command::Catalog {
                    root: root.clone(),
                    scan: false,
                    exif: false,
                    order: SlideshowOrder::Name,
                    descending: false,
                    favorites: vec![],
                },
            ))
            .unwrap();
        let active = worker
            .rx
            .recv_timeout(REPLY_TIMEOUT)
            .unwrap()
            .result
            .unwrap();
        assert_eq!(
            active.total, 1,
            "activation must reconcile a pending stage before publishing the view"
        );
        assert_ne!(active.path.as_ref(), Some(&first));
        worker
            .tx
            .send((3, Command::UndoDelete(first.clone(), vec![root.clone()])))
            .unwrap();
        assert_eq!(
            worker
                .rx
                .recv_timeout(REPLY_TIMEOUT)
                .unwrap()
                .result
                .unwrap()
                .total,
            2
        );
        worker
            .tx
            .send((4, Command::CommitDelete(first.clone(), vec![root.clone()])))
            .unwrap();
        worker
            .rx
            .recv_timeout(REPLY_TIMEOUT)
            .unwrap()
            .result
            .unwrap();
        worker
            .tx
            .send((
                5,
                Command::Catalog {
                    root: root.clone(),
                    scan: false,
                    exif: false,
                    order: SlideshowOrder::Name,
                    descending: false,
                    favorites: vec![],
                },
            ))
            .unwrap();
        let reopened = worker
            .rx
            .recv_timeout(REPLY_TIMEOUT)
            .expect("activation reconciles without waiting for unrelated blocked probe")
            .result
            .unwrap();
        assert_eq!(reopened.total, 2, "late stage cannot override undo");
        let (done_tx, done_rx) = mpsc::channel();
        let shutdown = std::thread::spawn(move || {
            let mut worker = worker;
            worker.shutdown();
            done_tx.send(()).unwrap();
        });
        assert!(
            done_rx.recv_timeout(Duration::from_millis(100)).is_err(),
            "shutdown must wait for queued maintenance"
        );
        release_tx.send(()).unwrap();
        done_rx
            .recv_timeout(REPLY_TIMEOUT)
            .expect("shutdown drains queued maintenance");
        shutdown.join().unwrap();
        let db = Catalog::open(&root).unwrap();
        assert!(db.position_of(&first).unwrap().is_some());
        assert_eq!(db.len(), 2);
    }

    #[test]
    fn worker_repeat_policies_are_independent_for_folder_and_index() {
        use std::time::Duration;
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("1.jpg");
        let last = dir.path().join("2.jpg");
        std::fs::write(&first, b"x").unwrap();
        std::fs::write(&last, b"x").unwrap();
        let policy = Arc::new(RwLock::new(crate::privacy::snapshot(
            &crate::privacy::PrivacyConfig::default(),
            false,
        )));
        let worker = Worker::new(egui::Context::default(), policy);
        let send = |id, command| {
            worker.tx.send((id, command)).unwrap();
            worker
                .rx
                .recv_timeout(Duration::from_secs(10))
                .unwrap()
                .result
                .unwrap()
        };
        send(1, Command::Open(first.clone(), Sort::Name, false, false));
        assert_eq!(
            send(2, Command::Step(-1)).path,
            Some(last.canonicalize().unwrap())
        );
        send(
            3,
            Command::RepeatPolicy {
                folder: false,
                presentation: true,
            },
        );
        let end = send(4, Command::Step(1));
        assert!(end.forward_end);
        assert_eq!(end.path, Some(last.canonicalize().unwrap()));
        assert_eq!(end.next, vec![first.canonicalize().unwrap()]);
        let index = send(
            5,
            Command::Catalog {
                root: dir.path().to_owned(),
                scan: true,
                exif: false,
                order: SlideshowOrder::Name,
                descending: false,
                favorites: vec![],
            },
        );
        assert_eq!(index.total, 2);
        send(6, Command::Jump(0));
        assert_eq!(send(7, Command::Step(-1)).position, 1);
        send(
            8,
            Command::RepeatPolicy {
                folder: true,
                presentation: false,
            },
        );
        let index_end = send(9, Command::Step(1));
        assert!(index_end.forward_end);
        assert_eq!(index_end.position, 1);
        send(10, Command::Jump(0));
        let index_start = send(11, Command::Step(-1));
        assert!(index_start.backward_end);
        assert_eq!(index_start.position, 0);
    }

    #[test]
    fn offline_favorites_prefetch_both_neighbors_with_wrap() {
        let policy = RwLock::new(crate::privacy::snapshot(
            &crate::privacy::PrivacyConfig::default(),
            false,
        ));
        for count in [1, 2, 3] {
            for pos in 0..count {
                let entries = (0..count)
                    .map(|i| Entry {
                        path: PathBuf::from(format!("offline-{i}.jpg")),
                        name: i.to_string(),
                        modified: 0,
                        created: 0,
                        exif: None,
                        size: 0,
                    })
                    .collect();
                let view = Session::Folder {
                    root: PathBuf::new(),
                    entries: Arc::new(entries),
                    pos,
                }
                .view(&policy, RepeatPolicy::default())
                .unwrap();
                let mut expected = Vec::new();
                if count > 1 {
                    for i in [(pos + 1) % count, (pos + count - 1) % count] {
                        let path = PathBuf::from(format!("offline-{i}.jpg"));
                        if !expected.contains(&path) {
                            expected.push(path);
                        }
                    }
                }
                assert_eq!(view.next, expected);
            }
        }
    }

    #[test]
    fn index_preview_truncates_locked_candidate_scan_without_writing_cursor() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let private = root.join("private");
        std::fs::create_dir(&private).unwrap();
        std::fs::write(root.join("current.jpg"), b"x").unwrap();
        let mut conn =
            rusqlite::Connection::open(crate::catalog::existing_index_path(root.as_ref())).unwrap();
        conn.execute_batch("PRAGMA application_id=1280721729;PRAGMA user_version=1;CREATE TABLE entries(id INTEGER PRIMARY KEY,path BLOB NOT NULL UNIQUE);CREATE TABLE ordering(position INTEGER PRIMARY KEY,entry_id INTEGER NOT NULL);CREATE INDEX ordering_entry ON ordering(entry_id);").unwrap();
        let tx = conn.transaction().unwrap();
        {
            let mut entries = tx
                .prepare("INSERT INTO entries(id,path) VALUES(?1,?2)")
                .unwrap();
            let mut order = tx
                .prepare("INSERT INTO ordering(position,entry_id) VALUES(?1,?1)")
                .unwrap();
            for i in 0..2000i64 {
                let name = if i == 0 {
                    "current.jpg".to_owned()
                } else {
                    format!("private/{i:06}.jpg")
                };
                #[cfg(windows)]
                let bytes: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
                #[cfg(unix)]
                let bytes: Vec<u8> = name.as_bytes().to_vec();
                entries.execute(rusqlite::params![i, bytes]).unwrap();
                order.execute([i]).unwrap();
            }
        }
        tx.commit().unwrap();
        drop(conn);
        let policy = RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![private],
            unlocked: false,
        });
        let db = Catalog::open(&root).unwrap();
        crate::slideshow::save_cursor(&root, 7).unwrap();
        let session = Session::Index {
            root: root.clone(),
            db,
            pos: 0,
        };
        let preview = session
            .playback_preview(0, 1, &policy, RepeatPolicy::default())
            .unwrap();
        assert_eq!(crate::slideshow::load_cursor(&root), Some(7));
        assert!(preview.truncated);
        assert_eq!(preview.photos.len(), 1);
        assert_eq!(preview.photos[0].offset, 0);
    }
    #[cfg(windows)]
    #[test]
    fn progress_classifies_extended_windows_paths() {
        assert!(network_path(Path::new(r"\\server\share")));
        assert!(network_path(Path::new(r"\\?\UNC\server\share")));
        assert!(network_path(Path::new(r"\\?\unc\server\share")));
        // The extended syntax must be classified the same as its drive path.
        assert_eq!(
            network_path(Path::new(r"\\?\C:\photos")),
            network_path(Path::new(r"C:\photos"))
        );
    }
    #[cfg(windows)]
    #[test]
    fn blocked_network_workers_do_not_delay_local_or_accumulate_old_jobs() {
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let release_rx = Arc::new(std::sync::Mutex::new(release_rx));
        let read = Arc::new(move |job: &ProgressJob| {
            if job.id == 1 && network_path(&job.root) {
                entered_tx.send(()).unwrap();
                release_rx.lock().unwrap().recv().unwrap();
            }
            Some(SourceProgress::new(job.root.clone(), Some(1), None))
        });
        let (tx, rx) = mpsc::channel();
        let reader = ProgressReader::with_reader(egui::Context::default(), tx, read);
        let network = [
            PathBuf::from(r"\\server\one"),
            PathBuf::from(r"\\server\two"),
        ];
        reader.submit(1, &network, &[]);
        entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let local = PathBuf::from(r"C:\local");
        let mut roots = network.to_vec();
        roots.push(local.clone());
        for id in 2..=20 {
            reader.submit(id, &roots, &[]);
        }
        let mut local_result = false;
        while !local_result {
            let (id, rows) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            local_result = id == 20 && rows[0].root == local;
        }
        assert_eq!(
            reader.network.jobs.lock().unwrap().as_ref().unwrap().len(),
            2
        );
        release_tx.send(()).unwrap();
        release_tx.send(()).unwrap();
        // A reply already sent by another worker before submit(20) cannot be
        // retracted. The UI filters its token; model that consumer here rather
        // than assuming unrelated workers preserve delivery order.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut completed = std::collections::HashSet::new();
        while completed.len() < network.len() {
            let (id, rows) = rx
                .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
                .unwrap();
            if id == 20
                && let Some(row) = rows.first()
                && network.contains(&row.root)
            {
                assert_eq!(rows.len(), 1);
                completed.insert(row.root.clone());
            }
        }
    }
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires a disposable SSHFS mount over a controlled SFTP relay"]
    fn native_stalled_indexes_do_not_delay_local_slideshow_progress() {
        use std::{fs, os::unix::fs::symlink, sync::atomic::AtomicBool};

        let fixture = PathBuf::from(std::env::var_os("ATOMVIEWER_PROGRESS_SFTP_FIXTURE").unwrap());
        let local = tempfile::tempdir_in(&fixture).unwrap();
        let mount = fixture.join("mount");
        let alias = fixture.join("network-alias");
        symlink(mount.join("blocked-two"), &alias).unwrap();

        // Build through the disposable backing directory because the client
        // mounts the share read-only. The reader must still return its counts.
        for root in [
            local.path().to_path_buf(),
            fixture.join("remote/blocked-one"),
            fixture.join("remote/blocked-two"),
        ] {
            fs::create_dir_all(&root).unwrap();
            fs::write(root.join("photo.png"), b"synthetic photo").unwrap();
            Catalog::build(&root, false, |_| {}, &AtomicBool::new(false)).unwrap();
        }
        let roots = [mount.join("blocked-one"), alias, local.path().to_path_buf()];
        let (tx, rx) = mpsc::channel();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            unlocked: true,
            folders: vec![],
        }));
        let reader = ProgressReader::new(egui::Context::default(), policy, tx);
        reader.submit(1, &roots, &[]);
        let until = std::time::Instant::now() + Duration::from_secs(3);
        while !fixture.join("entered").exists() {
            assert!(
                std::time::Instant::now() < until,
                "SFTP request did not reach the relay"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let (id, rows) = rx
            .recv_timeout(Duration::from_secs(4))
            .expect("local index must be reported while both remote reads wait");
        assert_eq!(id, 1);
        assert_eq!(rows, [SourceProgress::new(roots[2].clone(), Some(1), None)]);
        assert!(!fixture.join("release").exists());

        fs::write(fixture.join("release"), b"").unwrap();
        let mut completed = std::collections::HashSet::new();
        for _ in 0..2 {
            let (id, rows) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(id, 1);
            let row = &rows[0];
            assert!(roots[..2].contains(&row.root));
            assert_eq!((row.total, row.position), (Some(1), 0));
            completed.insert(row.root.clone());
        }
        assert_eq!(completed.len(), 2);
    }

    #[test]
    fn recursive_folder_and_snapshot_keep_root_and_respect_privacy() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let sub = root.join("sub");
        let secret = root.join("secret");
        std::fs::create_dir(&sub).unwrap();
        std::fs::create_dir(&secret).unwrap();
        let top = root.join("a.jpg");
        let nested = sub.join("b.jpg");
        let hidden = secret.join("c.jpg");
        for path in [&top, &nested, &hidden] {
            std::fs::write(path, b"x").unwrap();
        }
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![secret],
            unlocked: false,
        }));
        let worker = Worker::new(egui::Context::default(), policy);
        let open = |id, recursive| {
            worker
                .tx
                .send((
                    id,
                    Command::OpenFolder {
                        root: root.clone(),
                        current: Some(top.clone()),
                        recursive,
                        sort: Sort::Name,
                        descending: false,
                    },
                ))
                .unwrap();
            worker
                .rx
                .recv_timeout(Duration::from_secs(10))
                .unwrap()
                .result
                .unwrap()
        };
        let flat = open(1, false);
        assert_eq!(flat.total, 1);
        assert_eq!(flat.path.as_ref(), Some(&top));
        let recursive = open(2, true);
        assert_eq!(recursive.total, 2);
        assert_eq!(recursive.root, root);
        worker
            .tx
            .send((
                3,
                Command::GalleryFolderSnapshot {
                    path: Some(nested.clone()),
                    root: Some(root.clone()),
                    recursive: true,
                    sort: Sort::Name,
                    descending: false,
                },
            ))
            .unwrap();
        let (_, source, locked) = worker
            .gallery_folder_rx
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        assert!(!locked);
        let crate::gallery::Source::Paths(paths) = source else {
            panic!("expected folder paths")
        };
        assert_eq!(paths.as_ref(), &vec![top.clone(), nested.clone()]);
        worker.tx.send((4, Command::Step(1))).unwrap();
        let after = worker
            .rx
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .result
            .unwrap();
        assert_eq!(after.root, root);
        assert_eq!(after.path, Some(nested));
        assert_eq!(after.total, 2);
    }
    #[test]
    fn private_gallery_filters_descendants_but_keeps_public_photos() {
        let directory = tempfile::tempdir().unwrap();
        let parent = directory.path().canonicalize().unwrap();
        let private = parent.join("private");
        let nested = private.join("nested");
        std::fs::create_dir_all(&nested).unwrap();
        let visible = parent.join("visible.png");
        let public = parent.join("public");
        std::fs::create_dir(&public).unwrap();
        let nested_visible = public.join("visible.png");
        std::fs::write(&visible, []).unwrap();
        std::fs::write(&nested_visible, []).unwrap();
        std::fs::write(nested.join("hidden.png"), []).unwrap();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            unlocked: false,
            folders: vec![private.clone()],
        }));
        let worker = Worker::new(egui::Context::default(), policy);
        worker
            .tx
            .send((
                1,
                Command::OpenFolder {
                    root: parent.clone(),
                    current: None,
                    recursive: true,
                    sort: Sort::Name,
                    descending: false,
                },
            ))
            .unwrap();
        let view = worker
            .rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .result
            .unwrap();
        assert_eq!(view.total, 2);
        // A lock clears the cached collection. Its gallery snapshot still
        // needs to respect the option to include public subfolders.
        worker.tx.send((2, Command::Clear)).unwrap();
        worker
            .rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .result
            .unwrap();

        for (root, expected_locked) in [(parent, false), (private, true)] {
            worker
                .tx
                .send((
                    3,
                    Command::GalleryFolderSnapshot {
                        path: None,
                        root: Some(root),
                        recursive: true,
                        sort: Sort::Name,
                        descending: false,
                    },
                ))
                .unwrap();
            let (_, source, locked) = worker
                .gallery_folder_rx
                .recv_timeout(Duration::from_secs(5))
                .unwrap();
            let crate::gallery::Source::Paths(paths) = source else {
                panic!("expected folder snapshot");
            };
            assert_eq!(locked, expected_locked);
            if locked {
                assert!(paths.is_empty());
            } else {
                assert_eq!(paths.len(), 2);
                assert!(paths.contains(&visible) && paths.contains(&nested_visible));
            }
        }
    }

    #[test]
    fn interrupted_exif_scan_keeps_folder_entries_and_resumes_unread_metadata() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["photo3.jpg", "photo1.jpg", "photo2.jpg"] {
            std::fs::write(dir.path().join(name), b"fixture").unwrap();
        }
        let policy = RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: true,
        });
        let cancelled = AtomicBool::new(false);
        let mut entries = scan_folder_recursive(
            dir.path(),
            &policy,
            &|| cancelled.load(Ordering::Relaxed),
            |_| {},
        )
        .unwrap();
        let requested = AtomicBool::new(true);
        let first = entries[0].path.clone();
        assert!(!read_folder_exif(
            &mut entries,
            || requested.load(Ordering::Acquire),
            |path| {
                assert_eq!(path, first);
                requested.store(false, Ordering::Release);
                Some(None)
            },
            |_| {}
        ));
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].exif, Some(None));
        assert!(entries[1..].iter().all(|entry| entry.exif.is_none()));
        sort_entries(&mut entries, Sort::Name, false);
        assert_eq!(entries[0].name, "photo1.jpg");
        requested.store(true, Ordering::Release);
        assert!(read_folder_exif(
            &mut entries,
            || requested.load(Ordering::Acquire),
            |path| {
                assert_ne!(path, first, "do not reread a file with no EXIF date");
                Some(Some(42))
            },
            |_| {}
        ));
        assert!(entries.iter().all(|entry| entry.exif.is_some()));
    }

    #[test]
    fn recursive_folder_reports_cancellation_even_when_filter_stops_walk() {
        let dir = tempfile::tempdir().unwrap();
        let policy = RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: true,
        });
        let cancel = AtomicBool::new(true);
        assert!(
            scan_folder_recursive(
                dir.path(),
                &policy,
                &|| cancel.load(Ordering::Relaxed),
                |_| {}
            )
            .is_err()
        );
        cancel.store(false, Ordering::Relaxed);
        for i in 0..256 {
            std::fs::write(dir.path().join(format!("{i:04}.jpg")), b"x").unwrap();
        }
        let result = scan_folder_recursive(
            dir.path(),
            &policy,
            &|| cancel.load(Ordering::Relaxed),
            |_| {
                cancel.store(true, Ordering::Relaxed);
            },
        );
        assert!(
            result.is_err(),
            "cancellation during walk must not produce a partial success"
        );
    }
    #[test]
    fn progress_reader_returns_individual_rows_and_accepts_new_generation() {
        let dir = tempfile::tempdir().unwrap();
        let roots: Vec<_> = ["a", "b"]
            .iter()
            .map(|name| {
                let root = dir.path().join(name);
                std::fs::create_dir(&root).unwrap();
                root
            })
            .collect();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        }));
        let (tx, rx) = mpsc::channel();
        let reader = ProgressReader::new(egui::Context::default(), policy, tx);
        reader.submit(42, &roots, &[]);
        let a = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let b = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!((a.0, a.1.len(), b.0, b.1.len()), (42, 1, 42, 1));
        assert_ne!(a.1[0].root, b.1[0].root);
        reader.submit(43, &[], &[]);
        reader.submit(44, &roots[..1], &[]);
        let result = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(result.0, 44);
    }
    #[test]
    fn playback_grid_worker_selects_distant_target_and_rejects_stale_click() {
        let dir = tempfile::tempdir().unwrap();
        let roots: Vec<_> = ["a", "b"]
            .into_iter()
            .map(|name| {
                let root = dir.path().join(name);
                std::fs::create_dir(&root).unwrap();
                for i in 0..4 {
                    std::fs::write(root.join(format!("{i}.jpg")), b"x").unwrap();
                }
                root.canonicalize().unwrap()
            })
            .collect();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        }));
        let worker = Worker::new(egui::Context::default(), policy);
        let sources = roots
            .iter()
            .cloned()
            .map(|root| SlideshowSource {
                root,
                weight: 1,
                ..Default::default()
            })
            .collect();
        worker
            .tx
            .send((
                1,
                Command::Mix {
                    fresh: false,
                    sources,
                    exif: false,
                    favorites: vec![],
                },
            ))
            .unwrap();
        worker
            .rx
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .result
            .unwrap();
        let page = |id, start| {
            loop {
                worker
                    .tx
                    .send((
                        id,
                        Command::PlaybackGrid {
                            start,
                            origin: 0,
                            count: 128,
                        },
                    ))
                    .unwrap();
                let reply = worker
                    .playback_grid_rx
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap();
                assert!(reply.error.is_none(), "{:?}", reply.error);
                if !reply.pending {
                    break reply;
                }
            }
        };
        let first = page(2, 0);
        let current = first.items[0].clone();
        let second = page(3, 128);
        let target = second
            .items
            .iter()
            .find(|p| p.offset == 200)
            .unwrap()
            .clone();
        worker
            .tx
            .send((
                4,
                Command::StepPlaybackGrid {
                    version: second.version,
                    current: current.clone(),
                    target: target.clone(),
                },
            ))
            .unwrap();
        let result = worker
            .rx
            .recv_timeout(Duration::from_secs(30))
            .unwrap()
            .result
            .unwrap();
        assert_eq!(
            (
                result.root,
                result.path,
                result.position,
                result.playback_warning
            ),
            (
                target.root.clone(),
                Some(target.path.clone()),
                target.position,
                None
            )
        );
        worker
            .tx
            .send((
                5,
                Command::StepPlaybackGrid {
                    version: second.version,
                    current,
                    target,
                },
            ))
            .unwrap();
        assert!(
            worker
                .rx
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .result
                .is_err()
        );
        // Read-only requests do not cancel the in-flight jump; the flag cancels it between steps.
        let first_jump = page(6, 0);
        let target = first_jump
            .items
            .iter()
            .find(|p| p.offset == 100)
            .unwrap()
            .clone();
        worker
            .tx
            .send((
                7,
                Command::StepPlaybackGrid {
                    version: first_jump.version,
                    current: first_jump.items[0].clone(),
                    target,
                },
            ))
            .unwrap();
        worker
            .tx
            .send((
                8,
                Command::PlaybackPreview {
                    before: 0,
                    after: 0,
                },
            ))
            .unwrap();
        assert!(
            worker
                .playback_preview_rx
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .result
                .is_err()
        );
        worker.cancel.store(true, Ordering::Relaxed);
        let canceled = worker
            .rx
            .recv_timeout(Duration::from_secs(30))
            .unwrap()
            .result
            .unwrap();
        assert!(canceled.playback_warning.is_some());
        // A previous cancellation must not poison the next explicitly started jump.
        let fresh = page(9, 0);
        let current = fresh.items[0].clone();
        let target = fresh
            .items
            .iter()
            .find(|p| p.offset == 100)
            .unwrap()
            .clone();
        worker
            .tx
            .send((
                10,
                Command::StepPlaybackGrid {
                    version: fresh.version,
                    current,
                    target: target.clone(),
                },
            ))
            .unwrap();
        let result = worker
            .rx
            .recv_timeout(Duration::from_secs(30))
            .unwrap()
            .result
            .unwrap();
        assert_eq!(
            (result.path, result.position, result.playback_warning),
            (Some(target.path), target.position, None)
        );
        let current = page(11, 0).items[0].clone();
        let previous = loop {
            worker
                .tx
                .send((
                    12,
                    Command::PlaybackGrid {
                        start: 0,
                        origin: 128,
                        count: 128,
                    },
                ))
                .unwrap();
            let reply = worker
                .playback_grid_rx
                .recv_timeout(Duration::from_secs(10))
                .unwrap();
            assert!(reply.error.is_none(), "{:?}", reply.error);
            if !reply.pending {
                break reply;
            }
        };
        let target = previous
            .items
            .iter()
            .find(|p| p.offset == -100)
            .unwrap()
            .clone();
        worker
            .tx
            .send((
                13,
                Command::StepPlaybackGrid {
                    version: previous.version,
                    current,
                    target: target.clone(),
                },
            ))
            .unwrap();
        let result = worker
            .rx
            .recv_timeout(Duration::from_secs(30))
            .unwrap()
            .result
            .unwrap();
        assert_eq!(
            (
                result.root,
                result.path,
                result.position,
                result.playback_warning
            ),
            (target.root, Some(target.path), target.position, None)
        );
    }
    #[test]
    fn preview_step_rejects_stale_version_then_advances_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for i in 0..4 {
            std::fs::write(root.join(format!("{i}.jpg")), b"x").unwrap();
        }
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        }));
        let worker = Worker::new(egui::Context::default(), policy);
        worker
            .tx
            .send((1, Command::Open(root.clone(), Sort::Name, false, false)))
            .unwrap();
        worker
            .rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .result
            .unwrap();
        worker
            .tx
            .send((
                2,
                Command::PlaybackPreview {
                    before: 0,
                    after: 2,
                },
            ))
            .unwrap();
        let first = worker
            .playback_preview_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        let first_preview = first.result.unwrap();
        let original = first_preview.photos[first_preview.current_index].clone();
        let target = first_preview.photos[first_preview.current_index + 2].clone();
        worker.tx.send((3, Command::Step(1))).unwrap();
        let current = worker
            .rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .result
            .unwrap()
            .path;
        worker
            .tx
            .send((
                4,
                Command::StepPreview {
                    version: first.version,
                    current: original,
                    target,
                },
            ))
            .unwrap();
        assert!(
            worker
                .rx
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .result
                .is_err()
        );
        worker
            .tx
            .send((
                5,
                Command::PlaybackPreview {
                    before: 0,
                    after: 2,
                },
            ))
            .unwrap();
        let second = worker
            .playback_preview_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        let preview = second.result.unwrap();
        assert_eq!(
            Some(preview.photos[preview.current_index].path.clone()),
            current
        );
        let target = preview.photos[preview.current_index + 2].clone();
        worker
            .tx
            .send((
                6,
                Command::StepPreview {
                    version: second.version,
                    current: preview.photos[preview.current_index].clone(),
                    target: target.clone(),
                },
            ))
            .unwrap();
        let view = worker
            .rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .result
            .unwrap();
        assert_eq!(view.path, Some(target.path));
    }
}
