//! Mixed slideshow scheduling. All catalog and filesystem operations belong on the library worker.
use crate::localization::text as tr;
use crate::{
    catalog::{Catalog, CatalogOrder},
    privacy::PrivacySnapshot,
    settings::SlideshowSource,
    slideshow_options::SlideshowOrder,
};
use anyhow::{Context, Result, bail};
use std::{
    collections::{VecDeque, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    io::Write,
    path::{Path, PathBuf},
    sync::{
        RwLock,
        atomic::{AtomicBool, Ordering},
    },
};

#[cfg(feature = "gui")]
pub(crate) fn all_sources_locked(
    sources: &[SlideshowSource],
    policy: &RwLock<PrivacySnapshot>,
) -> bool {
    !sources.is_empty()
        && policy.read().is_ok_and(|policy| {
            sources
                .iter()
                .all(|source| policy.locked_root_for(&source.root).is_some())
        })
}

#[cfg(not(test))]
fn cursor_directory() -> PathBuf {
    crate::settings::Settings::path()
        .parent()
        .unwrap()
        .to_path_buf()
}
#[cfg(test)]
thread_local! {
    static TEST_CURSOR_DIR: tempfile::TempDir = tempfile::tempdir().unwrap();
}
#[cfg(test)]
fn cursor_directory() -> PathBuf {
    TEST_CURSOR_DIR.with(|dir| dir.path().to_path_buf())
}
fn cursor_path(root: &Path) -> PathBuf {
    let mut h = DefaultHasher::new();
    root.hash(&mut h);
    cursor_directory().join(format!("cursor-{:016x}.json", h.finish()))
}
// Keep numeric cursors readable. Mixed random playback also saves its weighted
// round in the same atomic replacement as the position it just consumed.
#[derive(serde::Deserialize, serde::Serialize)]
#[serde(untagged)]
enum StoredCursor {
    Mixed { position: u64, round: ResumeRound },
    Position(u64),
}

#[derive(serde::Deserialize, serde::Serialize)]
struct ResumeRound {
    configuration: u64,
    sequence: u64,
    positions: Vec<Option<u64>>,
    scores: Vec<i64>,
}

fn read_cursor(root: &Path) -> Option<StoredCursor> {
    serde_json::from_slice(&std::fs::read(cursor_path(root)).ok()?).ok()
}

pub fn load_cursor(root: &Path) -> Option<u64> {
    read_cursor(root).map(|cursor| match cursor {
        StoredCursor::Mixed { position, .. } | StoredCursor::Position(position) => position,
    })
}

pub fn save_cursor(root: &Path, pos: u64) -> Result<()> {
    write_cursor(root, &StoredCursor::Position(pos))
}

fn write_cursor(root: &Path, cursor: &StoredCursor) -> Result<()> {
    let path = cursor_path(root);
    let dir = path.parent().context("Cursor needs a parent directory")?;
    std::fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(&serde_json::to_vec(cursor)?)?;
    file.as_file().sync_all()?;
    persist_cursor(file, &path)
}

// Windows replacement may briefly be denied by another file-system participant.
// Keep the original temporary file and destination intact while retrying only
// the observed access/sharing failures, with a strictly bounded total wait.
fn persist_cursor(file: tempfile::NamedTempFile, path: &Path) -> Result<()> {
    crate::files::persist_replacing(file, path, || Ok(()))
}
pub fn clear_cursor(root: &Path) -> Result<()> {
    match std::fs::remove_file(cursor_path(root)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}
fn allowed(policy: &RwLock<PrivacySnapshot>, path: &Path) -> bool {
    crate::privacy::allows_worker(policy, path)
}
struct Source {
    root: PathBuf,
    db: Catalog,
    weight: u32,
    score: i64,
    reverse_score: i64,
    reverse_frontier: Option<u64>,
    last: Option<u64>,
    order: SlideshowOrder,
    descending: bool,
}

fn next_source_position(last: Option<u64>, len: u64, repeat: bool) -> u64 {
    if len == 0 {
        return 0;
    }
    if repeat {
        last.map(|n| (n % len + 1) % len).unwrap_or(0)
    } else {
        last.map(|n| n.saturating_add(1).min(len)).unwrap_or(0)
    }
}

fn apply_order(
    db: &mut Catalog,
    root: &Path,
    last: &mut Option<u64>,
    order: SlideshowOrder,
    descending: bool,
    reshuffle: bool,
) -> Result<bool> {
    anyhow::ensure!(
        !reshuffle || order == SlideshowOrder::Random,
        tr("only-random-order-can-be-reshuffled")
    );
    let previous = last.map(|position| db.get(position)).transpose()?.flatten();
    let changed = if reshuffle {
        db.reorder(CatalogOrder::Shuffle, descending)?;
        true
    } else if let Some(order) = order.catalog_order() {
        db.ensure_order(order, descending)?
    } else {
        false
    };
    if changed {
        *last = if reshuffle {
            None
        } else {
            previous
                .as_ref()
                .map(|path| db.position_of(path))
                .transpose()?
                .flatten()
        };
        if let Some(position) = *last {
            save_cursor(root, position)?;
        } else {
            clear_cursor(root)?;
        }
    }
    Ok(changed)
}

/// Apply a stored per-folder rule without advancing the saved source cursor.
pub fn configure_order(
    db: &mut Catalog,
    root: &Path,
    order: SlideshowOrder,
    descending: bool,
    reshuffle: bool,
) -> Result<bool> {
    apply_order(
        db,
        root,
        &mut load_cursor(root),
        order,
        descending,
        reshuffle,
    )
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Photo {
    root: PathBuf,
    path: PathBuf,
    position: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceProgress {
    pub root: PathBuf,
    pub total: Option<u64>,
    pub position: u64,
}
impl SourceProgress {
    pub fn new(root: PathBuf, total: Option<u64>, cursor: Option<u64>) -> Self {
        let position = cursor.map(|n| n.saturating_add(1)).unwrap_or(0);
        Self {
            root,
            total,
            position: total.map_or(position, |n| position.min(n)),
        }
    }
    pub fn display_position(&self) -> u64 {
        if self.total.is_some_and(|total| total > 0) {
            self.position.max(1)
        } else {
            self.position
        }
    }
    pub fn remaining(&self) -> Option<u64> {
        self.total.map(|total| total.saturating_sub(self.position))
    }
}
pub struct MixedView {
    pub source_progress: Vec<SourceProgress>,
    pub path: Option<PathBuf>,
    pub next: Vec<PathBuf>,
    pub total: u64,
    pub collection_total: u64,
    pub position: u64,
    pub root: PathBuf,
}
// Spill replay entries to a temporary on-disk queue when moving backward beyond
// the bounded in-memory window. Its lifetime is the slideshow session only.
struct ReplayQueue {
    db: rusqlite::Connection,
    _file: std::sync::Arc<tempfile::NamedTempFile>,
    front: i64,
    back: i64,
}
impl ReplayQueue {
    fn new() -> Result<Self> {
        let file = tempfile::NamedTempFile::new()?;
        let db = rusqlite::Connection::open(file.path())?;
        db.execute_batch("PRAGMA journal_mode=MEMORY; PRAGMA synchronous=OFF; PRAGMA cache_size=-256; CREATE TABLE replay (id INTEGER PRIMARY KEY, photo BLOB NOT NULL)")?;
        Ok(Self {
            _file: std::sync::Arc::new(file),
            db,
            front: 0,
            back: 0,
        })
    }
    fn push_front(&mut self, photo: &Photo) -> Result<()> {
        let front = self.front - 1;
        self.db.execute(
            "INSERT INTO replay VALUES (?1, ?2)",
            rusqlite::params![front, serde_json::to_vec(photo)?],
        )?;
        self.front = front;
        Ok(())
    }
    fn pop_front(&mut self) -> Result<Option<Photo>> {
        if self.front == self.back {
            return Ok(None);
        }
        let bytes: Vec<u8> = self.db.query_row(
            "SELECT photo FROM replay WHERE id=?1",
            [self.front],
            |row| row.get(0),
        )?;
        let photo = serde_json::from_slice(&bytes)?;
        self.db
            .execute("DELETE FROM replay WHERE id=?1", [self.front])?;
        self.front += 1;
        Ok(Some(photo))
    }
}
/// An exact relative playback position, not the browsing order of source indexes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewPhoto {
    pub path: PathBuf,
    pub root: PathBuf,
    pub position: u64,
    pub offset: i32,
}
#[derive(Clone, Debug)]
pub struct PlaybackPreview {
    pub photos: Vec<PreviewPhoto>,
    pub current_index: usize,
    pub truncated: bool,
}
impl PreviewPhoto {
    fn from_photo(photo: &Photo, offset: i32) -> Self {
        Self {
            path: photo.path.clone(),
            root: photo.root.clone(),
            position: photo.position,
            offset,
        }
    }
}
pub(crate) struct PreviewBudget {
    started: std::time::Instant,
    used: usize,
    pub truncated: bool,
    cancel: Option<(std::sync::Arc<std::sync::atomic::AtomicU64>, u64)>,
}
impl PreviewBudget {
    pub fn new() -> Self {
        Self {
            started: std::time::Instant::now(),
            used: 0,
            truncated: false,
            cancel: None,
        }
    }
    pub(crate) fn worker(cancel: std::sync::Arc<std::sync::atomic::AtomicU64>, id: u64) -> Self {
        let mut budget = Self::new();
        budget.cancel = Some((cancel, id));
        budget
    }
    pub fn take(&mut self) -> bool {
        let stop = if let Some((generation, id)) = &self.cancel {
            self.used >= 4096 || generation.load(Ordering::Acquire) != *id
        } else {
            self.used >= 512 || self.started.elapsed() >= std::time::Duration::from_millis(20)
        };
        if stop {
            self.truncated = true;
            return false;
        }
        self.used += 1;
        true
    }
}
fn visible_photo(photo: &Photo, policy: &RwLock<PrivacySnapshot>) -> bool {
    allowed(policy, &photo.root) && allowed(policy, &photo.path) && photo.path.is_file()
}
#[derive(Clone)]
struct GridRound {
    eligible: Vec<usize>,
    source_next: usize,
    winner: Option<usize>,
    scanned: u64,
}
#[derive(Clone)]
struct GridCursor {
    next_index: u64,
    history_next: usize,
    replay_next: i64,
    scores: Vec<i64>,
    last: Vec<Option<u64>>,
    round: Option<GridRound>,
}
#[derive(Clone)]
struct ReverseRound {
    source_next: usize,
    scanned: u64,
    candidates: Vec<(usize, u64, PathBuf)>,
}
#[derive(Clone)]
struct ReverseCursor {
    next_index: u64,
    history_next: usize,
    scores: Vec<i64>,
    // Position and whether that position itself is the first candidate.
    frontier: Vec<Option<(u64, bool)>>,
    round: Option<ReverseRound>,
}
struct ReversePlanner {
    cursor: ReverseCursor,
    initial: ReverseCursor,
    checkpoints: VecDeque<ReverseCursor>,
    cache: VecDeque<PreviewPhoto>,
    known_end: u64,
}
// Prepared galleries and the visible thumbnail batch share one bounded window.
// A smaller playback grid retains only its usual eight pages.
pub(crate) const MAX_GRID_WINDOW: usize = 40 * 128;
const DEFAULT_GRID_WINDOW: usize = 8 * 128;

/// Session-local bounded continuation; dropped on every library mutation.
pub(crate) struct PlaybackGridPlanner {
    cursor: GridCursor,
    initial: GridCursor,
    checkpoints: VecDeque<GridCursor>,
    cache: VecDeque<PreviewPhoto>,
    known_end: u64,
    current: PreviewPhoto,
    cache_limit: usize,
    reverse: Option<ReversePlanner>,
}
pub(crate) struct PlaybackGridPage {
    pub known_end: u64,
    pub backward_limit: Option<u64>,
    pub items: Vec<PreviewPhoto>,
    pub pending: bool,
    pub truncated: bool,
    pub complete: bool,
}
impl PlaybackGridPlanner {
    /// A bounded signed window around the initial photo. Negative offsets use
    /// the independent reverse cursor; the live session is never advanced.
    pub(crate) fn window(
        &mut self,
        mix: &MixedSlideshow,
        start: i64,
        count: usize,
        policy: &RwLock<PrivacySnapshot>,
    ) -> Result<PlaybackGridPage> {
        let count = count.clamp(1, MAX_GRID_WINDOW);
        self.cache_limit = count.max(DEFAULT_GRID_WINDOW);
        let end = start + count as i64;
        anyhow::ensure!(
            start >= -(i32::MAX as i64) + 1024 && end <= i32::MAX as i64 - 1024,
            tr("the-requested-position-is-too-far-away")
        );
        let mut items = Vec::new();
        let (mut pending, mut truncated, mut complete) = (false, false, false);
        let mut backward_limit = None;
        if start < 0 {
            let first = (-end.min(0) + 1) as u64;
            let limit = (-start + 1) as u64;
            for distance in (first..limit).step_by(128) {
                let page = self.backward_page(
                    mix,
                    distance,
                    ((limit - distance) as usize).min(128),
                    policy,
                )?;
                pending |= page.pending;
                truncated |= page.truncated;
                items.extend(page.items);
                if page.complete {
                    backward_limit = Some(page.known_end.saturating_sub(1));
                }
                if pending || truncated || page.complete {
                    break;
                }
            }
        }
        if end > 0 && !truncated {
            for offset in (start.max(0) as u64..end as u64).step_by(128) {
                let page = self.page(
                    mix,
                    offset,
                    ((end as u64 - offset) as usize).min(128),
                    policy,
                )?;
                pending |= page.pending;
                truncated |= page.truncated;
                complete = page.complete;
                items.extend(page.items);
                if pending || truncated {
                    break;
                }
            }
        }
        items.sort_by_key(|p| p.offset);
        items.dedup_by_key(|p| p.offset);
        // A short reverse page can mean we reached the beginning. Only the
        // cursors can tell whether another time slice can produce more items.
        Ok(PlaybackGridPage {
            known_end: self.known_after(),
            backward_limit,
            items,
            pending,
            truncated,
            complete,
        })
    }
    pub fn new(mix: &MixedSlideshow, policy: &RwLock<PrivacySnapshot>) -> Result<Self> {
        let photo = mix
            .history
            .get(mix.index)
            .context(tr("the-slideshow-contains-no-photos"))?;
        anyhow::ensure!(
            visible_photo(photo, policy),
            tr("the-current-photo-is-unavailable")
        );
        let cursor = GridCursor {
            next_index: 1,
            history_next: mix.index + 1,
            replay_next: mix.replay.as_ref().map_or(0, |r| r.front),
            scores: mix.sources.iter().map(|s| s.score).collect(),
            last: mix.sources.iter().map(|s| s.last).collect(),
            round: None,
        };
        let current = PreviewPhoto::from_photo(photo, 0);
        Ok(Self {
            initial: cursor.clone(),
            cursor,
            checkpoints: VecDeque::new(),
            cache: VecDeque::from([current.clone()]),
            known_end: 1,
            current,
            cache_limit: DEFAULT_GRID_WINDOW,
            reverse: None,
        })
    }
    fn next(
        &mut self,
        mix: &MixedSlideshow,
        policy: &RwLock<PrivacySnapshot>,
        budget: &mut PreviewBudget,
    ) -> Result<Option<PreviewPhoto>> {
        while self.cursor.history_next < mix.history.len() {
            if !budget.take() {
                return Ok(None);
            }
            let photo = &mix.history[self.cursor.history_next];
            self.cursor.history_next += 1;
            if visible_photo(photo, policy) {
                return Ok(Some(PreviewPhoto::from_photo(
                    photo,
                    self.cursor.next_index as i32,
                )));
            }
        }
        if let Some(queue) = &mix.replay {
            while self.cursor.replay_next < queue.back {
                if !budget.take() {
                    return Ok(None);
                }
                let bytes: Vec<u8> = queue.db.query_row(
                    "SELECT photo FROM replay WHERE id=?1",
                    [self.cursor.replay_next],
                    |r| r.get(0),
                )?;
                self.cursor.replay_next += 1;
                let photo: Photo = serde_json::from_slice(&bytes)?;
                if mix.sources.iter().any(|s| s.root == photo.root) && visible_photo(&photo, policy)
                {
                    return Ok(Some(PreviewPhoto::from_photo(
                        &photo,
                        self.cursor.next_index as i32,
                    )));
                }
            }
        }
        if self.cursor.round.is_none() {
            self.cursor.round = Some(GridRound {
                eligible: vec![],
                source_next: 0,
                winner: None,
                scanned: 0,
            });
        }
        let round = self.cursor.round.as_mut().unwrap();
        while round.source_next < mix.sources.len() {
            let i = round.source_next;
            let source = &mix.sources[i];
            if source.weight > 0
                && !source.db.is_empty()
                && (mix.repeat
                    || next_source_position(self.cursor.last[i], source.db.len(), false)
                        < source.db.len())
            {
                if !budget.take() {
                    return Ok(None);
                }
                if allowed(policy, &source.root) {
                    round.eligible.push(i);
                }
            }
            round.source_next += 1;
        }
        let (winner, pos, path) = loop {
            if round.winner.is_none() {
                round.winner = round.eligible.iter().copied().max_by(|&a, &b| {
                    (self.cursor.scores[a] + mix.sources[a].weight as i64)
                        .cmp(&(self.cursor.scores[b] + mix.sources[b].weight as i64))
                        .then_with(|| b.cmp(&a))
                });
                round.scanned = 0;
            }
            let Some(winner) = round.winner else {
                return Ok(None);
            };
            let source = &mix.sources[winner];
            let len = source.db.len();
            let start = next_source_position(self.cursor.last[winner], len, mix.repeat);
            let count = if mix.repeat {
                len
            } else {
                len.saturating_sub(start)
            };
            let mut found = None;
            while round.scanned < count {
                if !budget.take() {
                    return Ok(None);
                }
                let pos = (start + round.scanned) % len;
                round.scanned += 1;
                match source.db.get(pos) {
                    Ok(Some(path)) if allowed(policy, &path) && path.is_file() => {
                        found = Some((pos, path));
                        break;
                    }
                    Err(_) => {
                        round.scanned = len;
                        break;
                    }
                    _ => {}
                }
            }
            if let Some((pos, path)) = found {
                break (winner, pos, path);
            }
            round.eligible.retain(|i| *i != winner);
            round.winner = None;
        };
        let sum: i64 = round
            .eligible
            .iter()
            .map(|i| mix.sources[*i].weight as i64)
            .sum();
        for i in &round.eligible {
            self.cursor.scores[*i] += mix.sources[*i].weight as i64;
        }
        self.cursor.scores[winner] -= sum;
        self.cursor.last[winner] = Some(pos);
        self.cursor.round = None;
        Ok(Some(PreviewPhoto {
            path,
            root: mix.sources[winner].root.clone(),
            position: pos,
            offset: self.cursor.next_index as i32,
        }))
    }
    pub fn contains(&self, target: &PreviewPhoto) -> bool {
        self.cache.iter().any(|photo| photo == target)
            || self
                .reverse
                .as_ref()
                .is_some_and(|reverse| reverse.cache.iter().any(|photo| photo == target))
    }
    pub fn known_after(&self) -> u64 {
        self.known_end
    }
    pub fn backward_page(
        &mut self,
        mix: &MixedSlideshow,
        start: u64,
        count: usize,
        policy: &RwLock<PrivacySnapshot>,
    ) -> Result<PlaybackGridPage> {
        anyhow::ensure!(
            start >= 1 && start <= i32::MAX as u64 - 128,
            tr("the-requested-position-is-too-far-away")
        );
        let reverse = self.reverse.get_or_insert_with(|| {
            let cursor = ReverseCursor {
                next_index: 1,
                history_next: mix.index,
                scores: mix.sources.iter().map(|s| s.reverse_score).collect(),
                frontier: mix
                    .sources
                    .iter()
                    .map(|s| {
                        mix.history
                            .iter()
                            .find(|p| p.root == s.root)
                            .map(|p| p.position)
                            .or(s.reverse_frontier)
                            .map(|p| (p, false))
                            .or_else(|| s.last.map(|p| (p, true)))
                            .or_else(|| {
                                (mix.repeat && !s.db.is_empty()).then(|| (s.db.len() - 1, true))
                            })
                    })
                    .collect(),
                round: None,
            };
            ReversePlanner {
                initial: cursor.clone(),
                cursor,
                checkpoints: VecDeque::new(),
                cache: VecDeque::new(),
                known_end: 1,
            }
        });
        let count = count.clamp(1, 128);
        let requested_end = start + count as u64;
        let cache_start = reverse
            .cache
            .front()
            .map_or(reverse.cursor.next_index, |p| (-p.offset) as u64);
        if start < cache_start {
            reverse.cursor = reverse
                .checkpoints
                .iter()
                .rev()
                .find(|c| c.next_index <= start)
                .cloned()
                .unwrap_or_else(|| reverse.initial.clone());
            reverse.cache.clear();
        }
        let mut budget = PreviewBudget::new();
        let mut made = 0;
        let mut complete = false;
        while reverse.cursor.next_index < requested_end && made < 128 {
            let Some(photo) = reverse.next(mix, policy, &mut budget)? else {
                complete = !budget.truncated;
                break;
            };
            reverse.cache.push_back(photo);
            while reverse.cache.len() > self.cache_limit {
                reverse.cache.pop_front();
            }
            reverse.cursor.next_index += 1;
            reverse.known_end = reverse.known_end.max(reverse.cursor.next_index);
            made += 1;
            if reverse.cursor.next_index.is_multiple_of(128)
                && reverse
                    .checkpoints
                    .back()
                    .is_none_or(|c| c.next_index < reverse.cursor.next_index)
            {
                reverse.checkpoints.push_back(reverse.cursor.clone());
                while reverse.checkpoints.len() > 16 {
                    reverse.checkpoints.pop_front();
                }
            }
        }
        let items = reverse
            .cache
            .iter()
            .filter(|p| {
                let distance = (-p.offset) as u64;
                distance >= start && distance < requested_end
            })
            .cloned()
            .collect::<Vec<_>>();
        let pending = !complete && items.len() < count && (made > 0 || budget.used > 0);
        Ok(PlaybackGridPage {
            known_end: reverse.known_end,
            backward_limit: None,
            items,
            pending,
            truncated: budget.truncated && budget.used == 0,
            complete,
        })
    }
    pub fn page(
        &mut self,
        mix: &MixedSlideshow,
        start: u64,
        count: usize,
        policy: &RwLock<PrivacySnapshot>,
    ) -> Result<PlaybackGridPage> {
        let count = count.clamp(1, 128);
        anyhow::ensure!(
            start <= i32::MAX as u64 - 128,
            tr("the-requested-position-is-too-far-away")
        );
        let requested_end = start.saturating_add(count as u64);
        let cache_start = self
            .cache
            .front()
            .map_or(self.cursor.next_index, |p| p.offset as u64);
        if start < cache_start {
            self.cursor = self
                .checkpoints
                .iter()
                .rev()
                .find(|c| c.next_index <= start)
                .cloned()
                .unwrap_or_else(|| self.initial.clone());
            self.cache.clear();
            if self.cursor.next_index == 1 {
                self.cache.push_back(self.current.clone());
            }
        }
        let mut budget = PreviewBudget::new();
        let mut made = 0usize;
        let mut complete = false;
        while self.cursor.next_index < requested_end && made < 128 {
            let Some(photo) = self.next(mix, policy, &mut budget)? else {
                complete = !budget.truncated;
                break;
            };
            self.cache.push_back(photo);
            while self.cache.len() > self.cache_limit {
                self.cache.pop_front();
            }
            self.cursor.next_index += 1;
            self.known_end = self.known_end.max(self.cursor.next_index);
            made += 1;
            if self.cursor.next_index.is_multiple_of(128)
                && self
                    .checkpoints
                    .back()
                    .is_none_or(|c| c.next_index < self.cursor.next_index)
            {
                self.checkpoints.push_back(self.cursor.clone());
                while self.checkpoints.len() > 16 {
                    self.checkpoints.pop_front();
                }
            }
        }
        let items = self
            .cache
            .iter()
            .filter(|p| (p.offset as u64) >= start && (p.offset as u64) < requested_end)
            .cloned()
            .collect::<Vec<_>>();
        let pending = !complete && items.len() < count && (made > 0 || budget.used > 0);
        Ok(PlaybackGridPage {
            known_end: self.known_end,
            backward_limit: None,
            items,
            pending,
            truncated: budget.truncated && budget.used == 0,
            complete,
        })
    }
}
impl ReversePlanner {
    fn next(
        &mut self,
        mix: &MixedSlideshow,
        policy: &RwLock<PrivacySnapshot>,
        budget: &mut PreviewBudget,
    ) -> Result<Option<PreviewPhoto>> {
        while self.cursor.history_next > 0 {
            if !budget.take() {
                return Ok(None);
            }
            self.cursor.history_next -= 1;
            let photo = &mix.history[self.cursor.history_next];
            if visible_photo(photo, policy) {
                return Ok(Some(PreviewPhoto::from_photo(
                    photo,
                    -(self.cursor.next_index as i32),
                )));
            }
        }
        let round = self.cursor.round.get_or_insert_with(|| ReverseRound {
            source_next: 0,
            scanned: 0,
            candidates: Vec::new(),
        });
        while round.source_next < mix.sources.len() {
            let i = round.source_next;
            let source = &mix.sources[i];
            let len = source.db.len();
            if len == 0 || source.weight == 0 || self.cursor.frontier[i].is_none() {
                round.source_next += 1;
                continue;
            }
            if !budget.take() {
                return Ok(None);
            }
            if !allowed(policy, &source.root) {
                round.source_next += 1;
                continue;
            }
            let (frontier, include) = self.cursor.frontier[i].unwrap();
            if !mix.repeat && !include && frontier == 0 {
                round.source_next += 1;
                round.scanned = 0;
                continue;
            }
            let start = if include {
                frontier % len
            } else {
                (frontier % len + len - 1) % len
            };
            let count = if mix.repeat { len } else { start + 1 };
            while round.scanned < count {
                if !budget.take() {
                    return Ok(None);
                }
                let pos = (start + len - round.scanned) % len;
                round.scanned += 1;
                if let Some(path) = source.db.get(pos)?
                    && allowed(policy, &path)
                    && path.is_file()
                {
                    round.candidates.push((i, pos, path));
                    break;
                }
            }
            round.source_next += 1;
            round.scanned = 0;
        }
        let Some(winner) = round
            .candidates
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| {
                (self.cursor.scores[a.0] + mix.sources[a.0].weight as i64)
                    .cmp(&(self.cursor.scores[b.0] + mix.sources[b.0].weight as i64))
                    .then_with(|| b.0.cmp(&a.0))
            })
            .map(|(i, _)| i)
        else {
            return Ok(None);
        };
        let sum: i64 = round
            .candidates
            .iter()
            .map(|c| mix.sources[c.0].weight as i64)
            .sum();
        for (i, _, _) in &round.candidates {
            self.cursor.scores[*i] += mix.sources[*i].weight as i64;
        }
        let (i, position, path) = round.candidates.swap_remove(winner);
        self.cursor.scores[i] -= sum;
        self.cursor.frontier[i] = Some((position, false));
        self.cursor.round = None;
        Ok(Some(PreviewPhoto {
            path,
            root: mix.sources[i].root.clone(),
            position,
            offset: -(self.cursor.next_index as i32),
        }))
    }
}
pub struct MixedSlideshow {
    repeat: bool,
    resume_sequence: u64,
    source_aliases: Vec<(PathBuf, PathBuf)>,
    sources: Vec<Source>,
    history: VecDeque<Photo>,
    index: usize,
    replay: Option<ReplayQueue>,
}
// The snapshot contains only bounded history and connection descriptors. Opening
// catalogs and replay is deferred to the preview worker, away from the actor.
type PreviewSourceSnapshot = (
    PathBuf,
    PathBuf,
    u32,
    i64,
    i64,
    Option<u64>,
    Option<u64>,
    SlideshowOrder,
    bool,
);
pub(crate) struct MixedPreviewSnapshot {
    repeat: bool,
    source_aliases: Vec<(PathBuf, PathBuf)>,
    sources: Vec<PreviewSourceSnapshot>,
    history: VecDeque<Photo>,
    index: usize,
    replay: Option<(std::sync::Arc<tempfile::NamedTempFile>, i64, i64)>,
}
impl MixedPreviewSnapshot {
    pub(crate) fn open(self) -> Result<MixedSlideshow> {
        let mut sources = Vec::with_capacity(self.sources.len());
        for (root, path, weight, score, reverse_score, reverse_frontier, last, order, descending) in
            self.sources
        {
            let db = Catalog::open_read_only_at(&root, &path)?;
            sources.push(Source {
                root,
                db,
                weight,
                score,
                reverse_score,
                reverse_frontier,
                last,
                order,
                descending,
            });
        }
        let replay = self
            .replay
            .map(|(file, front, back)| -> Result<ReplayQueue> {
                let db = rusqlite::Connection::open_with_flags(
                    file.path(),
                    rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
                        | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
                )?;
                Ok(ReplayQueue {
                    db,
                    _file: file,
                    front,
                    back,
                })
            })
            .transpose()?;
        Ok(MixedSlideshow {
            repeat: self.repeat,
            resume_sequence: 0,
            source_aliases: self.source_aliases,
            sources,
            history: self.history,
            index: self.index,
            replay,
        })
    }
}
impl MixedSlideshow {
    fn has_random_mix(&self) -> bool {
        self.sources.len() > 1
            && self
                .sources
                .iter()
                .any(|source| source.order == SlideshowOrder::Random)
    }

    fn resume_configuration(&self) -> u64 {
        let mut hash = DefaultHasher::new();
        self.repeat.hash(&mut hash);
        for source in &self.sources {
            source.root.hash(&mut hash);
            source.weight.hash(&mut hash);
            std::mem::discriminant(&source.order).hash(&mut hash);
            source.descending.hash(&mut hash);
        }
        hash.finish()
    }

    fn restore_weighted_round(&mut self) {
        if !self.has_random_mix() {
            return;
        }
        let configuration = self.resume_configuration();
        let mut recent = None;
        for source in &self.sources {
            if let Some(StoredCursor::Mixed { round, .. }) = read_cursor(&source.root) {
                self.resume_sequence = self.resume_sequence.max(round.sequence);
                // A manual reset, reorder, rescan, or another window may have
                // changed a source cursor. Never apply an older round to it.
                if round.configuration == configuration
                    && round
                        .positions
                        .iter()
                        .copied()
                        .eq(self.sources.iter().map(|s| s.last))
                    && round.scores.len() == self.sources.len()
                    && round
                        .scores
                        .iter()
                        .all(|score| score.unsigned_abs() <= i64::MAX as u64 / 2)
                    && recent
                        .as_ref()
                        .is_none_or(|old: &ResumeRound| old.sequence < round.sequence)
                {
                    recent = Some(round);
                }
            }
        }
        if let Some(round) = recent {
            for (source, score) in self.sources.iter_mut().zip(round.scores) {
                source.score = score;
            }
        }
    }

    pub fn set_repeat(&mut self, repeat: bool) {
        self.repeat = repeat;
    }
    /// Pure endpoint evidence; no catalog scan or filesystem access on the UI path.
    pub fn boundary_flags(&self) -> (bool, bool) {
        if self.repeat {
            return (false, false);
        }
        let backward = self.index == 0
            && self.sources.iter().all(|source| {
                if source.weight == 0 || source.db.is_empty() {
                    return true;
                }
                let first = self
                    .history
                    .iter()
                    .find(|p| p.root == source.root)
                    .map(|p| p.position)
                    .or(source.reverse_frontier);
                match first {
                    Some(pos) => pos == 0,
                    None => source.last.is_none(),
                }
            });
        let forward = self.index + 1 >= self.history.len()
            && self.replay.as_ref().is_none_or(|q| q.front == q.back)
            && self.sources.iter().all(|s| {
                s.weight == 0 || s.db.is_empty() || s.last.is_some_and(|pos| pos >= s.db.len() - 1)
            });
        (backward, forward)
    }
    fn finished_photo(&self, policy: &RwLock<PrivacySnapshot>) -> Option<Photo> {
        if self.repeat
            || self.sources.iter().any(|source| {
                source.weight > 0
                    && next_source_position(source.last, source.db.len(), false) < source.db.len()
            })
        {
            return None;
        }
        self.sources.iter().rev().find_map(|source| {
            let position = source.last?;
            let path = source.db.get(position).ok()??;
            (source.weight > 0
                && allowed(policy, &source.root)
                && allowed(policy, &path)
                && path.is_file())
            .then(|| Photo {
                root: source.root.clone(),
                path,
                position,
            })
        })
    }
    /// Prepare the first weighted round using existing indexes only. No scan,
    /// index writes or saved cursor changes are allowed while browsing setup.
    #[cfg(test)]
    pub(crate) fn prepare(
        specs: Vec<SlideshowSource>,
        policy: &RwLock<PrivacySnapshot>,
    ) -> Result<Self> {
        Self::prepare_with_repeat(specs, policy, true)
    }
    pub(crate) fn prepare_with_repeat(
        specs: Vec<SlideshowSource>,
        policy: &RwLock<PrivacySnapshot>,
        repeat: bool,
    ) -> Result<Self> {
        let mut mix = Self {
            repeat,
            resume_sequence: 0,
            source_aliases: vec![],
            sources: vec![],
            history: VecDeque::new(),
            index: 0,
            replay: None,
        };
        for spec in specs.into_iter().filter(|s| s.enabled && s.weight > 0) {
            if !allowed(policy, &spec.root) {
                continue;
            }
            let Ok(root) = spec.root.canonicalize() else {
                continue;
            };
            if !allowed(policy, &root) || mix.sources.iter().any(|s| s.root == root) {
                continue;
            }
            let Ok(mut db) = Catalog::open_read_only_at(
                &root,
                &crate::catalog::existing_index_path(root.as_ref()),
            ) else {
                continue;
            };
            let mut last = load_cursor(&root);
            if let Some(order) = spec.order.catalog_order() {
                let previous = last.map(|pos| db.get(pos)).transpose()?.flatten();
                db.preview_order(order, spec.descending)?;
                last = previous
                    .as_ref()
                    .map(|path| db.position_of(path))
                    .transpose()?
                    .flatten();
            }
            if !crate::settings::same_folder(&spec.root, &root) {
                mix.source_aliases.push((root.clone(), spec.root));
            }
            mix.sources.push(Source {
                last,
                root,
                db,
                weight: spec.weight.min(10_000),
                score: 0,
                reverse_score: 0,
                reverse_frontier: None,
                order: spec.order,
                descending: spec.descending,
            });
        }
        mix.restore_weighted_round();
        mix.consume_without_save(policy)?;
        Ok(mix)
    }
    pub(crate) fn preview_snapshot(&self) -> MixedPreviewSnapshot {
        MixedPreviewSnapshot {
            repeat: self.repeat,
            source_aliases: self.source_aliases.clone(),
            sources: self
                .sources
                .iter()
                .map(|s| {
                    (
                        s.root.clone(),
                        s.db.path().to_path_buf(),
                        s.weight,
                        s.score,
                        s.reverse_score,
                        s.reverse_frontier,
                        s.last,
                        s.order,
                        s.descending,
                    )
                })
                .collect(),
            history: self.history.clone(),
            index: self.index,
            replay: self
                .replay
                .as_ref()
                .map(|r| (r._file.clone(), r.front, r.back)),
        }
    }
    pub fn open(
        sources: Vec<(PathBuf, u32)>,
        exif: bool,
        favorites: &[PathBuf],
        policy: &RwLock<PrivacySnapshot>,
        cancel: &AtomicBool,
        progress: impl Fn(u64),
    ) -> Result<Self> {
        Self::open_configured(
            sources
                .into_iter()
                .map(|(root, weight)| SlideshowSource {
                    root,
                    weight,
                    ..Default::default()
                })
                .collect(),
            exif,
            favorites,
            policy,
            cancel,
            progress,
        )
    }
    pub fn open_configured(
        sources: Vec<SlideshowSource>,
        exif: bool,
        favorites: &[PathBuf],
        policy: &RwLock<PrivacySnapshot>,
        cancel: &AtomicBool,
        progress: impl Fn(u64),
    ) -> Result<Self> {
        Self::open_configured_with_repeat(sources, exif, favorites, policy, cancel, progress, true)
    }
    pub fn open_configured_with_repeat(
        sources: Vec<SlideshowSource>,
        exif: bool,
        favorites: &[PathBuf],
        policy: &RwLock<PrivacySnapshot>,
        cancel: &AtomicBool,
        progress: impl Fn(u64),
        repeat: bool,
    ) -> Result<Self> {
        Self::open_with_catalog_builder(
            sources,
            exif,
            favorites,
            policy,
            cancel,
            repeat,
            |root, exif| {
                Catalog::build_filtered(root, exif, &progress, cancel, |path| {
                    allowed(policy, path)
                })?;
                Ok(())
            },
        )
    }

    pub(crate) fn open_with_catalog_builder(
        sources: Vec<SlideshowSource>,
        exif: bool,
        favorites: &[PathBuf],
        policy: &RwLock<PrivacySnapshot>,
        cancel: &AtomicBool,
        repeat: bool,
        build_catalog: impl Fn(&Path, bool) -> Result<()>,
    ) -> Result<Self> {
        let mut mix = Self {
            repeat,
            resume_sequence: 0,
            source_aliases: vec![],
            sources: vec![],
            history: VecDeque::new(),
            index: 0,
            replay: None,
        };
        mix.update_with_catalog_builder(sources, exif, favorites, policy, cancel, build_catalog)?;
        Ok(mix)
    }
    pub fn update_sources(
        &mut self,
        sources: Vec<(PathBuf, u32)>,
        exif: bool,
        favorites: &[PathBuf],
        policy: &RwLock<PrivacySnapshot>,
        cancel: &AtomicBool,
        progress: impl Fn(u64),
    ) -> Result<()> {
        self.update_configured(
            sources
                .into_iter()
                .map(|(root, weight)| SlideshowSource {
                    root,
                    weight,
                    ..Default::default()
                })
                .collect(),
            exif,
            favorites,
            policy,
            cancel,
            progress,
        )
    }
    pub fn update_configured(
        &mut self,
        sources: Vec<SlideshowSource>,
        exif: bool,
        favorites: &[PathBuf],
        policy: &RwLock<PrivacySnapshot>,
        cancel: &AtomicBool,
        progress: impl Fn(u64),
    ) -> Result<()> {
        self.update_with_catalog_builder(sources, exif, favorites, policy, cancel, |root, exif| {
            Catalog::build_filtered(root, exif, &progress, cancel, |path| allowed(policy, path))?;
            Ok(())
        })
    }

    pub(crate) fn update_with_catalog_builder(
        &mut self,
        sources: Vec<SlideshowSource>,
        exif: bool,
        favorites: &[PathBuf],
        policy: &RwLock<PrivacySnapshot>,
        cancel: &AtomicBool,
        build_catalog: impl Fn(&Path, bool) -> Result<()>,
    ) -> Result<()> {
        if !sources.iter().any(|s| s.enabled && s.weight > 0) {
            bail!(tr("no-folder-has-a-nonzero-weight"))
        }
        let mut requested = Vec::new();
        let mut aliases = Vec::new();
        for mut spec in sources {
            let root = spec.root.clone();
            if !spec.enabled || spec.weight == 0 || !allowed(policy, &root) {
                continue;
            }
            // Live weight edits reuse known canonical roots and their open databases.
            // In particular, do not make an SMB metadata request for every slider tick.
            let known_root = self
                .source_aliases
                .iter()
                .find(|(_, configured)| configured == &root)
                .map_or(&root, |(resolved, _)| resolved);
            let root = if self.sources.iter().any(|source| source.root == *known_root) {
                known_root.clone()
            } else {
                let Ok(root) = root.canonicalize() else {
                    continue;
                };
                if !root.is_dir() {
                    continue;
                }
                root
            };
            if !allowed(policy, &root) || requested.iter().any(|s: &SlideshowSource| s.root == root)
            {
                continue;
            }
            if !crate::settings::same_folder(&spec.root, &root) {
                aliases.push((root.clone(), spec.root));
            }
            spec.root = root;
            spec.weight = spec.weight.min(10_000);
            requested.push(spec);
        }
        // Prepare new connections before changing the existing session.
        let mut added = Vec::new();
        for spec in &requested {
            let root = &spec.root;
            if cancel.load(Ordering::Relaxed) {
                bail!("Catalog scan cancelled")
            }
            if self.sources.iter().any(|s| s.root == *root) {
                continue;
            }
            let result = (|| -> Result<Source> {
                if !crate::catalog::has_index(root.as_ref()) {
                    build_catalog(root, exif || spec.order == SlideshowOrder::Exif)?;
                }
                let mut db = Catalog::open(root)?;
                db.set_favorites(favorites)?;
                let mut last = load_cursor(root);
                apply_order(&mut db, root, &mut last, spec.order, spec.descending, false)?;
                Ok(Source {
                    root: root.clone(),
                    db,
                    weight: spec.weight,
                    score: 0,
                    reverse_score: 0,
                    reverse_frontier: None,
                    last,
                    order: spec.order,
                    descending: spec.descending,
                })
            })();
            if cancel.load(Ordering::Relaxed) {
                bail!("Catalog scan cancelled")
            }
            if let Ok(s) = result {
                added.push(s);
            }
        }
        let keep_current = self.history.get(self.index).is_some_and(|photo| {
            requested.iter().any(|s| s.root == photo.root)
                && allowed(policy, &photo.root)
                && allowed(policy, &photo.path)
        });
        let usable = keep_current
            || (!self.repeat
                && self.sources.iter().chain(added.iter()).any(|source| {
                    requested.iter().any(|spec| spec.root == source.root)
                        && source
                            .last
                            .and_then(|pos| source.db.get(pos).ok().flatten())
                            .is_some_and(|path| allowed(policy, &path) && path.is_file())
                }))
            || requested.iter().any(|spec| {
                self.sources.iter().chain(added.iter()).any(|s| {
                    s.root == spec.root
                        && Self::candidate(s, policy, self.repeat)
                            .ok()
                            .flatten()
                            .is_some()
                })
            });
        if !usable {
            bail!(tr("no-available-folder-contains-unlocked-photos"))
        }
        let starting = self.sources.is_empty();
        self.source_aliases = aliases;
        self.sources
            .retain(|s| requested.iter().any(|spec| spec.root == s.root));
        self.sources.extend(added);
        // Keep requested order as the stable tie breaker.
        self.sources.sort_by_key(|s| {
            requested
                .iter()
                .position(|spec| spec.root == s.root)
                .unwrap()
        });
        let mut ordering_changed = false;
        for source in &mut self.sources {
            let spec = requested.iter().find(|s| s.root == source.root).unwrap();
            if source.order != spec.order || source.descending != spec.descending {
                ordering_changed |= apply_order(
                    &mut source.db,
                    &source.root,
                    &mut source.last,
                    spec.order,
                    spec.descending,
                    false,
                )?;
                source.order = spec.order;
                source.descending = spec.descending;
            }
            source.weight = spec.weight;
            source.score = 0;
        }
        if starting {
            self.restore_weighted_round();
        }
        let current = self.history.get(self.index).cloned();
        if ordering_changed {
            return self.restore_current(current, policy);
        }
        self.history
            .retain(|p| self.sources.iter().any(|s| s.root == p.root));
        if let Some(current) = current.and_then(|p| {
            self.history
                .iter()
                .position(|x| x.root == p.root && x.path == p.path && x.position == p.position)
        }) {
            self.index = current;
        } else {
            self.invalidate_history_tail();
            self.history.clear();
            self.index = 0;
            self.consume(policy)?;
        }
        Ok(())
    }
    fn candidate(
        source: &Source,
        policy: &RwLock<PrivacySnapshot>,
        repeat: bool,
    ) -> Result<Option<(u64, PathBuf)>> {
        let len = source.db.len();
        if len == 0 || !allowed(policy, &source.root) {
            return Ok(None);
        }
        let start = next_source_position(source.last, len, repeat);
        let count = if repeat {
            len
        } else {
            len.saturating_sub(start)
        };
        for n in 0..count {
            let pos = (start + n) % len;
            if let Some(path) = source.db.get(pos)?
                && allowed(policy, &path)
                && path.is_file()
            {
                return Ok(Some((pos, path)));
            }
        }
        Ok(None)
    }
    fn consume(&mut self, policy: &RwLock<PrivacySnapshot>) -> Result<()> {
        self.consume_round(policy, true)
    }
    fn consume_without_save(&mut self, policy: &RwLock<PrivacySnapshot>) -> Result<()> {
        self.consume_round(policy, false)
    }
    fn consume_round(&mut self, policy: &RwLock<PrivacySnapshot>, persist: bool) -> Result<()> {
        let mut eligible: Vec<usize> = self
            .sources
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                s.weight > 0
                    && !s.db.is_empty()
                    && allowed(policy, &s.root)
                    && (self.repeat || next_source_position(s.last, s.db.len(), false) < s.db.len())
            })
            .map(|(i, _)| i)
            .collect();
        let (i, pos, path) = loop {
            let Some(&winner) = eligible.iter().max_by(|&&a, &&b| {
                let sa = &self.sources[a];
                let sb = &self.sources[b];
                (sa.score + sa.weight as i64)
                    .cmp(&(sb.score + sb.weight as i64))
                    .then_with(|| b.cmp(&a))
            }) else {
                if !self.repeat {
                    if !self.history.is_empty() {
                        return Ok(());
                    }
                    if let Some(photo) = self.finished_photo(policy) {
                        self.history.push_back(photo);
                        self.index = 0;
                        return Ok(());
                    }
                }
                bail!(tr("no-available-folder-contains-unlocked-photos"))
            };
            match Self::candidate(&self.sources[winner], policy, self.repeat) {
                Ok(Some((pos, path))) => break (winner, pos, path),
                _ => {
                    if !self.repeat {
                        self.sources[winner].last = self.sources[winner].db.len().checked_sub(1);
                    }
                    eligible.retain(|i| *i != winner);
                }
            }
        };
        // A failed source receives no credit, and does not affect this round's sum.
        let sum: i64 = eligible
            .iter()
            .map(|i| self.sources[*i].weight as i64)
            .sum();
        if persist {
            if self.has_random_mix() {
                let mut positions = self.sources.iter().map(|s| s.last).collect::<Vec<_>>();
                let mut scores = self.sources.iter().map(|s| s.score).collect::<Vec<_>>();
                positions[i] = Some(pos);
                for &index in &eligible {
                    scores[index] += self.sources[index].weight as i64;
                }
                scores[i] -= sum;
                let sequence = self.resume_sequence.saturating_add(1);
                write_cursor(
                    &self.sources[i].root,
                    &StoredCursor::Mixed {
                        position: pos,
                        round: ResumeRound {
                            configuration: self.resume_configuration(),
                            sequence,
                            positions,
                            scores,
                        },
                    },
                )?;
                self.resume_sequence = sequence;
            } else {
                save_cursor(&self.sources[i].root, pos)?;
            }
        }
        for index in eligible {
            let source = &mut self.sources[index];
            source.score += source.weight as i64;
        }
        let source = &mut self.sources[i];
        source.score -= sum;
        source.last = Some(pos);
        self.history.truncate(self.index.saturating_add(1));
        self.history.push_back(Photo {
            root: source.root.clone(),
            path,
            position: pos,
        });
        if self.history.len() > 512 {
            self.history.pop_front();
        }
        self.index = self.history.len() - 1;
        Ok(())
    }
    fn invalidate_history_tail(&mut self) {
        self.replay = None;
        for source in &mut self.sources {
            source.reverse_score = 0;
            source.reverse_frontier = None;
        }
    }
    fn backfill(&mut self, policy: &RwLock<PrivacySnapshot>) -> Result<bool> {
        let mut candidates = Vec::new();
        for (i, source) in self.sources.iter().enumerate() {
            let len = source.db.len();
            if len == 0 || source.weight == 0 || !allowed(policy, &source.root) {
                continue;
            }
            let first = self
                .history
                .iter()
                .find(|p| p.root == source.root)
                .map(|p| p.position);
            let start = if let Some(pos) = first.or(source.reverse_frontier) {
                if !self.repeat && pos == 0 {
                    continue;
                }
                (pos % len + len - 1) % len
            } else if let Some(pos) = source.last {
                pos % len
            } else {
                if !self.repeat {
                    continue;
                }
                len - 1
            };
            let count = if self.repeat { len } else { start + 1 };
            for n in 0..count {
                let pos = (start + len - n) % len;
                if let Some(path) = source.db.get(pos)?
                    && allowed(policy, &path)
                    && path.is_file()
                {
                    candidates.push((i, pos, path));
                    break;
                }
            }
        }
        let Some(winner) = candidates
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| {
                let sa = &self.sources[a.0];
                let sb = &self.sources[b.0];
                (sa.reverse_score + sa.weight as i64)
                    .cmp(&(sb.reverse_score + sb.weight as i64))
                    .then_with(|| b.0.cmp(&a.0))
            })
            .map(|(i, _)| i)
        else {
            return Ok(false);
        };
        let sum: i64 = candidates
            .iter()
            .map(|c| self.sources[c.0].weight as i64)
            .sum();
        if self.history.len() == 512 {
            let tail = self.history.back().unwrap();
            if self.replay.is_none() {
                self.replay = Some(ReplayQueue::new()?);
            }
            self.replay.as_mut().unwrap().push_front(tail)?;
            self.history.pop_back();
        }
        for (i, _, _) in &candidates {
            let s = &mut self.sources[*i];
            s.reverse_score += s.weight as i64;
        }
        let (i, position, path) = candidates.swap_remove(winner);
        self.sources[i].reverse_score -= sum;
        self.sources[i].reverse_frontier = Some(position);
        self.history.push_front(Photo {
            root: self.sources[i].root.clone(),
            path,
            position,
        });
        self.index = 0;
        Ok(true)
    }
    pub fn step(&mut self, delta: i64, policy: &RwLock<PrivacySnapshot>) -> Result<()> {
        for _ in 0..delta.unsigned_abs() {
            if delta < 0 {
                let mut found = false;
                while self.index > 0 {
                    self.index -= 1;
                    let p = &self.history[self.index];
                    if allowed(policy, &p.root) && allowed(policy, &p.path) && p.path.is_file() {
                        found = true;
                        break;
                    }
                }
                if !found {
                    self.backfill(policy)?;
                }
            } else {
                let mut found = false;
                while self.index + 1 < self.history.len() {
                    self.index += 1;
                    let p = &self.history[self.index];
                    if allowed(policy, &p.root) && allowed(policy, &p.path) && p.path.is_file() {
                        found = true;
                        break;
                    }
                }
                while !found {
                    let Some(photo) = (match self.replay.as_mut() {
                        Some(queue) => queue.pop_front()?,
                        None => None,
                    }) else {
                        break;
                    };
                    if !self.sources.iter().any(|s| s.root == photo.root) {
                        continue;
                    }
                    self.history.push_back(photo);
                    if self.history.len() > 512 {
                        self.history.pop_front();
                    } else {
                        self.index += 1;
                    }
                    let p = &self.history[self.index];
                    found =
                        allowed(policy, &p.root) && allowed(policy, &p.path) && p.path.is_file();
                }
                if !found {
                    let before = self
                        .history
                        .back()
                        .map(|p| (p.root.clone(), p.path.clone(), p.position));
                    self.consume(policy)?;
                    if !self.repeat
                        && before
                            == self
                                .history
                                .back()
                                .map(|p| (p.root.clone(), p.path.clone(), p.position))
                    {
                        break;
                    }
                }
            }
        }
        Ok(())
    }
    /// Inspect a bounded playback sequence without advancing cursors, scores, replay or history.
    /// Backward entries are limited to known in-memory history; no speculative backfill.
    pub fn preview(
        &self,
        before: usize,
        after: usize,
        policy: &RwLock<PrivacySnapshot>,
    ) -> Result<PlaybackPreview> {
        self.preview_with_budget(before, after, policy, PreviewBudget::new())
    }
    pub(crate) fn preview_on_worker(
        &self,
        before: usize,
        after: usize,
        policy: &RwLock<PrivacySnapshot>,
        cancel: std::sync::Arc<std::sync::atomic::AtomicU64>,
        id: u64,
    ) -> Result<PlaybackPreview> {
        self.preview_with_budget(before, after, policy, PreviewBudget::worker(cancel, id))
    }
    fn preview_with_budget(
        &self,
        before: usize,
        after: usize,
        policy: &RwLock<PrivacySnapshot>,
        mut budget: PreviewBudget,
    ) -> Result<PlaybackPreview> {
        const LIMIT: usize = 128;
        let before = before.min(LIMIT - 1);
        let after = after.min(LIMIT - 1 - before);
        let current = self
            .history
            .get(self.index)
            .context(tr("the-slideshow-contains-no-photos"))?;
        anyhow::ensure!(
            visible_photo(current, policy),
            tr("the-current-photo-is-unavailable")
        );
        let mut previous = Vec::new();
        for photo in self.history.iter().take(self.index).rev() {
            if previous.len() == before {
                break;
            }
            if !budget.take() {
                break;
            }
            if visible_photo(photo, policy) {
                previous.push(photo);
            }
        }
        previous.reverse();
        let mut photos: Vec<_> = previous
            .iter()
            .enumerate()
            .map(|(i, photo)| PreviewPhoto::from_photo(photo, i as i32 - previous.len() as i32))
            .collect();
        let current_index = photos.len();
        photos.push(PreviewPhoto::from_photo(current, 0));
        let mut remaining = after;
        for photo in self.history.iter().skip(self.index + 1) {
            if remaining == 0 || budget.truncated {
                break;
            }
            if !budget.take() {
                break;
            }
            if visible_photo(photo, policy) {
                let offset = (photos.len() - current_index) as i32;
                photos.push(PreviewPhoto::from_photo(photo, offset));
                remaining -= 1;
            }
        }
        if remaining > 0
            && !budget.truncated
            && let Some(queue) = &self.replay
        {
            let mut stmt = queue
                .db
                .prepare("SELECT photo FROM replay WHERE id >= ?1 AND id < ?2 ORDER BY id")?;
            let mut rows = stmt.query(rusqlite::params![queue.front, queue.back])?;
            while remaining > 0 {
                if !budget.take() {
                    break;
                }
                let Some(row) = rows.next()? else { break };
                let bytes: Vec<u8> = row.get(0)?;
                let photo: Photo = serde_json::from_slice(&bytes)?;
                if self.sources.iter().any(|s| s.root == photo.root)
                    && visible_photo(&photo, policy)
                {
                    let offset = (photos.len() - current_index) as i32;
                    photos.push(PreviewPhoto::from_photo(&photo, offset));
                    remaining -= 1;
                }
            }
        }
        let mut scores: Vec<i64> = self.sources.iter().map(|s| s.score).collect();
        let mut last: Vec<Option<u64>> = self.sources.iter().map(|s| s.last).collect();
        while remaining > 0 && !budget.truncated {
            let mut eligible = Vec::new();
            for (i, source) in self.sources.iter().enumerate() {
                if source.weight == 0
                    || source.db.is_empty()
                    || (!self.repeat
                        && next_source_position(last[i], source.db.len(), false) >= source.db.len())
                {
                    continue;
                }
                if !budget.take() {
                    break;
                }
                if allowed(policy, &source.root) {
                    eligible.push(i);
                }
            }
            if budget.truncated {
                break;
            }
            let chosen = loop {
                let Some(&winner) = eligible.iter().max_by(|&&a, &&b| {
                    (scores[a] + self.sources[a].weight as i64)
                        .cmp(&(scores[b] + self.sources[b].weight as i64))
                        .then_with(|| b.cmp(&a))
                }) else {
                    break None;
                };
                let source = &self.sources[winner];
                let len = source.db.len();
                let start = next_source_position(last[winner], len, self.repeat);
                let count = if self.repeat {
                    len
                } else {
                    len.saturating_sub(start)
                };
                let mut candidate = None;
                for n in 0..count {
                    if !budget.take() {
                        break;
                    }
                    let pos = (start + n) % len;
                    match source.db.get(pos) {
                        Ok(Some(path)) if allowed(policy, &path) && path.is_file() => {
                            candidate = Some((pos, path));
                            break;
                        }
                        Err(_) => break,
                        _ => {}
                    }
                }
                if let Some((pos, path)) = candidate {
                    break Some((winner, pos, path));
                }
                if budget.truncated {
                    break None;
                }
                eligible.retain(|i| *i != winner);
            };
            let Some((winner, pos, path)) = chosen else {
                break;
            };
            let sum: i64 = eligible
                .iter()
                .map(|i| self.sources[*i].weight as i64)
                .sum();
            for i in eligible {
                scores[i] += self.sources[i].weight as i64;
            }
            scores[winner] -= sum;
            last[winner] = Some(pos);
            let offset = (photos.len() - current_index) as i32;
            photos.push(PreviewPhoto {
                path,
                root: self.sources[winner].root.clone(),
                position: pos,
                offset,
            });
            remaining -= 1;
        }
        Ok(PlaybackPreview {
            photos,
            current_index,
            truncated: budget.truncated,
        })
    }
    pub fn view(&self, policy: &RwLock<PrivacySnapshot>) -> Result<MixedView> {
        let Some(p) = self.history.get(self.index) else {
            return Ok(MixedView {
                path: None,
                next: vec![],
                total: 0,
                collection_total: self
                    .sources
                    .iter()
                    .filter(|s| allowed(policy, &s.root))
                    .map(|s| s.db.len())
                    .sum(),
                position: 0,
                root: PathBuf::new(),
                source_progress: self.source_progress(policy),
            });
        };
        let source = self
            .sources
            .iter()
            .find(|s| s.root == p.root)
            .context(tr("the-folder-is-no-longer-available"))?;
        let path = (allowed(policy, &p.root) && allowed(policy, &p.path) && p.path.is_file())
            .then(|| p.path.clone());
        let next = [self.index.checked_add(1), self.index.checked_sub(1)]
            .into_iter()
            .flatten()
            .filter_map(|i| self.history.get(i))
            .filter(|n| allowed(policy, &n.root) && allowed(policy, &n.path) && n.path.is_file())
            .map(|n| n.path.clone())
            .collect();
        Ok(MixedView {
            source_progress: self.source_progress(policy),
            path,
            next,
            total: source.db.len(),
            collection_total: self
                .sources
                .iter()
                .filter(|s| allowed(policy, &s.root))
                .map(|s| s.db.len())
                .sum(),
            position: p.position,
            root: p.root.clone(),
        })
    }
    pub(crate) fn active_roots(&self) -> Vec<PathBuf> {
        self.sources
            .iter()
            .map(|source| source.root.clone())
            .collect()
    }
    pub(crate) fn contains_catalog_path(&self, path: &Path) -> Result<bool> {
        for source in &self.sources {
            if path.starts_with(&source.root) && source.db.position_of(path)?.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }
    pub(crate) fn current_path_is(&self, path: &Path) -> bool {
        self.history
            .get(self.index)
            .is_some_and(|photo| photo.path == path)
    }
    pub fn delete_catalogs(
        &mut self,
        path: &Path,
        action: DeleteAction,
        policy: &RwLock<PrivacySnapshot>,
    ) -> Result<Vec<PathBuf>> {
        let current = self.history.get(self.index).cloned();
        let mut handled = vec![];
        let mut restored = None;
        for source in &mut self.sources {
            if !path.starts_with(&source.root) || !allowed(policy, &source.root) {
                continue;
            }
            handled.push(source.root.clone());
            update_catalog_delete(&mut source.db, &source.root, path, action, &mut source.last)?;
            if matches!(action, DeleteAction::Undo)
                && let Some(position) = source.db.position_of(path)?
            {
                restored = Some(Photo {
                    root: source.root.clone(),
                    path: path.to_path_buf(),
                    position,
                });
            }
        }
        if matches!(action, DeleteAction::Commit) {
            return Ok(handled);
        }
        self.invalidate_history_tail();
        self.history.clear();
        self.index = 0;
        let target = restored.or_else(|| current.filter(|p| p.path != path));
        if let Some(mut photo) = target
            && let Some(source) = self.sources.iter().find(|s| s.root == photo.root)
            && let Some(position) = source.db.position_of(&photo.path)?
        {
            photo.position = position;
            self.history.push_back(photo);
        } else if !self.sources.iter().all(|s| s.db.is_empty()) {
            // The deleted photo was displayed. No candidate is a valid empty view.
            let _ = self.consume(policy);
        }
        Ok(handled)
    }
    fn source_progress_row(&self, source: &Source) -> SourceProgress {
        // Panels identify rows by the configured spelling. Catalogs continue
        // using the resolved root for paths, permission checks, and bookmarks.
        let root = self
            .source_aliases
            .iter()
            .find(|(resolved, _)| resolved == &source.root)
            .map_or(&source.root, |(_, configured)| configured);
        let cursor = if self.index + 1 < self.history.len()
            || self
                .replay
                .as_ref()
                .is_some_and(|queue| queue.front < queue.back)
        {
            // While replaying history, the saved forward cursor can be ahead
            // of the photo on screen. Use the position at the displayed step.
            self.history
                .iter()
                .take(self.index + 1)
                .rev()
                .find(|photo| photo.root == source.root)
                .map(|photo| Some(photo.position))
                .or_else(|| {
                    self.history
                        .iter()
                        .skip(self.index + 1)
                        .find(|photo| photo.root == source.root)
                        .map(|photo| photo.position.checked_sub(1))
                })
                .unwrap_or(source.last)
        } else {
            source.last
        };
        SourceProgress::new(root.clone(), Some(source.db.len()), cursor)
    }

    // Capture live positions without I/O; callers must enforce privacy before exposing them.
    pub(crate) fn source_progress_snapshot(&self) -> Vec<SourceProgress> {
        self.sources
            .iter()
            .map(|source| self.source_progress_row(source))
            .collect()
    }
    pub fn source_progress(&self, policy: &RwLock<PrivacySnapshot>) -> Vec<SourceProgress> {
        self.sources
            .iter()
            .filter(|source| allowed(policy, &source.root))
            .map(|source| self.source_progress_row(source))
            .collect()
    }
    pub fn reset_source(&mut self, root: &Path, policy: &RwLock<PrivacySnapshot>) -> Result<bool> {
        let Some(source) = self
            .sources
            .iter_mut()
            .find(|s| crate::settings::same_folder(&s.root, root))
        else {
            return Ok(false);
        };
        anyhow::ensure!(
            allowed(policy, &source.root),
            tr("the-folder-is-locked-or-unavailable")
        );
        clear_cursor(&source.root)?;
        source.last = None;
        source.score = 0;
        let current = self.history.get(self.index).cloned();
        self.invalidate_history_tail();
        self.history.clear();
        self.index = 0;
        if let Some(photo) = current {
            self.history.push_back(photo);
        }
        Ok(true)
    }
    pub fn jump(&mut self, value: u64, policy: &RwLock<PrivacySnapshot>) -> Result<()> {
        let current = self
            .history
            .get(self.index)
            .context(tr("the-slideshow-contains-no-photos"))?;
        let root = current.root.clone();
        self.jump_source(&root, value, None, policy)
    }
    pub fn jump_path(&mut self, path: &Path, policy: &RwLock<PrivacySnapshot>) -> Result<()> {
        let current_root = self.history.get(self.index).map(|photo| photo.root.clone());
        let mut root = None;
        for source in &self.sources {
            if allowed(policy, &source.root) && source.db.position_of(path)?.is_some() {
                if root.is_none() || current_root.as_ref() == Some(&source.root) {
                    root = Some(source.root.clone());
                }
                if current_root.as_ref() == Some(&source.root) {
                    break;
                }
            }
        }
        let root = root.context(tr("the-item-is-not-part-of-the-active"))?;
        self.jump_source(&root, 0, Some(path), policy)
    }
    pub fn jump_source(
        &mut self,
        root: &Path,
        value: u64,
        expected: Option<&Path>,
        policy: &RwLock<PrivacySnapshot>,
    ) -> Result<()> {
        let source = self
            .sources
            .iter_mut()
            .find(|s| s.root == root)
            .context(tr("the-folder-is-no-longer-available"))?;
        let len = source.db.len();
        if len == 0 {
            bail!(tr("the-folder-is-empty"))
        }
        let start = if let Some(path) = expected {
            source
                .db
                .position_of(path)?
                .context(tr("the-item-is-no-longer-in-the-index"))?
        } else {
            value.min(len - 1)
        };
        let mut selected = None;
        for n in 0..len {
            let pos = (start + n) % len;
            if let Some(path) = source.db.get(pos)?
                && allowed(policy, &source.root)
                && allowed(policy, &path)
                && path.is_file()
            {
                selected = Some((pos, path));
                break;
            }
        }
        let (pos, path) = selected.context(tr("the-folder-contains-no-unlocked-photos"))?;
        anyhow::ensure!(
            expected.is_none_or(|expected| expected == path.as_path()),
            tr("the-item-changed-in-the-meantime")
        );
        save_cursor(&source.root, pos)?;
        source.last = Some(pos);
        let root = source.root.clone();
        self.invalidate_history_tail();
        self.history.truncate(self.index + 1);
        self.history.push_back(Photo {
            root,
            path,
            position: pos,
        });
        if self.history.len() > 512 {
            self.history.pop_front();
        }
        self.index = self.history.len() - 1;
        Ok(())
    }
    fn restore_current(
        &mut self,
        current: Option<Photo>,
        policy: &RwLock<PrivacySnapshot>,
    ) -> Result<()> {
        self.invalidate_history_tail();
        self.history.clear();
        self.index = 0;
        if let Some(current) = current
            && let Some(source) = self.sources.iter().find(|s| s.root == current.root)
            && allowed(policy, &current.root)
            && allowed(policy, &current.path)
            && current.path.is_file()
            && let Some(position) = source.db.position_of(&current.path)?
        {
            self.history.push_back(Photo {
                position,
                ..current
            });
            return Ok(());
        }
        self.consume(policy)
    }
    /// Returns true when this root belongs to the open mixed session.
    pub fn configure_source(
        &mut self,
        root: &Path,
        order: SlideshowOrder,
        descending: bool,
        reshuffle: bool,
        policy: &RwLock<PrivacySnapshot>,
    ) -> Result<bool> {
        let current = self.history.get(self.index).cloned();
        let Some(source) = self.sources.iter_mut().find(|s| s.root == root) else {
            return Ok(false);
        };
        anyhow::ensure!(
            allowed(policy, &source.root),
            tr("the-folder-is-locked-or-unavailable")
        );
        let changed = apply_order(
            &mut source.db,
            &source.root,
            &mut source.last,
            order,
            descending,
            reshuffle,
        )?;
        source.order = order;
        source.descending = descending;
        if changed {
            self.restore_current(current, policy)?;
        }
        Ok(true)
    }
    pub fn reorder(
        &mut self,
        order: CatalogOrder,
        descending: bool,
        policy: &RwLock<PrivacySnapshot>,
    ) -> Result<()> {
        if order == CatalogOrder::Shuffle {
            let current = self.history.get(self.index).cloned();
            let mut changed = false;
            for source in &mut self.sources {
                changed |= apply_order(
                    &mut source.db,
                    &source.root,
                    &mut source.last,
                    SlideshowOrder::Random,
                    descending,
                    false,
                )?;
            }
            if changed {
                self.restore_current(current, policy)?;
            }
            return Ok(());
        }
        for source in &mut self.sources {
            source.db.reorder(order, descending)?;
            clear_cursor(&source.root)?;
            source.last = None;
            source.score = 0;
        }
        self.invalidate_history_tail();
        self.history.clear();
        self.index = 0;
        self.consume(policy)
    }
    pub fn star(&mut self, path: &Path, value: bool) -> Result<()> {
        for source in &mut self.sources {
            if path.starts_with(&source.root) {
                source.db.set_favorite(path, value)?;
            }
        }
        Ok(())
    }
    pub fn relocate(
        &mut self,
        old: &Path,
        new: &Path,
        policy: &RwLock<PrivacySnapshot>,
    ) -> Result<()> {
        let current = self.history.get(self.index).cloned();
        for source in &mut self.sources {
            if old.starts_with(&source.root) {
                let removed_position = source.db.position_of(old)?;
                source.db.relocate(old, new)?;
                if !new.starts_with(&source.root) {
                    // Preserve the last-consumed boundary when ordering positions shift.
                    source.last = match (source.last, removed_position, source.db.len()) {
                        (_, _, 0) => None,
                        (Some(last), Some(removed), len) if removed <= last => {
                            last.checked_sub(1).map(|p| p.min(len - 1))
                        }
                        (Some(last), _, len) => Some(last.min(len - 1)),
                        (None, _, _) => None,
                    };
                    match source.last {
                        Some(position) => save_cursor(&source.root, position)?,
                        None => clear_cursor(&source.root)?,
                    }
                }
            }
        }
        self.invalidate_history_tail();
        self.history.clear();
        self.index = 0;
        if let Some(current) = current {
            let path = if current.path == old {
                new.to_path_buf()
            } else {
                current.path
            };
            if let Some(source) = self.sources.iter().find(|s| s.root == current.root)
                && allowed(policy, &source.root)
                && allowed(policy, &path)
                && path.is_file()
                && let Some(position) = source.db.position_of(&path)?
            {
                self.history.push_back(Photo {
                    root: source.root.clone(),
                    path,
                    position,
                });
                return Ok(());
            }
        }
        self.consume(policy)
    }
}

#[derive(Clone, Copy)]
pub enum DeleteAction {
    Stage,
    Undo,
    Commit,
}
/// Keep the cursor boundary tied to its file as an ordered catalog changes.
pub fn update_catalog_delete(
    db: &mut Catalog,
    root: &Path,
    path: &Path,
    action: DeleteAction,
    last: &mut Option<u64>,
) -> Result<()> {
    let old = *last;
    let removed = db.position_of(path)?;
    let last_path = old.map(|p| db.get(p)).transpose()?.flatten();
    let removing = matches!(action, DeleteAction::Stage)
        || matches!(action, DeleteAction::Commit) && !path.exists();
    match action {
        DeleteAction::Stage => {
            db.stage_delete(path)?;
        }
        DeleteAction::Undo => {
            db.undo_delete(path)?;
        }
        DeleteAction::Commit => {
            db.commit_delete(path)?;
        }
    }
    *last = if let Some(p) = last_path
        .as_ref()
        .filter(|p| *p != path || matches!(action, DeleteAction::Undo))
    {
        db.position_of(p)?
    } else if removing && removed.is_some() {
        old.and_then(|n| {
            if removed.unwrap() <= n {
                n.checked_sub(1)
            } else {
                Some(n)
            }
        })
    } else {
        old
    };
    *last = last.filter(|n| *n < db.len());
    match *last {
        Some(n) => save_cursor(root, n)?,
        None => clear_cursor(root)?,
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn cursor_readonly_target_returns_error_without_replacing_it() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("cursor.json");
        std::fs::write(&target, b"old").unwrap();
        let original_permissions = std::fs::metadata(&target).unwrap().permissions();
        let mut permissions = original_permissions.clone();
        permissions.set_readonly(true);
        std::fs::set_permissions(&target, permissions).unwrap();
        let mut file = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
        std::io::Write::write_all(&mut file, b"new").unwrap();
        let started = std::time::Instant::now();
        let result = persist_cursor(file, &target);
        let elapsed = started.elapsed();
        let contents = std::fs::read(&target).unwrap();
        std::fs::set_permissions(&target, original_permissions).unwrap();
        assert!(result.is_err());
        assert!(elapsed < std::time::Duration::from_secs(3));
        assert_eq!(contents, b"old");
    }

    #[test]
    fn cursor_replacement_preserves_value_on_invalid_destination() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("cursor.json");
        for value in 0..128 {
            let mut file = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
            std::io::Write::write_all(&mut file, value.to_string().as_bytes()).unwrap();
            persist_cursor(file, &target).unwrap();
            assert_eq!(std::fs::read_to_string(&target).unwrap(), value.to_string());
        }
        let invalid = dir.path().join("destination-directory");
        std::fs::create_dir(&invalid).unwrap();
        let marker = invalid.join("marker");
        std::fs::write(&marker, b"unchanged").unwrap();
        let mut file = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
        std::io::Write::write_all(&mut file, b"new").unwrap();
        let started = std::time::Instant::now();
        assert!(persist_cursor(file, &invalid).is_err());
        assert!(started.elapsed() < std::time::Duration::from_secs(3));
        assert_eq!(std::fs::read(&marker).unwrap(), b"unchanged");
        assert_eq!(std::fs::read_to_string(target).unwrap(), "127");
    }

    use super::*;
    use std::sync::atomic::AtomicBool;

    fn policy() -> RwLock<PrivacySnapshot> {
        RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        })
    }
    fn fixture() -> (tempfile::TempDir, Vec<PathBuf>) {
        let dir = tempfile::tempdir().unwrap();
        let roots: Vec<_> = ["a", "b"]
            .iter()
            .map(|n| {
                let root = dir.path().join(n);
                std::fs::create_dir(&root).unwrap();
                for i in 0..4 {
                    std::fs::write(root.join(format!("{i}.jpg")), b"image").unwrap();
                }
                root.canonicalize().unwrap()
            })
            .collect();
        (dir, roots)
    }
    fn snapshot(db: &Catalog) -> Vec<PathBuf> {
        (0..db.len()).map(|i| db.get(i).unwrap().unwrap()).collect()
    }
    #[test]
    fn finite_mix_exhausts_unequal_sources_and_preview_without_wrapping() {
        let (_dir, roots) = fixture();
        std::fs::remove_file(roots[0].join("2.jpg")).unwrap();
        std::fs::remove_file(roots[0].join("3.jpg")).unwrap();
        let policy = policy();
        let specs: Vec<_> = roots
            .iter()
            .enumerate()
            .map(|(i, root)| SlideshowSource {
                root: root.clone(),
                weight: if i == 0 { 90 } else { 10 },
                ..Default::default()
            })
            .collect();
        for root in &roots {
            Catalog::build(root, false, |_| {}, &AtomicBool::new(false)).unwrap();
        }
        let prepared = MixedSlideshow::prepare_with_repeat(specs.clone(), &policy, false).unwrap();
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(1));
        let preview = prepared
            .preview_on_worker(0, 20, &policy, cancel, 1)
            .unwrap();
        assert_eq!(
            preview.photos.len(),
            6,
            "finite preview must stop after both sources"
        );
        let mut planner = PlaybackGridPlanner::new(&prepared, &policy).unwrap();
        let page = planner.page(&prepared, 0, 20, &policy).unwrap();
        assert!(page.complete && !page.pending);
        assert_eq!(page.items, preview.photos);
        let before_first = planner.window(&prepared, -128, 128, &policy).unwrap();
        assert!(before_first.items.is_empty());
        assert_eq!(before_first.backward_limit, Some(0));
        assert!(
            !before_first.pending,
            "exhausted history cannot make progress"
        );
        let around_first = planner.window(&prepared, -128, 256, &policy).unwrap();
        assert_eq!(around_first.items, preview.photos);
        assert!(around_first.complete && !around_first.pending);
        assert!(
            roots.iter().all(|root| load_cursor(root).is_none()),
            "preview must not persist cursors"
        );
        let mut mix = MixedSlideshow::open_configured_with_repeat(
            specs.clone(),
            false,
            &[],
            &policy,
            &AtomicBool::new(false),
            |_| {},
            false,
        )
        .unwrap();
        let expected: Vec<_> = preview.photos.iter().map(|p| p.path.clone()).collect();
        let mut actual = vec![];
        for i in 0..6 {
            actual.push(mix.view(&policy).unwrap().path.unwrap());
            assert_eq!(mix.boundary_flags().1, i == 5);
            mix.step(1, &policy).unwrap();
        }
        assert_eq!(actual, expected);
        assert_eq!(mix.view(&policy).unwrap().path, actual.last().cloned());
        assert_eq!(load_cursor(&roots[0]), Some(1));
        assert_eq!(load_cursor(&roots[1]), Some(3));
        let mut reopened = MixedSlideshow::open_configured_with_repeat(
            specs,
            false,
            &[],
            &policy,
            &AtomicBool::new(false),
            |_| {},
            false,
        )
        .unwrap();
        assert!(
            reopened.boundary_flags().1,
            "reopening a finished session must not start a new round"
        );
        let last = reopened.view(&policy).unwrap().path;
        reopened.step(1, &policy).unwrap();
        assert_eq!(reopened.view(&policy).unwrap().path, last);
        assert_eq!(load_cursor(&roots[0]), Some(1));
        assert_eq!(load_cursor(&roots[1]), Some(3));
        for expected in actual.iter().rev().skip(1) {
            mix.step(-1, &policy).unwrap();
            assert_eq!(mix.view(&policy).unwrap().path.as_ref(), Some(expected));
        }
        assert!(mix.boundary_flags().0);
        mix.step(-1, &policy).unwrap();
        assert_eq!(mix.view(&policy).unwrap().path, actual.first().cloned());
        mix.set_repeat(true);
        assert_eq!(mix.boundary_flags(), (false, false));
        mix.step(8, &policy).unwrap();
        assert!(mix.view(&policy).unwrap().path.is_some());
    }
    fn cleanup(roots: &[PathBuf]) {
        for root in roots {
            let _ = std::fs::remove_file(cursor_path(root));
        }
    }
    fn open(
        roots: &[PathBuf],
        weights: [u32; 2],
        policy: &RwLock<PrivacySnapshot>,
    ) -> MixedSlideshow {
        MixedSlideshow::open(
            roots.iter().cloned().zip(weights).collect(),
            false,
            &[],
            policy,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap()
    }
    #[test]
    fn prepared_order_matches_start_without_writing_cursors_or_indexes() {
        let (_dir, roots) = fixture();
        let policy = policy();
        for root in &roots {
            Catalog::build(root, false, |_| {}, &AtomicBool::new(false)).unwrap();
            // Setup must also work when the persisted index order differs from
            // the recipe (for example an index created by an earlier build).
            Catalog::open(root)
                .unwrap()
                .reorder(CatalogOrder::Name, true)
                .unwrap();
            save_cursor(root, 1).unwrap();
        }
        let specs: Vec<_> = roots
            .iter()
            .enumerate()
            .map(|(i, root)| SlideshowSource {
                root: root.clone(),
                weight: if i == 0 { 60 } else { 40 },
                ..Default::default()
            })
            .collect();
        let bytes: Vec<_> = roots
            .iter()
            .map(|r| std::fs::read(crate::catalog::existing_index_path(r.as_ref())).unwrap())
            .collect();
        let prepared = MixedSlideshow::prepare(specs.clone(), &policy).unwrap();
        // Ordering and non-mutation must be deterministic under parallel test
        // load; use the existing cancellable, step-bounded worker budget.
        let generation = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(1));
        let preview = prepared
            .preview_on_worker(0, 15, &policy, generation, 1)
            .unwrap();
        assert_eq!(preview.photos.len(), 16);
        for (root, original) in roots.iter().zip(bytes) {
            assert_eq!(load_cursor(root), Some(1));
            assert_eq!(
                std::fs::read(crate::catalog::existing_index_path(root.as_ref())).unwrap(),
                original
            );
        }
        let mut playing = MixedSlideshow::open_configured(
            specs,
            false,
            &[],
            &policy,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        for photo in preview.photos {
            let view = playing.view(&policy).unwrap();
            assert_eq!(view.path, Some(photo.path));
            assert_eq!(view.root, photo.root);
            assert_eq!(view.position, photo.position);
            playing.step(1, &policy).unwrap();
        }
    }
    #[test]
    fn gallery_jump_targets_source_path_and_saves_its_cursor() {
        let (_dir, roots) = fixture();
        let policy = policy();
        let mut mix = open(&roots, [1, 1], &policy);
        let target = mix
            .sources
            .iter()
            .find(|s| s.root == roots[1])
            .unwrap()
            .db
            .get(2)
            .unwrap()
            .unwrap();
        mix.jump_source(&roots[1], 0, Some(&target), &policy)
            .unwrap();
        let view = mix.view(&policy).unwrap();
        assert_eq!(view.root, roots[1]);
        assert_eq!(view.path, Some(target.clone()));
        assert_eq!(view.position, 2);
        assert_eq!(load_cursor(&roots[1]), Some(2));
        let before = load_cursor(&roots[1]);
        assert!(
            mix.jump_source(&roots[0], 0, Some(&target), &policy)
                .is_err()
        );
        assert_eq!(load_cursor(&roots[1]), before);
        mix.jump_path(&target, &policy).unwrap();
        assert_eq!(mix.view(&policy).unwrap().path, Some(target));
        cleanup(&roots);
    }
    fn assert_preview_matches_steps(weights: [u32; 2], random: bool, backwards: usize) {
        let (_dir, roots) = fixture();
        let policy = policy();
        let mut mix = open(&roots, weights, &policy);
        if random {
            for source in &mut mix.sources {
                source.db.reorder(CatalogOrder::Shuffle, false).unwrap();
            }
        }
        for _ in 0..24 {
            mix.step(1, &policy).unwrap();
        }
        for _ in 0..backwards {
            mix.step(-1, &policy).unwrap();
        }
        let cursors: Vec<_> = roots.iter().map(|r| load_cursor(r)).collect();
        let state: Vec<_> = mix.sources.iter().map(|s| (s.score, s.last)).collect();
        let history_len = mix.history.len();
        let index = mix.index;
        let preview = mix.preview(5, 12, &policy).unwrap();
        assert_eq!(
            roots.iter().map(|r| load_cursor(r)).collect::<Vec<_>>(),
            cursors
        );
        assert_eq!(
            mix.sources
                .iter()
                .map(|s| (s.score, s.last))
                .collect::<Vec<_>>(),
            state
        );
        assert_eq!((mix.history.len(), mix.index), (history_len, index));
        let future: Vec<_> = preview
            .photos
            .iter()
            .skip(preview.current_index + 1)
            .map(|p| (p.root.clone(), p.path.clone(), p.position))
            .collect();
        for expected in future {
            mix.step(1, &policy).unwrap();
            let actual = mix.view(&policy).unwrap();
            assert_eq!(
                (actual.root, actual.path.unwrap(), actual.position),
                expected
            );
        }
        cleanup(&roots);
    }
    #[test]
    fn preview_64_large_catalog_is_bounded_and_preserves_cursor_bytes() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        for i in 0..65 {
            std::fs::write(root.join(format!("{i:06}.jpg")), b"x").unwrap();
        }
        let mut connection =
            rusqlite::Connection::open(crate::catalog::existing_index_path(root.as_ref())).unwrap();
        connection.execute_batch("PRAGMA application_id=1280721729; PRAGMA user_version=1; CREATE TABLE entries(id INTEGER PRIMARY KEY,path BLOB NOT NULL UNIQUE); CREATE TABLE ordering(position INTEGER PRIMARY KEY,entry_id INTEGER NOT NULL); CREATE INDEX ordering_entry ON ordering(entry_id);").unwrap();
        let tx = connection.transaction().unwrap();
        {
            let mut e = tx
                .prepare("INSERT INTO entries(id,path) VALUES(?1,?2)")
                .unwrap();
            let mut o = tx
                .prepare("INSERT INTO ordering(position,entry_id) VALUES(?1,?1)")
                .unwrap();
            for i in 0..262_144i64 {
                let name = format!("{i:06}.jpg");
                #[cfg(windows)]
                let bytes: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
                #[cfg(unix)]
                let bytes: Vec<u8> = name.as_bytes().to_vec();
                e.execute(rusqlite::params![i, bytes]).unwrap();
                o.execute([i]).unwrap();
            }
        }
        tx.commit().unwrap();
        drop(connection);
        let db = Catalog::open(&root).unwrap();
        save_cursor(&root, 0).unwrap();
        let cursor_before = std::fs::read(cursor_path(&root)).unwrap();
        let mix = MixedSlideshow {
            repeat: true,
            resume_sequence: 0,
            source_aliases: vec![],
            sources: vec![Source {
                root: root.clone(),
                db,
                weight: 1,
                score: 0,
                reverse_score: 0,
                reverse_frontier: None,
                last: Some(0),
                order: SlideshowOrder::Name,
                descending: false,
            }],
            history: VecDeque::from([Photo {
                root: root.clone(),
                path: root.join("000000.jpg"),
                position: 0,
            }]),
            index: 0,
            replay: None,
        };
        let db_ptr = &mix.sources[0].db as *const Catalog;
        let start = std::time::Instant::now();
        let preview = mix.preview(0, 64, &policy()).unwrap();
        let elapsed = start.elapsed();
        // A loaded parallel test runner may exhaust the wall budget before64 steps.
        // Every returned item must still be the exact prefix, with no cursor changes.
        assert!((1..=65).contains(&preview.photos.len()));
        assert_eq!(preview.truncated, preview.photos.len() < 65);
        for (i, photo) in preview.photos.iter().enumerate() {
            assert_eq!(photo.position, i as u64);
        }
        assert_eq!(&mix.sources[0].db as *const Catalog, db_ptr);
        assert_eq!(std::fs::read(cursor_path(&root)).unwrap(), cursor_before);
        println!(
            "{} verified preview steps over 262144 catalog records: wall={:.3} ms; open connections=1 retained, no reopen by preview",
            preview.photos.len() - 1,
            elapsed.as_secs_f64() * 1000.0
        );
        for i in 1..65 {
            std::fs::remove_file(root.join(format!("{i:06}.jpg"))).unwrap();
        }
        let limited = mix.preview(0, 1, &policy()).unwrap();
        assert!(limited.truncated);
        assert_eq!(limited.photos.len(), 1);
        assert_eq!(std::fs::read(cursor_path(&root)).unwrap(), cursor_before);

        cleanup(&[root]);
    }
    #[test]
    fn backward_grid_matches_steps_preserves_state_and_revisits() {
        let (_dir, roots) = fixture();
        let policy = policy();
        let mut mix = open(&roots, [60, 40], &policy);
        for _ in 0..24 {
            mix.step(1, &policy).unwrap();
        }
        let cursors: Vec<_> = roots
            .iter()
            .map(|r| std::fs::read(cursor_path(r)).ok())
            .collect();
        let sources: Vec<_> = mix
            .sources
            .iter()
            .map(|s| (s.score, s.last, s.reverse_score, s.reverse_frontier))
            .collect();
        let history = serde_json::to_vec(&mix.history).unwrap();
        let index = mix.index;
        let mut planner = PlaybackGridPlanner::new(&mix, &policy).unwrap();
        let mut all = Vec::new();
        for start in [1, 129] {
            let page = loop {
                let page = planner.backward_page(&mix, start, 128, &policy).unwrap();
                if !page.pending {
                    break page;
                }
            };
            assert_eq!(page.items.len(), 128);
            all.extend(page.items);
        }
        let revisit = planner.backward_page(&mix, 1, 128, &policy).unwrap();
        assert_eq!(revisit.items, all[..128]);
        assert!(planner.contains(&all[0]));
        assert_eq!(
            roots
                .iter()
                .map(|r| std::fs::read(cursor_path(r)).ok())
                .collect::<Vec<_>>(),
            cursors
        );
        assert_eq!(
            mix.sources
                .iter()
                .map(|s| (s.score, s.last, s.reverse_score, s.reverse_frontier))
                .collect::<Vec<_>>(),
            sources
        );
        assert_eq!(serde_json::to_vec(&mix.history).unwrap(), history);
        assert_eq!(mix.index, index);
        for expected in &all {
            mix.step(-1, &policy).unwrap();
            let actual = mix.view(&policy).unwrap();
            assert_eq!(
                (actual.root, actual.path.unwrap(), actual.position),
                (
                    expected.root.clone(),
                    expected.path.clone(),
                    expected.position
                )
            );
        }
        cleanup(&roots);
    }
    #[test]
    fn backward_grid_fresh_sources_include_unvisited_roots() {
        let (_dir, roots) = fixture();
        let policy = policy();
        let mut mix = open(&roots, [60, 40], &policy);
        assert!(mix.sources.iter().any(|s| s.last.is_none()));
        let cursors: Vec<_> = roots
            .iter()
            .map(|r| std::fs::read(cursor_path(r)).ok())
            .collect();
        let mut planner = PlaybackGridPlanner::new(&mix, &policy).unwrap();
        let page = loop {
            let page = planner.backward_page(&mix, 1, 20, &policy).unwrap();
            if !page.pending {
                break page;
            }
        };
        assert_eq!(page.items.len(), 20);
        assert!(
            roots
                .iter()
                .all(|root| page.items.iter().any(|p| &p.root == root))
        );
        assert_eq!(
            roots
                .iter()
                .map(|r| std::fs::read(cursor_path(r)).ok())
                .collect::<Vec<_>>(),
            cursors
        );
        for expected in &page.items {
            mix.step(-1, &policy).unwrap();
            let actual = mix.view(&policy).unwrap();
            assert_eq!(
                (actual.root, actual.path.unwrap(), actual.position),
                (
                    expected.root.clone(),
                    expected.path.clone(),
                    expected.position
                )
            );
        }
        cleanup(&roots);
    }
    #[test]
    fn backward_grid_filters_forbidden_source() {
        let (_dir, roots) = fixture();
        let policy = policy();
        let mut mix = open(&roots, [60, 40], &policy);
        for _ in 0..12 {
            mix.step(1, &policy).unwrap();
        }
        let current = mix.view(&policy).unwrap().root;
        let forbidden = roots.iter().find(|r| **r != current).unwrap().clone();
        *policy.write().unwrap() = PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![forbidden.clone()],
            unlocked: false,
        };
        let mut planner = PlaybackGridPlanner::new(&mix, &policy).unwrap();
        let page = loop {
            let page = planner.backward_page(&mix, 1, 64, &policy).unwrap();
            if !page.pending {
                break page;
            }
        };
        assert_eq!(page.items.len(), 64);
        assert!(page.items.iter().all(|p| p.root != forbidden));
        for expected in &page.items {
            mix.step(-1, &policy).unwrap();
            let actual = mix.view(&policy).unwrap();
            assert_eq!(
                (actual.root, actual.path.unwrap(), actual.position),
                (
                    expected.root.clone(),
                    expected.path.clone(),
                    expected.position
                )
            );
        }
        cleanup(&roots);
    }
    #[test]
    fn prepared_grid_keeps_a_dense_viewport_across_page_boundaries() {
        let (_dir, roots) = fixture();
        let policy = policy();
        let mix = open(&roots, [2, 1], &policy);
        let mut planner = PlaybackGridPlanner::new(&mix, &policy).unwrap();
        let count = DEFAULT_GRID_WINDOW + 128;
        // Each request has a short time budget, so a busy runner can take
        // more requests to complete the same viewport.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut window = planner.window(&mix, 0, count, &policy).unwrap();
        while window.pending {
            assert!(
                std::time::Instant::now() < deadline,
                "viewport did not finish"
            );
            window = planner.window(&mix, 0, count, &policy).unwrap();
        }
        assert_eq!(window.items.len(), count);
        assert!(
            window
                .items
                .iter()
                .enumerate()
                .all(|(index, item)| item.offset == index as i32)
        );
        assert_eq!(
            planner.window(&mix, 0, count, &policy).unwrap().items,
            window.items
        );
        cleanup(&roots);
    }

    #[test]
    fn playback_grid_continuation_matches_real_steps_and_revisits() {
        let (_dir, roots) = fixture();
        let policy = policy();
        let mut mix = open(&roots, [2, 1], &policy);
        for _ in 0..25 {
            mix.step(1, &policy).unwrap();
        }
        for _ in 0..9 {
            mix.step(-1, &policy).unwrap();
        }
        let cursors: Vec<_> = roots.iter().map(|r| load_cursor(r)).collect();
        let mut planner = PlaybackGridPlanner::new(&mix, &policy).unwrap();
        let mut all = Vec::new();
        for start in [0, 128] {
            let page = loop {
                let p = planner.page(&mix, start, 128, &policy).unwrap();
                if !p.pending {
                    break p;
                }
            };
            assert_eq!(page.items.len(), 128);
            all.extend(page.items);
        }
        let revisit = planner.page(&mix, 0, 128, &policy).unwrap();
        assert_eq!(revisit.items, all[..128]);
        assert_eq!(
            roots.iter().map(|r| load_cursor(r)).collect::<Vec<_>>(),
            cursors
        );
        for expected in all.iter().skip(1) {
            mix.step(1, &policy).unwrap();
            let v = mix.view(&policy).unwrap();
            assert_eq!(
                (v.root, v.path.unwrap(), v.position),
                (
                    expected.root.clone(),
                    expected.path.clone(),
                    expected.position
                )
            );
        }
        cleanup(&roots);
    }
    #[test]
    fn playback_grid_resumes_scanning_over_many_missing_candidates() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for i in 0..700 {
            std::fs::write(root.join(format!("{i:04}.jpg")), b"x").unwrap();
        }
        let policy = policy();
        let mut mix = MixedSlideshow::open(
            vec![(root.clone(), 1)],
            false,
            &[],
            &policy,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        let current = mix.view(&policy).unwrap().path.unwrap();
        for i in 1..699 {
            std::fs::remove_file(root.join(format!("{i:04}.jpg"))).unwrap();
        }
        assert_eq!(current, root.join("0000.jpg"));
        let saved = load_cursor(&root);
        let mut planner = PlaybackGridPlanner::new(&mix, &policy).unwrap();
        let mut attempts = 0;
        let page = loop {
            attempts += 1;
            let p = planner.page(&mix, 1, 1, &policy).unwrap();
            if !p.pending {
                break p;
            }
            assert!(attempts < 1000);
        };
        assert!(attempts > 1);
        assert_eq!(page.items[0].path, root.join("0699.jpg"));
        assert_eq!(load_cursor(&root), saved);
        mix.step(1, &policy).unwrap();
        assert_eq!(
            mix.view(&policy).unwrap().path,
            Some(page.items[0].path.clone())
        );
        cleanup(&[root]);
    }
    #[test]
    fn preview_order_starts_with_exact_weighted_round_robin() {
        let (_dir, roots) = fixture();
        let policy = policy();
        for (weights, expected) in [
            ([1, 1], vec![(0, 0), (1, 0), (0, 1), (1, 1)]),
            ([2, 1], vec![(0, 0), (1, 0), (0, 1), (0, 2), (1, 1)]),
        ] {
            cleanup(&roots);
            let mix = open(&roots, weights, &policy);
            // Exact ordering is not a wall-clock test. The foreground budget
            // may legitimately return a shorter prefix after 20 ms under load.
            let preview = mix
                .preview_on_worker(
                    0,
                    expected.len() - 1,
                    &policy,
                    std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
                    0,
                )
                .unwrap();
            assert!(!preview.truncated);
            let actual: Vec<_> = preview
                .photos
                .iter()
                .map(|p| (roots.iter().position(|r| r == &p.root).unwrap(), p.position))
                .collect();
            assert_eq!(actual, expected);
        }
        cleanup(&roots);
    }
    #[test]
    fn preview_tracks_weighted_scheduler_and_saved_random_order() {
        for weights in [[1, 1], [2, 1]] {
            assert_preview_matches_steps(weights, false, 0);
            assert_preview_matches_steps(weights, false, 7);
        }
        assert_preview_matches_steps([2, 1], true, 4);
    }
    #[test]
    fn preview_spilled_replay_and_missing_files_are_exact_without_mutation() {
        let (_dir, roots) = fixture();
        let policy = policy();
        let mut mix = open(&roots, [1, 1], &policy);
        for _ in 0..550 {
            mix.step(1, &policy).unwrap();
        }
        for _ in 0..520 {
            mix.step(-1, &policy).unwrap();
        }
        assert!(mix.replay.is_some());
        for _ in 0..500 {
            mix.step(1, &policy).unwrap();
        }
        assert!(mix.replay.is_some());
        let front = mix.replay.as_ref().unwrap().front;
        let cursors: Vec<_> = roots.iter().map(|r| load_cursor(r)).collect();
        let preview = mix.preview(2, 80, &policy).unwrap();
        assert_eq!(mix.replay.as_ref().unwrap().front, front);
        assert_eq!(
            roots.iter().map(|r| load_cursor(r)).collect::<Vec<_>>(),
            cursors
        );
        for expected in preview.photos.iter().skip(preview.current_index + 1) {
            mix.step(1, &policy).unwrap();
            let actual = mix.view(&policy).unwrap();
            assert_eq!(
                (actual.root, actual.path.unwrap(), actual.position),
                (
                    expected.root.clone(),
                    expected.path.clone(),
                    expected.position
                )
            );
        }
        cleanup(&roots);
    }
    #[test]
    fn preview_skips_locked_and_missing_future_candidates() {
        let (_dir, roots) = fixture();
        let policy = policy();
        let mut mix = open(&roots, [1, 1], &policy);
        let current = mix.view(&policy).unwrap();
        let other = roots.iter().find(|r| **r != current.root).unwrap().clone();
        let deleted = mix
            .sources
            .iter()
            .find(|s| s.root == current.root)
            .unwrap()
            .db
            .get(1)
            .unwrap()
            .unwrap();
        std::fs::remove_file(&deleted).unwrap();
        *policy.write().unwrap() = PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![other],
            unlocked: false,
        };
        let before: Vec<_> = roots.iter().map(|r| load_cursor(r)).collect();
        let preview = mix.preview(0, 6, &policy).unwrap();
        assert!(
            preview
                .photos
                .iter()
                .all(|p| p.root == current.root && p.path != deleted)
        );
        assert_eq!(
            roots.iter().map(|r| load_cursor(r)).collect::<Vec<_>>(),
            before
        );
        for photo in preview.photos.iter().skip(1) {
            mix.step(1, &policy).unwrap();
            assert_eq!(mix.view(&policy).unwrap().path, Some(photo.path.clone()));
        }
        cleanup(&roots);
    }
    #[test]
    fn worker_snapshot_predicts_actual_steps_without_mutating_the_session() {
        let (_dir, roots) = fixture();
        let policy = policy();
        let mut mix = open(&roots, [2, 1], &policy);
        let cursors: Vec<_> = roots.iter().map(|r| load_cursor(r)).collect();
        let snapshot = mix.preview_snapshot().open().unwrap();
        let generation = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(7));
        let preview = snapshot
            .preview_on_worker(0, 20, &policy, generation, 7)
            .unwrap();
        assert_eq!(preview.photos.len(), 21);
        assert_eq!(
            roots.iter().map(|r| load_cursor(r)).collect::<Vec<_>>(),
            cursors
        );
        for expected in preview.photos.iter().skip(1) {
            mix.step(1, &policy).unwrap();
            let actual = mix.view(&policy).unwrap();
            assert_eq!(
                (actual.root, actual.path.unwrap(), actual.position),
                (
                    expected.root.clone(),
                    expected.path.clone(),
                    expected.position
                )
            );
        }
        cleanup(&roots);
    }
    #[test]
    fn reverse_reopen_random_order_and_missing_item() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for i in 0..100 {
            std::fs::write(root.join(format!("{i:03}.jpg")), b"x").unwrap();
        }
        let policy = policy();
        let spec = SlideshowSource {
            root: root.clone(),
            order: SlideshowOrder::Random,
            ..Default::default()
        };
        let make = || {
            MixedSlideshow::open_configured(
                vec![spec.clone()],
                false,
                &[],
                &policy,
                &AtomicBool::new(false),
                |_| {},
            )
            .unwrap()
        };
        let mut mix = make();
        mix.jump(48, &policy).unwrap();
        drop(mix);
        let mut mix = make();
        let order = snapshot(&mix.sources[0].db);
        assert_eq!(mix.view(&policy).unwrap().path, Some(order[49].clone()));
        let cursor = load_cursor(&root);
        for _ in 0..2 {
            mix.step(-1, &policy).unwrap();
            assert_eq!(mix.view(&policy).unwrap().path, Some(order[48].clone()));
            mix.step(1, &policy).unwrap();
            assert_eq!(mix.view(&policy).unwrap().path, Some(order[49].clone()));
        }
        assert_eq!(load_cursor(&root), cursor);
        mix.step(1, &policy).unwrap();
        assert_eq!(mix.view(&policy).unwrap().path, Some(order[50].clone()));
        std::fs::remove_file(&order[48]).unwrap();
        mix.step(-2, &policy).unwrap();
        assert_eq!(mix.view(&policy).unwrap().path, Some(order[47].clone()));
    }
    #[test]
    fn overflow_backfill_preserves_exact_forward_replay_and_reset_invalidates() {
        let dir = tempfile::tempdir().unwrap();
        let roots: Vec<_> = ["a", "b"]
            .iter()
            .map(|name| {
                let root = dir.path().join(name);
                std::fs::create_dir(&root).unwrap();
                for i in 0..700 {
                    std::fs::write(root.join(format!("{i:04}.jpg")), b"x").unwrap();
                }
                root.canonicalize().unwrap()
            })
            .collect();
        let policy = policy();
        let mut mix = open(&roots, [3, 1], &policy);
        let mut sequence = vec![mix.view(&policy).unwrap().path.unwrap()];
        for _ in 0..600 {
            mix.step(1, &policy).unwrap();
            sequence.push(mix.view(&policy).unwrap().path.unwrap());
        }
        let cursors: Vec<_> = roots.iter().map(|r| load_cursor(r)).collect();
        for _ in 0..550 {
            mix.step(-1, &policy).unwrap();
        }
        assert!(mix.replay.is_some());
        assert_eq!(mix.history.len(), 512);
        mix.step(39, &policy).unwrap();
        assert_eq!(
            mix.view(&policy).unwrap().path.as_ref(),
            Some(&sequence[89])
        );
        for expected in &sequence[90..] {
            mix.step(1, &policy).unwrap();
            assert_eq!(mix.view(&policy).unwrap().path.as_ref(), Some(expected));
        }
        assert_eq!(
            roots.iter().map(|r| load_cursor(r)).collect::<Vec<_>>(),
            cursors
        );
        mix.step(-550, &policy).unwrap();
        assert!(mix.replay.is_some());
        mix.reset_source(&roots[0], &policy).unwrap();
        assert!(mix.replay.is_none());
    }
    #[test]
    fn replay_filters_locked_or_removed_roots_and_deletes_temp_file() {
        for remove in [false, true] {
            let (_dir, roots) = fixture();
            let policy = policy();
            let mut mix = open(&roots, [1, 1], &policy);
            mix.step(600, &policy).unwrap();
            mix.step(-550, &policy).unwrap();
            let queue_path = mix.replay.as_ref().unwrap()._file.path().to_owned();
            assert!(queue_path.exists());
            if remove {
                mix.update_sources(
                    vec![(roots[0].clone(), 1)],
                    false,
                    &[],
                    &policy,
                    &AtomicBool::new(false),
                    |_| {},
                )
                .unwrap();
            } else {
                *policy.write().unwrap() = PrivacySnapshot {
                    canonical_locations: Default::default(),
                    epoch: 0,
                    folders: vec![roots[1].clone()],
                    unlocked: false,
                };
            }
            for _ in 0..550 {
                mix.step(1, &policy).unwrap();
                let path = mix.view(&policy).unwrap().path.unwrap();
                assert!(path.starts_with(&roots[0]));
            }
            drop(mix);
            assert!(!queue_path.exists());
        }
    }
    #[test]
    fn jump_resets_reverse_scheduler_and_removes_queue() {
        let (_dir, roots) = fixture();
        let policy = policy();
        let mut mix = open(&roots, [3, 1], &policy);
        mix.step(600, &policy).unwrap();
        mix.step(-550, &policy).unwrap();
        let queue_path = mix.replay.as_ref().unwrap()._file.path().to_owned();
        assert!(mix.sources.iter().any(|s| s.reverse_frontier.is_some()));
        mix.jump(2, &policy).unwrap();
        assert!(mix.replay.is_none());
        assert!(!queue_path.exists());
        assert!(
            mix.sources
                .iter()
                .all(|s| s.reverse_frontier.is_none() && s.reverse_score == 0)
        );
    }
    #[test]
    fn deleting_last_photo_in_mix_and_undo_restores_view() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let path = root.join("only.jpg");
        std::fs::write(&path, b"x").unwrap();
        let policy = policy();
        let mut mix = MixedSlideshow::open(
            vec![(root.clone(), 1)],
            false,
            &[],
            &policy,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        let staged = root.join("staged");
        std::fs::rename(&path, &staged).unwrap();
        mix.delete_catalogs(&path, DeleteAction::Stage, &policy)
            .unwrap();
        let view = mix.view(&policy).unwrap();
        assert!(view.path.is_none());
        assert_eq!(view.collection_total, 0);
        std::fs::rename(staged, &path).unwrap();
        mix.delete_catalogs(&path, DeleteAction::Undo, &policy)
            .unwrap();
        assert_eq!(mix.view(&policy).unwrap().path, Some(path));
    }
    #[test]
    fn deleting_remaps_one_cursor_without_touching_other_source() {
        let (_dir, roots) = fixture();
        let policy = policy();
        let mut mix = open(&roots, [1, 1], &policy);
        for _ in 0..4 {
            mix.step(1, &policy).unwrap();
        }
        let other = load_cursor(&roots[1]);
        let last_file = mix.sources[0]
            .db
            .get(mix.sources[0].last.unwrap())
            .unwrap()
            .unwrap();
        let path = mix.sources[0].db.get(0).unwrap().unwrap();
        let staged = roots[0].join("staged");
        std::fs::rename(&path, &staged).unwrap();
        mix.delete_catalogs(&path, DeleteAction::Stage, &policy)
            .unwrap();
        assert_eq!(
            mix.sources[0].db.get(mix.sources[0].last.unwrap()).unwrap(),
            Some(last_file.clone())
        );
        assert_eq!(load_cursor(&roots[1]), other);
        std::fs::rename(staged, &path).unwrap();
        mix.delete_catalogs(&path, DeleteAction::Undo, &policy)
            .unwrap();
        assert_eq!(
            mix.sources[0].db.get(mix.sources[0].last.unwrap()).unwrap(),
            Some(last_file)
        );
        assert_eq!(load_cursor(&roots[1]), other);
        assert_eq!(mix.view(&policy).unwrap().path, Some(path));
    }
    #[test]
    fn progress_counts_future_items_and_clamps_cursor() {
        let root = PathBuf::from("source");
        for (total, cursor, position, remaining) in [
            (Some(4), None, 0, Some(4)),
            (Some(4), Some(0), 1, Some(3)),
            (Some(4), Some(3), 4, Some(0)),
            (Some(4), Some(99), 4, Some(0)),
            (Some(0), Some(0), 0, Some(0)),
            (None, None, 0, None),
        ] {
            let progress = SourceProgress::new(root.clone(), total, cursor);
            assert_eq!(progress.position, position);
            assert_eq!(
                progress.display_position(),
                if total.is_some_and(|n| n > 0) {
                    position.max(1)
                } else {
                    position
                }
            );
            assert_eq!(progress.remaining(), remaining);
        }
    }
    #[test]
    fn reset_only_one_source_preserves_photo_order_and_other_cursor() {
        let (_dir, roots) = fixture();
        let policy = policy();
        let mut mix = open(&roots, [1, 1], &policy);
        mix.step(1, &policy).unwrap();
        let current = mix.view(&policy).unwrap().path;
        let orders: Vec<_> = mix.sources.iter().map(|s| snapshot(&s.db)).collect();
        let other = load_cursor(&roots[1]);
        assert!(mix.reset_source(&roots[0], &policy).unwrap());
        assert_eq!(mix.view(&policy).unwrap().path, current);
        assert_eq!(load_cursor(&roots[0]), None);
        assert_eq!(load_cursor(&roots[1]), other);
        assert_eq!(mix.source_progress(&policy)[0].position, 0);
        assert_eq!(
            mix.sources
                .iter()
                .map(|s| snapshot(&s.db))
                .collect::<Vec<_>>(),
            orders
        );
        assert_eq!(mix.history.len(), 1);
        drop(mix);
        let mix = open(&roots, [1, 1], &policy);
        assert_eq!(mix.view(&policy).unwrap().path, Some(orders[0][0].clone()));
        assert_eq!(load_cursor(&roots[1]), other);
    }
    #[test]
    fn resetting_all_sources_makes_prepared_first_photo_match_playback() {
        let (_dir, roots) = fixture();
        let policy = policy();
        let mut mix = open(&roots, [1, 1], &policy);
        for _ in 0..4 {
            mix.step(1, &policy).unwrap();
        }
        for root in &roots {
            assert!(mix.reset_source(root, &policy).unwrap());
        }
        drop(mix);
        let specs: Vec<_> = roots
            .iter()
            .map(|root| SlideshowSource {
                root: root.clone(),
                weight: 1,
                ..Default::default()
            })
            .collect();
        let prepared = MixedSlideshow::prepare(specs.clone(), &policy).unwrap();
        let preview = prepared.preview(0, 5, &policy).unwrap();
        assert_eq!(preview.current_index, 0);
        assert_eq!(preview.photos[0].offset, 0);
        assert_eq!(preview.photos[0].position, 0);
        assert!(roots.iter().all(|root| load_cursor(root).is_none()));
        let playing = MixedSlideshow::open_configured(
            specs,
            false,
            &[],
            &policy,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        let view = playing.view(&policy).unwrap();
        assert_eq!(view.path.as_ref(), Some(&preview.photos[0].path));
        assert_eq!(view.root, preview.photos[0].root);
        assert_eq!(view.position, preview.photos[0].position);
    }
    #[test]
    fn per_source_order_survives_reopen_weights_and_explicit_shuffle() {
        let (_dir, roots) = fixture();
        let policy = policy();
        let mut specs = vec![
            SlideshowSource {
                root: roots[0].clone(),
                order: SlideshowOrder::Random,
                ..Default::default()
            },
            SlideshowSource {
                root: roots[1].clone(),
                order: SlideshowOrder::Name,
                descending: true,
                ..Default::default()
            },
        ];
        let mut mix = MixedSlideshow::open_configured(
            specs.clone(),
            false,
            &[],
            &policy,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        let original: Vec<_> = snapshot(&mix.sources[0].db);
        assert_eq!(
            mix.sources[1].db.get(0).unwrap(),
            Some(roots[1].join("3.jpg"))
        );
        mix.step(1, &policy).unwrap();
        let other_cursor = load_cursor(&roots[1]);
        let first_cursor = load_cursor(&roots[0]).unwrap();
        specs[0].weight = 70;
        mix.update_configured(
            specs.clone(),
            false,
            &[],
            &policy,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        assert_eq!(snapshot(&mix.sources[0].db), original);
        assert_eq!(load_cursor(&roots[0]), Some(first_cursor));
        drop(mix);
        let mut mix = MixedSlideshow::open_configured(
            specs.clone(),
            false,
            &[],
            &policy,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        assert_eq!(snapshot(&mix.sources[0].db), original);
        assert_eq!(
            mix.view(&policy).unwrap().path,
            Some(original[((first_cursor + 1) % 4) as usize].clone())
        );
        let other_order = snapshot(&mix.sources[1].db);
        mix.configure_source(&roots[0], SlideshowOrder::Random, false, true, &policy)
            .unwrap();
        assert_eq!(load_cursor(&roots[0]), None);
        assert_eq!(load_cursor(&roots[1]), other_cursor);
        assert_eq!(snapshot(&mix.sources[1].db), other_order);
        let shuffled = snapshot(&mix.sources[0].db);
        drop(mix);
        let mix = MixedSlideshow::open_configured(
            specs,
            false,
            &[],
            &policy,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        assert_eq!(snapshot(&mix.sources[0].db), shuffled);
        assert_eq!(mix.view(&policy).unwrap().position, 0);
    }
    #[test]
    fn random_mix_resumes_the_exact_weighted_sequence_after_reopen() {
        let temp = tempfile::tempdir().unwrap();
        let policy = policy();
        let mut specs = Vec::new();
        for (index, weight) in [5, 3, 2].into_iter().enumerate() {
            let root = temp.path().join(format!("source-{index}"));
            std::fs::create_dir(&root).unwrap();
            let root = root.canonicalize().unwrap();
            for photo in 0..400 {
                std::fs::write(root.join(format!("{photo:03}.jpg")), []).unwrap();
            }
            specs.push(SlideshowSource {
                root,
                weight,
                order: SlideshowOrder::Random,
                ..Default::default()
            });
        }
        let open = || {
            MixedSlideshow::open_configured(
                specs.clone(),
                false,
                &[],
                &policy,
                &AtomicBool::new(false),
                |_| {},
            )
            .unwrap()
        };
        let mut playing = open();
        for _ in 0..52 {
            playing.step(1, &policy).unwrap();
        }
        let original: Vec<_> = playing
            .sources
            .iter()
            .map(|source| snapshot(&source.db))
            .collect();
        let before = playing.view(&policy).unwrap().path;
        playing
            .reorder(CatalogOrder::Shuffle, false, &policy)
            .unwrap();
        assert_eq!(playing.view(&policy).unwrap().path, before);
        for (index, source) in playing.sources.iter().enumerate() {
            assert_eq!(snapshot(&source.db), original[index]);
        }
        let expected = playing
            .preview_on_worker(0, 60, &policy, Default::default(), 0)
            .unwrap()
            .photos;
        assert_eq!(expected.len(), 61);
        drop(playing);

        let read_only = MixedSlideshow::prepare(specs.clone(), &policy).unwrap();
        assert_eq!(
            read_only.view(&policy).unwrap().path.as_ref(),
            Some(&expected[1].path)
        );
        drop(read_only);

        let mut resumed = open();
        for (index, source) in resumed.sources.iter().enumerate() {
            assert_eq!(snapshot(&source.db), original[index]);
        }
        for photo in &expected[1..] {
            let view = resumed.view(&policy).unwrap();
            assert_eq!(view.path.as_ref(), Some(&photo.path));
            assert_eq!(
                (view.root, view.position),
                (photo.root.clone(), photo.position)
            );
            resumed.step(1, &policy).unwrap();
        }
        resumed
            .configure_source(&specs[0].root, SlideshowOrder::Random, false, true, &policy)
            .unwrap();
        let shuffled = snapshot(&resumed.sources[0].db);
        assert_ne!(shuffled, original[0]);
        drop(resumed);
        let reopened = open();
        assert_eq!(snapshot(&reopened.sources[0].db), shuffled);
        assert_eq!(snapshot(&reopened.sources[1].db), original[1]);
    }

    #[test]
    fn mixed_progress_tracks_the_view_under_the_configured_path() {
        let (temp, roots) = fixture();
        let policy = policy();
        let anchor = temp.path().join("anchor");
        std::fs::create_dir(&anchor).unwrap();
        let configured = anchor.join("..").join(roots[0].file_name().unwrap());
        assert_eq!(configured.canonicalize().unwrap(), roots[0]);
        assert!(!crate::settings::same_folder(&configured, &roots[0]));
        let sources = vec![
            SlideshowSource {
                root: configured.clone(),
                ..Default::default()
            },
            SlideshowSource {
                root: roots[1].clone(),
                ..Default::default()
            },
        ];
        let mut mix = MixedSlideshow::open_configured(
            sources,
            false,
            &[],
            &policy,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        let progress = |mix: &MixedSlideshow| {
            let view = mix.view(&policy).unwrap();
            assert!(
                view.source_progress
                    .iter()
                    .any(|row| row.root == configured)
            );
            let position = view
                .source_progress
                .iter()
                .map(|row| row.position)
                .sum::<u64>();
            let remaining = view
                .source_progress
                .iter()
                .filter_map(SourceProgress::remaining)
                .sum::<u64>();
            (position, remaining)
        };
        assert_eq!(progress(&mix), (1, 7));
        mix.step(1, &policy).unwrap();
        assert_eq!(progress(&mix), (2, 6));
        mix.step(1, &policy).unwrap();
        assert_eq!(progress(&mix), (3, 5));
        mix.step(-1, &policy).unwrap();
        assert_eq!(progress(&mix), (2, 6));
        mix.step(1, &policy).unwrap();
        assert_eq!(progress(&mix), (3, 5));
    }

    #[test]
    fn changing_source_sort_keeps_last_consumed_file() {
        let (_dir, roots) = fixture();
        let policy = policy();
        let mut mix = open(&roots, [1, 1], &policy);
        assert_eq!(mix.view(&policy).unwrap().collection_total, 8);
        let current = mix.view(&policy).unwrap().path;
        mix.configure_source(&roots[0], SlideshowOrder::Name, true, false, &policy)
            .unwrap();
        assert_eq!(mix.view(&policy).unwrap().path, current);
        assert_eq!(load_cursor(&roots[0]), Some(3));
        mix.step(1, &policy).unwrap();
        mix.step(1, &policy).unwrap();
        assert_eq!(
            mix.view(&policy).unwrap().path,
            Some(roots[0].join("3.jpg"))
        );
    }
    #[test]
    fn weighted_schedule_and_history_replay() {
        let (_dir, roots) = fixture();
        let policy = policy();
        let mut mix = open(&roots, [1, 1], &policy);
        let mut sequence = vec![mix.view(&policy).unwrap().root];
        for _ in 0..7 {
            mix.step(1, &policy).unwrap();
            sequence.push(mix.view(&policy).unwrap().root);
        }
        assert!(sequence.windows(2).all(|x| x[0] != x[1]));
        let last = roots.iter().map(|r| load_cursor(r)).collect::<Vec<_>>();
        let previous = mix.history[mix.index - 1].path.clone();
        mix.step(-1, &policy).unwrap();
        assert_eq!(mix.view(&policy).unwrap().path.unwrap(), previous);
        mix.step(1, &policy).unwrap();
        assert_eq!(
            roots.iter().map(|r| load_cursor(r)).collect::<Vec<_>>(),
            last
        );
        let current = mix.view(&policy).unwrap().path;
        mix.update_sources(
            vec![(roots[0].clone(), 2), (roots[1].clone(), 1)],
            false,
            &[],
            &policy,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        assert_eq!(mix.view(&policy).unwrap().path, current);
        let mut counts = [0, 0];
        for _ in 0..30 {
            mix.step(1, &policy).unwrap();
            let root = mix.view(&policy).unwrap().root;
            counts[usize::from(root == roots[1])] += 1;
        }
        assert_eq!(counts, [20, 10]);
        cleanup(&roots);
    }
    #[test]
    fn cursors_resume_and_locked_sources_are_skipped() {
        let (_dir, roots) = fixture();
        let policy = policy();
        let mut mix = open(&roots, [1, 1], &policy);
        assert_eq!(load_cursor(&roots[0]), Some(0));
        assert_eq!(load_cursor(&roots[1]), None);
        mix.step(1, &policy).unwrap();
        assert_eq!(load_cursor(&roots[1]), Some(0));
        drop(mix);
        let mix = open(&roots, [1, 1], &policy);
        assert_eq!(mix.view(&policy).unwrap().position, 1);
        drop(mix);
        *policy.write().unwrap() = PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![roots[0].clone()],
            unlocked: false,
        };
        let mix = open(&roots, [1, 1], &policy);
        assert_eq!(mix.view(&policy).unwrap().root, roots[1]);
        drop(mix);
        *policy.write().unwrap() = PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: roots.clone(),
            unlocked: false,
        };
        assert!(
            MixedSlideshow::open(
                roots.iter().cloned().map(|p| (p, 1)).collect(),
                false,
                &[],
                &policy,
                &AtomicBool::new(false),
                |_| {}
            )
            .is_err()
        );
        cleanup(&roots);
    }
    #[test]
    fn unavailable_sources_and_weight_changes_do_not_advance_cursors() {
        let (_dir, roots) = fixture();
        let policy = policy();
        let mut mix = open(&roots, [1, 1], &policy);
        let before: Vec<_> = roots.iter().map(|r| load_cursor(r)).collect();
        let current = mix.view(&policy).unwrap().path;
        mix.update_sources(
            vec![(roots[0].clone(), 7), (roots[1].clone(), 2)],
            false,
            &[],
            &policy,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        assert_eq!(
            before,
            roots.iter().map(|r| load_cursor(r)).collect::<Vec<_>>()
        );
        assert_eq!(current, mix.view(&policy).unwrap().path);
        assert!(
            mix.update_sources(
                vec![(roots[0].clone(), 0), (roots[1].clone(), 0)],
                false,
                &[],
                &policy,
                &AtomicBool::new(false),
                |_| {}
            )
            .is_err()
        );
        assert_eq!(current, mix.view(&policy).unwrap().path);
        // An existing catalog whose files disappear is skipped without blocking the mix.
        for i in 0..4 {
            std::fs::remove_file(roots[1].join(format!("{i}.jpg"))).unwrap();
        }
        for _ in 0..5 {
            mix.step(1, &policy).unwrap();
            assert_eq!(mix.view(&policy).unwrap().root, roots[0]);
        }
    }
    #[test]
    fn reorder_clears_other_persisted_cursors() {
        let (_dir, roots) = fixture();
        let policy = policy();
        let mut mix = open(&roots, [1, 1], &policy);
        for _ in 0..3 {
            mix.step(1, &policy).unwrap();
        }
        mix.reorder(CatalogOrder::Name, true, &policy).unwrap();
        let selected = mix.view(&policy).unwrap().root;
        let other = roots.iter().find(|r| **r != selected).unwrap();
        assert_eq!(load_cursor(other), None);
        drop(mix);
        let reopened = open(&roots, [1, 1], &policy);
        assert!(
            reopened
                .sources
                .iter()
                .find(|s| s.root == *other)
                .unwrap()
                .last
                .is_none()
                || reopened.view(&policy).unwrap().root == *other
                    && reopened.view(&policy).unwrap().position == 0
        );
    }
    #[test]
    fn relocation_discards_stale_history_and_selects_valid_index() {
        let (dir, roots) = fixture();
        let policy = policy();
        let mut mix = open(&roots, [1, 1], &policy);
        mix.step(1, &policy).unwrap();
        mix.step(1, &policy).unwrap();
        let old = mix.view(&policy).unwrap().path.unwrap();
        let destination = dir.path().join("moved.jpg");
        std::fs::rename(&old, &destination).unwrap();
        mix.relocate(&old, &destination, &policy).unwrap();
        let view = mix.view(&policy).unwrap();
        assert!(view.path.unwrap().is_file());
        assert!(view.position < view.total);
        assert_eq!(mix.history.len(), 1);
    }
    #[test]
    fn relocation_preserves_consumed_boundary_after_removal() {
        let (dir, roots) = fixture();
        let policy = policy();
        let mut mix = MixedSlideshow::open(
            vec![(roots[0].clone(), 1)],
            false,
            &[],
            &policy,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        mix.step(1, &policy).unwrap();
        mix.step(1, &policy).unwrap();
        assert_eq!(mix.view(&policy).unwrap().position, 2);
        let old = roots[0].join("0.jpg");
        let dest = dir.path().join("removed.jpg");
        std::fs::rename(&old, &dest).unwrap();
        mix.relocate(&old, &dest, &policy).unwrap();
        assert_eq!(load_cursor(&roots[0]), Some(1));
        assert_eq!(
            mix.view(&policy)
                .unwrap()
                .path
                .unwrap()
                .file_name()
                .unwrap(),
            "2.jpg"
        );
        mix.step(1, &policy).unwrap();
        assert_eq!(
            mix.view(&policy)
                .unwrap()
                .path
                .unwrap()
                .file_name()
                .unwrap(),
            "3.jpg"
        );

        let old = mix.view(&policy).unwrap().path.unwrap();
        let dest = dir.path().join("removed-current.jpg");
        std::fs::rename(&old, &dest).unwrap();
        mix.relocate(&old, &dest, &policy).unwrap();
        // The removed item was last in the folder, so the next item wraps.
        assert_eq!(
            mix.view(&policy)
                .unwrap()
                .path
                .unwrap()
                .file_name()
                .unwrap(),
            "1.jpg"
        );
    }
}
