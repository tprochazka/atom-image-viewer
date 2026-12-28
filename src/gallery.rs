//! Bounded asynchronous gallery access. Filesystem, privacy and SQLite stay off UI.
use crate::localization::{count as trn, format as trf, text as tr};
use crate::{catalog::Catalog, privacy::PrivacySnapshot};
mod group_layout;
mod header_navigation;
pub(crate) mod photo_actions;
#[cfg(test)]
mod photo_actions_visual_tests;
mod removal;
mod search;
#[cfg(test)]
mod strip_visual_tests;
use eframe::egui;
use std::{
    path::PathBuf,
    sync::{Arc, RwLock, mpsc},
};
pub const PAGE_SIZE: u64 = 128;
// Only request the pages covering the viewport. Leave room for an 8K display
// at 65% UI scale, including the partially visible end pages and overscan.
pub const MAX_PAGES: u64 = crate::slideshow::MAX_GRID_WINDOW as u64 / PAGE_SIZE;
const MIN_PLAYBACK_PAGES: u64 = 8;
pub const STRIP_HEIGHT: f32 = 120.0;
const GROUP_HEADER_HEIGHT: f32 = 34.0;
pub(crate) struct RevealSnapshot {
    pub shapes: Vec<egui::epaint::ClippedShape>,
    pub thumbnail: egui::TextureHandle,
    pub origin: egui::Rect,
    pub clip: egui::Rect,
    pub viewport: egui::Rect,
    pub _textures: Vec<egui::TextureHandle>,
}
const GRID_PADDING: f32 = 10.0;
const GRID_HORIZONTAL_PADDING: f32 = 14.0;
const GRID_HEADER_HEIGHT: f32 = 32.0;
const GRID_OPTIONS_MIN_WIDTH: f32 = 40.0;
// Text painted directly on the black canvas uses its own foreground.
// Controls and menus keep the foreground of their themed surfaces.
const CANVAS_TEXT: egui::Color32 = egui::Color32::LIGHT_GRAY;

fn grid_header_height(ui: &egui::Ui) -> f32 {
    let content_height = ui
        .text_style_height(&egui::TextStyle::Body)
        .max(ui.text_style_height(&egui::TextStyle::Button))
        .max(ui.spacing().icon_width);
    // egui buttons can exceed their requested size to fit text and padding.
    (content_height + (2.0 * ui.spacing().button_padding.y).max(12.0))
        .max(ui.spacing().interact_size.y)
        .max(GRID_HEADER_HEIGHT)
}
pub(crate) const MAX_VISIBLE_THUMBNAILS: usize = (PAGE_SIZE * MAX_PAGES) as usize;
const TEXTURE_BUDGET: usize = 96 * 1024 * 1024;
const CACHE_ADAPTER_ID: &str = "thumbnail-cache-adapter";

fn grid_columns(width: f32, scale: f32, scrollbar: f32) -> u64 {
    (((((width - 2.0 * (GRID_HORIZONTAL_PADDING + scrollbar)).max(0.0) + 10.0)
        / (155.0 * scale + 10.0))
        + 0.0001)
        .floor() as u64)
        .clamp(1, 128)
}

fn grid_geometry(width: f32, scale: f32, scrollbar: f32) -> (u64, egui::Vec2, egui::Vec2) {
    let columns = grid_columns(width, scale, scrollbar);
    grid_geometry_with_columns(width, columns, scrollbar)
}

fn grid_geometry_with_columns(
    width: f32,
    columns: u64,
    scrollbar: f32,
) -> (u64, egui::Vec2, egui::Vec2) {
    let usable = (width - 2.0 * (GRID_HORIZONTAL_PADDING + scrollbar)).max(0.0);
    // An unusually wide drawer may leave too little room even for the gaps.
    // Keep all columns inside the viewport rather than overflowing or reflowing.
    let gap = 10.0_f32.min(usable / (2 * columns - 1) as f32);
    let card_width = ((usable - (columns - 1) as f32 * gap) / columns as f32).max(0.0);
    let cell = egui::vec2(card_width, card_width * 140.0 / 155.0);
    (columns, cell, cell + egui::vec2(gap, 10.0))
}

fn grid_cards_right(left: f32, width: f32, scale: f32, scrollbar: f32) -> f32 {
    let (columns, cell, step) = grid_geometry(width, scale, scrollbar);
    left + GRID_HORIZONTAL_PADDING + scrollbar + (columns - 1) as f32 * step.x + cell.x
}

fn file_count(count: u64) -> String {
    trn("file-count", count)
}

fn show_thumbnail_tooltip(
    mut tooltip: egui::Tooltip<'_>,
    name: &str,
) -> Option<egui::InnerResponse<egui::Response>> {
    if !tooltip.popup.is_open() {
        return None;
    }
    let ctx = tooltip.popup.ctx().clone();
    let width = (ctx.content_rect().width() - 32.0).clamp(1.0, 360.0);
    let mut job = egui::text::LayoutJob::simple(
        name.to_owned(),
        egui::TextStyle::Body.resolve(&ctx.global_style()),
        ctx.global_style().visuals.text_color(),
        width,
    );
    job.wrap.max_rows = 3;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    job.halign = egui::Align::Center;
    let galley = ctx.fonts_mut(|fonts| fonts.layout_job(job));
    tooltip.popup = tooltip
        .popup
        .align(egui::RectAlign::BOTTOM)
        .align_alternatives(&[egui::RectAlign::TOP])
        .frame(egui::Frame::popup(&ctx.global_style()).inner_margin(8))
        .width(galley.size().x);
    tooltip.show(|ui| ui.add(egui::Label::new(galley).selectable(false)))
}
fn card_tooltip(
    response: &egui::Response,
    name: &str,
    keyboard: bool,
) -> Option<egui::InnerResponse<egui::Response>> {
    let tooltip = if keyboard {
        if !response.has_focus() {
            return None;
        }
        egui::Tooltip::for_widget(response)
    } else {
        egui::Tooltip::for_enabled(response)
    };
    show_thumbnail_tooltip(tooltip, name)
}
fn filename_layout(
    ui: &egui::Ui,
    name: &str,
    query: &str,
    width: f32,
    font_size: f32,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = width;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let normal = egui::TextFormat {
        font_id: egui::FontId::proportional(font_size),
        color: CANVAS_TEXT,
        ..Default::default()
    };
    let highlight = egui::TextFormat {
        background: crate::theme::accent_text(ui.ctx()).gamma_multiply(0.25),
        color: egui::Color32::WHITE,
        ..normal.clone()
    };
    let mut cursor = 0;
    for range in search::matches(name, query) {
        job.append(&name[cursor..range.start], 0.0, normal.clone());
        job.append(&name[range.clone()], 0.0, highlight.clone());
        cursor = range.end;
    }
    job.append(&name[cursor..], 0.0, normal);
    job
}
#[derive(Clone)]
pub enum Source {
    Paths(Arc<Vec<PathBuf>>),
    FolderMatches {
        paths: Arc<Vec<PathBuf>>,
        positions: Arc<Vec<usize>>,
    },
    Favorites(Arc<Vec<PathBuf>>),
    VerifiedFavorites(Arc<Vec<PathBuf>>),
    FavoriteDatabase(crate::photo_favorites::Query),
    Catalogs(Vec<PathBuf>),
    Prepared(Vec<crate::settings::SlideshowSource>, bool),
    Playback {
        snapshot: Arc<crate::slideshow::PlaybackPreview>,
        version: u64,
    },
}
#[derive(Clone)]
pub struct PlaybackPick {
    pub version: u64,
    pub current: crate::slideshow::PreviewPhoto,
    pub target: crate::slideshow::PreviewPhoto,
}
#[derive(Clone)]
pub struct Item {
    pub index: u64,
    pub path: PathBuf,
    pub root: Option<PathBuf>,
    pub source_position: u64,
    pub playback: Option<PlaybackPick>,
}
pub struct Page {
    groups: Option<Arc<group_layout::GroupIndex>>,
    pub generation: u64,
    pub start: u64,
    pub total: u64,
    pub current: Option<u64>,
    pub items: Vec<Item>,
    pub unavailable: usize,
}
pub struct Request {
    group_root: Option<PathBuf>,
    pub revision: u64,
    pub generation: u64,
    pub start: u64,
    pub pages: u64,
    pub origin: u64,
    pub source: Source,
    pub current: Option<PathBuf>,
}
pub struct Reply {
    pub revision: u64,
    pub generation: u64,
    pub result: Result<Page, String>,
    prepared_pending: bool,
}
enum Work {
    Page(Request),
    Release(mpsc::Sender<()>),
}
pub struct Worker {
    tx: mpsc::Sender<Work>,
    pub rx: mpsc::Receiver<Reply>,
    cancel: Arc<std::sync::atomic::AtomicU64>,
}
fn allowed(policy: &RwLock<PrivacySnapshot>, path: &std::path::Path) -> bool {
    crate::privacy::allows_worker(policy, path)
}
enum OpenSource {
    Paths(Arc<Vec<PathBuf>>, bool),
    FavoriteDatabase(Arc<crate::photo_favorites::Reader>),
    FolderMatches {
        paths: Arc<Vec<PathBuf>>,
        positions: Arc<Vec<usize>>,
    },
    Catalogs(Vec<(PathBuf, Catalog)>),
    Prepared(Box<PreparedGallery>),
    Playback {
        snapshot: Arc<crate::slideshow::PlaybackPreview>,
        version: u64,
    },
}
struct PreparedGallery {
    mix: crate::slideshow::MixedSlideshow,
    planner: crate::slideshow::PlaybackGridPlanner,
}

struct OpenGallery {
    groups: Option<Arc<group_layout::GroupIndex>>,
    group_root: Option<PathBuf>,
    generation: u64,
    source: OpenSource,
    total: u64,
    current: Option<u64>,
    current_path: Option<PathBuf>,
    unavailable: usize,
    prepared_pending: bool,
}
impl OpenGallery {
    fn open(
        r: &Request,
        policy: &RwLock<PrivacySnapshot>,
        cancelled: &impl Fn() -> bool,
    ) -> anyhow::Result<Self> {
        let mut total = 0;
        let mut current = None;
        let mut unavailable = 0;
        let source = match &r.source {
            Source::Prepared(specs, repeat) => {
                let mix = crate::slideshow::MixedSlideshow::prepare_with_repeat(
                    specs.clone(),
                    policy,
                    *repeat,
                )?;
                let planner = crate::slideshow::PlaybackGridPlanner::new(&mix, policy)?;
                current = Some(r.origin);
                total = PAGE_SIZE;
                OpenSource::Prepared(Box::new(PreparedGallery { mix, planner }))
            }
            Source::Paths(paths) | Source::Favorites(paths) | Source::VerifiedFavorites(paths) => {
                total = paths.len() as u64;
                current = r
                    .current
                    .as_ref()
                    .and_then(|p| paths.iter().position(|v| v == p))
                    .map(|v| v as u64);
                OpenSource::Paths(
                    paths.clone(),
                    matches!(r.source, Source::VerifiedFavorites(_)),
                )
            }
            Source::FavoriteDatabase(query) => {
                anyhow::ensure!(query.permitted(policy), tr("privacy-policy-unavailable"));
                let reader = crate::photo_favorites::Reader::open(query)?;
                total = reader.total;
                if let Some(path) = &r.current {
                    current = reader.position(path)?;
                }
                OpenSource::FavoriteDatabase(reader)
            }
            Source::FolderMatches { paths, positions } => {
                total = positions.len() as u64;
                current = r
                    .current
                    .as_ref()
                    .and_then(|path| positions.iter().position(|i| &paths[*i] == path))
                    .map(|i| i as u64);
                OpenSource::FolderMatches {
                    paths: paths.clone(),
                    positions: positions.clone(),
                }
            }
            Source::Playback { snapshot, version } => {
                total = snapshot.photos.len() as u64;
                current = Some(snapshot.current_index as u64);
                OpenSource::Playback {
                    snapshot: snapshot.clone(),
                    version: *version,
                }
            }
            Source::Catalogs(roots) => {
                let mut catalogs = vec![];
                for root in roots {
                    if !allowed(policy, root) {
                        continue;
                    }
                    match Catalog::open(root) {
                        Ok(db) => {
                            if current.is_none()
                                && let Some(path) = &r.current
                                && let Some(pos) = db.position_of(path)?
                            {
                                current = Some(total + pos);
                            }
                            total += db.len();
                            catalogs.push((root.clone(), db));
                        }
                        Err(_) => unavailable += 1,
                    }
                }
                OpenSource::Catalogs(catalogs)
            }
        };
        let groups = if let Some(root) = &r.group_root {
            let snapshot = policy
                .read()
                .map_err(|_| anyhow::anyhow!(tr("privacy-policy-unavailable")))?
                .clone();
            let permitted = |parent: &std::path::Path| {
                snapshot.unlocked || snapshot.folders.is_empty() || snapshot.allows(parent)
            };
            let index = match &source {
                OpenSource::Paths(paths, _) => Some(
                    group_layout::GroupIndex::build(paths.iter(), root, permitted, cancelled)
                        .ok_or_else(|| anyhow::anyhow!(tr("grouping-cancelled")))?,
                ),
                OpenSource::FolderMatches { paths, positions } => Some(
                    group_layout::GroupIndex::build(
                        positions.iter().map(|i| &paths[*i]),
                        root,
                        permitted,
                        cancelled,
                    )
                    .ok_or_else(|| anyhow::anyhow!(tr("grouping-cancelled")))?,
                ),
                _ => None,
            };
            let current = policy
                .read()
                .map_err(|_| anyhow::anyhow!(tr("privacy-policy-unavailable")))?;
            anyhow::ensure!(
                crate::privacy::same_policy(&current, &snapshot),
                tr("privacy-policy-changed-while-grouping")
            );
            index.filter(|index| !index.groups.is_empty()).map(Arc::new)
        } else {
            None
        };
        Ok(Self {
            groups,
            group_root: r.group_root.clone(),
            generation: r.generation,
            source,
            total,
            current,
            current_path: r.current.clone(),
            unavailable,
            prepared_pending: false,
        })
    }
    fn update_current(&mut self, path: Option<&PathBuf>) -> anyhow::Result<()> {
        if self.current_path.as_ref() == path {
            return Ok(());
        }
        self.current_path = path.cloned();
        self.current = None;
        let Some(path) = path else { return Ok(()) };
        match &self.source {
            OpenSource::Prepared(_) => {
                self.current = Some(0);
            }
            OpenSource::Paths(paths, _) => {
                self.current = paths.iter().position(|p| p == path).map(|n| n as u64)
            }
            OpenSource::FavoriteDatabase(reader) => self.current = reader.position(path)?,
            OpenSource::FolderMatches { paths, positions } => {
                self.current = positions
                    .iter()
                    .position(|i| &paths[*i] == path)
                    .map(|i| i as u64);
            }
            OpenSource::Playback { snapshot, .. } => {
                self.current = Some(snapshot.current_index as u64);
            }
            OpenSource::Catalogs(catalogs) => {
                let mut base = 0;
                for (_, db) in catalogs {
                    if let Some(pos) = db.position_of(path)? {
                        self.current = Some(base + pos);
                        break;
                    }
                    base += db.len();
                }
            }
        }
        Ok(())
    }
    fn page(&mut self, r: &Request, policy: &RwLock<PrivacySnapshot>) -> anyhow::Result<Page> {
        if let OpenSource::Prepared(prepared) = &mut self.source {
            let PreparedGallery { mix, planner } = prepared.as_mut();
            let start = r.start / PAGE_SIZE * PAGE_SIZE;
            let logical = start as i64 - r.origin as i64;
            let mut result = planner.window(
                mix,
                logical,
                (PAGE_SIZE * r.pages.clamp(1, MAX_PAGES)) as usize,
                policy,
            )?;
            // Continue the bounded planner on this worker, never animate a seek
            // through all source-index positions on the UI thread.
            for _ in 0..8 {
                if !result.pending || result.truncated {
                    break;
                }
                result = planner.window(
                    mix,
                    logical,
                    (PAGE_SIZE * r.pages.clamp(1, MAX_PAGES)) as usize,
                    policy,
                )?;
            }
            self.prepared_pending = result.pending && !result.truncated;
            let total = r.origin
                + result.known_end
                + if result.complete || result.truncated {
                    0
                } else {
                    PAGE_SIZE
                };
            return Ok(Page {
                groups: self.groups.clone(),
                generation: r.generation,
                start,
                total,
                current: Some(r.origin),
                unavailable: 0,
                items: result
                    .items
                    .into_iter()
                    .map(|p| Item {
                        index: (r.origin as i64 + p.offset as i64) as u64,
                        path: p.path,
                        root: Some(p.root),
                        source_position: p.position,
                        playback: None,
                    })
                    .collect(),
            });
        }
        let start = r.start / PAGE_SIZE * PAGE_SIZE;
        let end = start
            .saturating_add(PAGE_SIZE * r.pages.clamp(1, MAX_PAGES))
            .min(self.total);
        let mut page = Page {
            groups: self.groups.clone(),
            generation: r.generation,
            start,
            total: self.total,
            current: self.current,
            items: vec![],
            unavailable: self.unavailable,
        };
        match &self.source {
            OpenSource::Prepared(_) => unreachable!(),
            OpenSource::FavoriteDatabase(reader) => {
                let Source::FavoriteDatabase(query) = &r.source else {
                    unreachable!()
                };
                anyhow::ensure!(query.permitted(policy), tr("privacy-policy-unavailable"));
                page.items = reader
                    .page(start, end.saturating_sub(start))?
                    .into_iter()
                    .enumerate()
                    .map(|(offset, path)| {
                        let index = start + offset as u64;
                        Item {
                            index,
                            path,
                            root: None,
                            source_position: index,
                            playback: None,
                        }
                    })
                    .collect();
            }
            OpenSource::Paths(paths, verified) => {
                for i in start..end {
                    let path = &paths[i as usize];
                    if *verified || allowed(policy, path) {
                        page.items.push(Item {
                            index: i,
                            path: path.clone(),
                            root: None,
                            source_position: i,
                            playback: None,
                        });
                    }
                }
            }
            OpenSource::FolderMatches { paths, positions } => {
                for i in start..end {
                    let source_position = positions[i as usize];
                    let path = &paths[source_position];
                    if allowed(policy, path) {
                        page.items.push(Item {
                            index: i,
                            path: path.clone(),
                            root: None,
                            source_position: source_position as u64,
                            playback: None,
                        });
                    }
                }
            }
            OpenSource::Playback { snapshot, version } => {
                let current = &snapshot.photos[snapshot.current_index];
                for i in start..end {
                    let photo = &snapshot.photos[i as usize];
                    page.items.push(Item {
                        index: i,
                        path: photo.path.clone(),
                        root: Some(photo.root.clone()),
                        source_position: photo.position,
                        playback: Some(PlaybackPick {
                            version: *version,
                            current: current.clone(),
                            target: photo.clone(),
                        }),
                    });
                }
            }
            OpenSource::Catalogs(catalogs) => {
                let mut base = 0;
                for (root, db) in catalogs {
                    let next = base + db.len();
                    if allowed(policy, root) {
                        for i in start.max(base)..end.min(next) {
                            let pos = i - base;
                            if let Some(path) = db.get(pos)?
                                && allowed(policy, &path)
                            {
                                page.items.push(Item {
                                    index: i,
                                    path,
                                    root: Some(root.clone()),
                                    source_position: pos,
                                    playback: None,
                                });
                            }
                        }
                    }
                    base = next;
                }
            }
        }
        Ok(page)
    }
}
impl Worker {
    pub fn new(ctx: egui::Context, policy: Arc<RwLock<PrivacySnapshot>>) -> Self {
        let (tx, commands) = mpsc::channel::<Work>();
        let (replies, rx) = mpsc::channel();
        let cancel = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let worker_cancel = cancel.clone();
        std::thread::Builder::new()
            .name("gallery-pages".into())
            .spawn(move || {
                let mut open: Option<OpenGallery> = None;
                let mut pending = None;
                loop {
                    let work = match pending.take().or_else(|| commands.recv().ok()) {
                        Some(work) => work,
                        None => break,
                    };
                    let mut r = match work {
                        Work::Release(ack) => {
                            open = None;
                            let _ = ack.send(());
                            continue;
                        }
                        Work::Page(r) => r,
                    };
                    while let Ok(next) = commands.try_recv() {
                        match next {
                            Work::Page(next) => r = next,
                            release @ Work::Release(_) => {
                                pending = Some(release);
                                break;
                            }
                        }
                    }
                    // If a release is pending, discard the older request and close immediately.
                    if pending.is_some() {
                        continue;
                    }
                    let token = worker_cancel.load(std::sync::atomic::Ordering::Acquire);
                    let cancelled =
                        || worker_cancel.load(std::sync::atomic::Ordering::Acquire) != token;
                    let result = (|| -> anyhow::Result<Page> {
                        if open.as_ref().is_none_or(|s| {
                            s.generation != r.generation || s.group_root != r.group_root
                        }) {
                            open = Some(OpenGallery::open(&r, &policy, &cancelled)?);
                        }
                        open.as_mut().unwrap().update_current(r.current.as_ref())?;
                        open.as_mut().unwrap().page(&r, &policy)
                    })()
                    .map_err(|e| e.to_string());
                    if cancelled() {
                        continue;
                    }
                    if replies
                        .send(Reply {
                            revision: r.revision,
                            generation: r.generation,
                            result,
                            prepared_pending: open.as_ref().is_some_and(|s| s.prepared_pending),
                        })
                        .is_err()
                    {
                        break;
                    }
                    ctx.request_repaint();
                }
            })
            .expect("gallery worker");
        Self { tx, rx, cancel }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Context {
    Playback,
    Folder,
    Favorites,
    Slideshow,
}
#[derive(Clone, PartialEq, Eq)]
struct GlowKey {
    path: PathBuf,
    occurrence: i64,
    full: bool,
}
#[derive(Clone)]
struct GlowSlot {
    key: GlowKey,
    rect: egui::Rect,
    alpha: f32,
}
#[derive(Default)]
struct GlowState {
    candidate: Option<GlowKey>,
    pointer: Option<egui::Pos2>,
    since: f64,
    keyboard: bool,
    slots: Vec<GlowSlot>,
}
impl GlowState {
    #[cfg(test)]
    fn advance(
        &mut self,
        candidate: Option<(GlowKey, egui::Rect)>,
        pointer: Option<egui::Pos2>,
        now: f64,
        dt: f32,
        reduce_motion: bool,
    ) -> bool {
        self.advance_when_settled(candidate, pointer, now, dt, reduce_motion, true)
    }
    fn advance_when_settled(
        &mut self,
        candidate: Option<(GlowKey, egui::Rect)>,
        pointer: Option<egui::Pos2>,
        now: f64,
        dt: f32,
        reduce_motion: bool,
        frame_settled: bool,
    ) -> bool {
        let key = candidate.as_ref().map(|c| c.0.clone());
        let moved = match (self.pointer, pointer) {
            (Some(a), Some(b)) => a.distance_sq(b) > 0.01,
            (None, None) => false,
            _ => true,
        };
        if self.candidate != key || self.keyboard && moved {
            self.candidate = key.clone();
            self.since = now;
        }
        self.pointer = pointer;
        let delay = if self.keyboard { 0.12 } else { 0.02 };
        let ready = key.is_some() && now - self.since >= delay && (!self.keyboard || frame_settled);
        if ready
            && let Some((key, rect)) = candidate.as_ref()
            && !self.slots.iter().any(|s| &s.key == key)
        {
            if self.slots.len() == 2 {
                self.slots.remove(0);
            }
            self.slots.push(GlowSlot {
                key: key.clone(),
                rect: *rect,
                alpha: 0.0,
            });
        }
        for slot in &mut self.slots {
            let active = ready && key.as_ref() == Some(&slot.key);
            slot.alpha = if reduce_motion {
                if active { 1.0 } else { 0.0 }
            } else if active {
                (slot.alpha + dt / if self.keyboard { 0.16 } else { 0.08 }).min(1.0)
            } else {
                (slot.alpha - dt / if self.keyboard { 0.18 } else { 0.10 }).max(0.0)
            };
        }
        self.slots
            .retain(|s| s.alpha > 0.0 || (ready && key.as_ref() == Some(&s.key)));
        (key.is_some() && !ready) || self.slots.iter().any(|s| s.alpha > 0.0 && s.alpha < 1.0)
    }
}

fn glow_candidate(
    keyboard: bool,
    hover: Option<(GlowKey, egui::Rect)>,
    focus: Option<(GlowKey, egui::Rect)>,
) -> Option<(GlowKey, egui::Rect)> {
    if keyboard { focus } else { hover }
}

fn grid_focus_matches(
    focused: Option<egui::Id>,
    grid_id: Option<egui::Id>,
    pending_origin: Option<Option<egui::Id>>,
    pending: bool,
) -> bool {
    focused.is_none() || focused == grid_id || pending && pending_origin == Some(focused)
}

fn glow_ring_alpha(alpha: f32, distance: f32) -> u8 {
    let t = (distance / 14.0).clamp(0.0, 1.0);
    (alpha * 155.0 * (1.0 - t).powi(3)).round() as u8
}

fn filmstrip_glow_color(alpha: f32, distance: f32) -> egui::Color32 {
    let distance = distance.max(0.0);
    let white = glow_ring_alpha(1.0, distance) as f32;
    let outline = 70.0 * (1.0 - distance / 2.0).max(0.0).powi(2);
    let shadow = 120.0 * (1.0 - distance / 8.0).max(0.0).powi(2);
    // Composite white over black, then scale the whole effect with the existing
    // glow animation. One mesh carries both layers and stays on the same frame.
    let opacity = white + (outline + shadow) * (1.0 - white / 255.0);
    let white = (white * alpha).round() as u8;
    egui::Color32::from_rgba_premultiplied(white, white, white, (opacity * alpha).round() as u8)
}

#[cfg(test)]
pub(crate) fn visual_card_glow(rect: egui::Rect) -> egui::Shape {
    card_glow(rect, 1.0, false)
}

/// Adjacent bands share vertices: no gaps between strokes, no abrupt outer edge.
fn card_glow(rect: egui::Rect, alpha: f32, filmstrip: bool) -> egui::Shape {
    const SEGMENTS: usize = 16;
    const POINTS: usize = 4 * (SEGMENTS + 1);
    let mut mesh = egui::Mesh::default();
    // Underlap the card edge so antialiasing and pixel snapping cannot open a dark seam.
    for band in 0..=16 {
        let distance = band as f32 - 2.0;
        let outer = rect.expand(distance);
        let radius = 10.0 + distance;
        let color = if filmstrip {
            filmstrip_glow_color(alpha, distance)
        } else {
            egui::Color32::from_white_alpha(glow_ring_alpha(alpha, distance))
        };
        let corners = [
            (
                outer.left_top() + egui::vec2(radius, radius),
                std::f32::consts::PI,
            ),
            (
                outer.right_top() + egui::vec2(-radius, radius),
                1.5 * std::f32::consts::PI,
            ),
            (outer.right_bottom() - egui::vec2(radius, radius), 0.0),
            (
                outer.left_bottom() + egui::vec2(radius, -radius),
                0.5 * std::f32::consts::PI,
            ),
        ];
        for (center, start) in corners {
            for step in 0..=SEGMENTS {
                let angle = start + step as f32 / SEGMENTS as f32 * std::f32::consts::FRAC_PI_2;
                mesh.colored_vertex(
                    center + egui::vec2(angle.cos(), angle.sin()) * radius,
                    color,
                );
            }
        }
        if band > 0 {
            let current = band as u32 * POINTS as u32;
            let previous = current - POINTS as u32;
            for i in 0..POINTS as u32 {
                let next = (i + 1) % POINTS as u32;
                mesh.add_triangle(previous + i, current + i, current + next);
                mesh.add_triangle(previous + i, current + next, previous + next);
            }
        }
    }
    egui::Shape::mesh(mesh)
}

struct FavoritePending {
    paths: Arc<Vec<PathBuf>>,
    allowed: Vec<bool>,
    remaining: usize,
    token: u64,
    policy: (u64, bool, Vec<PathBuf>),
}

pub struct State {
    locked_folder_snapshot: bool,
    photo_actions: std::collections::VecDeque<photo_actions::PhotoAction>,
    favorites: Arc<std::collections::HashSet<PathBuf>>,
    photo_capability: Option<(u64, u64, PathBuf, bool, bool)>,
    favorite_removed_during_verification: std::collections::HashSet<PathBuf>,
    folder_tree: Option<crate::folder_tree::FolderTree>,
    folder_drag_start: Option<f32>,
    favorite_folders: Vec<PathBuf>,
    virtual_origin: u64,
    toolbar_focus: bool,
    tree_focus_pending: bool,
    folder_root: Option<PathBuf>,
    folder_recursive: bool,
    show_names: bool,
    header_navigation: header_navigation::HeaderNavigation,
    filename_font_size: f32,
    search_query: String,
    search_worker: Option<search::Worker>,
    search_key: Option<(usize, String)>,
    search_token: Option<u64>,
    search_source: Option<Source>,
    sort_options: (crate::library::Sort, bool),
    sort_change: Option<(crate::library::Sort, bool)>,
    sort_enabled: bool,
    recursive_change: Option<bool>,
    pub context: Context,
    pub expanded: bool,
    pub grid_available: bool,
    playback_pending: bool,
    pub(crate) slideshow_unlock_requested: bool,
    pub(crate) favorites_open_folder_requested: bool,
    empty_favorites_action: Option<(egui::Id, egui::Rect)>,
    hold_playback_prefixes: bool,
    playback_grid: bool,
    grid_known_end: u64,
    grid_backward_limit: Option<u64>,
    grid_complete: bool,
    grid_truncated: bool,
    grid_demand: Option<u64>,
    playback_viewport: std::ops::Range<u64>,
    pub generation: u64,
    pub source: Option<Source>,
    worker: Option<Worker>,
    favorite_worker: Option<Worker>,
    favorite_database: Option<crate::photo_favorites::Query>,
    favorite_anchor: Option<PathBuf>,
    thumbnails: Option<crate::thumbnails::Worker>,
    favorite_verifier: Option<crate::favorite_verify::Verifier>,
    favorite_pending: Option<FavoritePending>,
    page: Option<Page>,
    requested: Option<(u64, u64)>,
    tombstones: std::collections::HashSet<PathBuf>,
    hidden_grid_indices: std::collections::HashSet<u64>,
    thumb_batch: Vec<(PathBuf, u32)>,
    active_thumbnails: std::collections::HashSet<PathBuf>,
    textures: std::collections::HashMap<PathBuf, egui::TextureHandle>,
    loading_since: std::collections::HashMap<PathBuf, std::time::Instant>,
    failed_thumbnails: std::collections::HashSet<PathBuf>,
    deferred_thumbnails: std::collections::HashMap<PathBuf, usize>,
    was_expanded: bool,
    grid_opened: Option<std::time::Instant>,
    chrome_opacity: f32,
    texture_sizes: std::collections::HashMap<PathBuf, u32>,
    texture_arrivals: std::collections::HashMap<PathBuf, std::time::Instant>,
    texture_recency: std::collections::HashMap<PathBuf, u64>,
    texture_lru: std::collections::BTreeMap<u64, PathBuf>,
    texture_bytes: usize,
    active_bytes: usize,
    texture_clock: u64,
    cache_monitor: crate::memory_budget::Monitor,
    cache_budget: usize,
    cache_manual_limit: Option<usize>,
    glow: GlowState,
    selection_frame: Option<egui::Rect>,
    selection_content_origin: Option<(bool, egui::Pos2)>,
    selection_velocity: [egui::Vec2; 2],
    strip_target_offset: Option<f32>,
    strip_velocity: f32,
    error: Option<String>,
    focus_selection: bool,
    grid_focus_intent: bool,
    grid_focus_id: Option<egui::Id>,
    pending_focus_origin: Option<Option<egui::Id>>,
    pending_tree_origin: Option<Option<egui::Id>>,
    pub selection: Option<u64>,
    center: bool,
    columns: u64,
    group_layout: Option<Arc<group_layout::GroupLayout>>,
    group_header_height: f32,
    grid_scale: f32,
    grid_step: egui::Vec2,
    grid_gutter: f32,
    // Column count follows the whole gallery canvas; the drawer only scales cards.
    grid_reference_width: f32,
    grid_wheel_remainder: f32,
    grid_rect: Option<egui::Rect>,
    visible_card_rects: Vec<(u64, egui::Rect, egui::Rect)>,
    grid_offset: f32,
    manual_grid_scroll: bool,
    grid_scroll_id: Option<egui::Id>,
    grid_anchor: Option<(u64, f32)>,
    item_focused: bool,
    recenter_current: bool,
    revision: u64,
    policy_identity: Option<(u64, bool, Vec<PathBuf>)>,
    strip_offset: f32,
    removal_motion: removal::Motion,
    removal_direction: i64,
    pending_grid_removal: Option<u64>,
    pending_grid_rename: Option<PathBuf>,
    strip_rect: Option<egui::Rect>,
    strip_id: Option<egui::Id>,
    strip_hovered: bool,
    strip_leave_deadline: Option<std::time::Instant>,
    strip_shift: i64,
    strip_snap: bool,
    detail_selection: Option<u64>,
    last_strip_frame: Option<u64>,
}
#[cfg(test)]
impl State {
    pub(crate) fn product_fixture(
        ctx: &egui::Context,
        policy: Arc<RwLock<PrivacySnapshot>>,
        root: PathBuf,
        paths: Vec<PathBuf>,
        thumbnails: &std::collections::HashMap<PathBuf, Arc<egui::ColorImage>>,
        expanded: bool,
        tree_open: bool,
    ) -> Self {
        let identity = policy
            .read()
            .ok()
            .map(|p| (p.epoch, p.unlocked, p.folders.clone()));
        let paths = Arc::new(paths);
        let items = paths
            .iter()
            .enumerate()
            .map(|(n, path)| Item {
                index: n as u64,
                path: path.clone(),
                root: Some(root.clone()),
                source_position: n as u64,
                playback: None,
            })
            .collect();
        let mut textures = std::collections::HashMap::new();
        let mut sizes = std::collections::HashMap::new();
        for (n, path) in paths
            .iter()
            .enumerate()
            .filter(|(_, p)| thumbnails.contains_key(*p))
        {
            textures.insert(
                path.clone(),
                ctx.load_texture(
                    format!("product-thumb-{n}"),
                    thumbnails[path].clone(),
                    egui::TextureOptions::LINEAR,
                ),
            );
            sizes.insert(path.clone(), 512);
        }
        let mut tree = crate::folder_tree::FolderTree::new(ctx.clone(), policy);
        tree.set_product_paths(root.clone(), &paths);
        tree.open = tree_open;
        let (tx, _commands) = mpsc::channel();
        let (_sender, rx) = mpsc::channel();
        let mut state = Self {
            folder_tree: Some(tree),
            folder_root: Some(root),
            folder_recursive: true,
            expanded,
            source: Some(Source::Paths(paths.clone())),
            worker: Some(Worker {
                tx,
                rx,
                cancel: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            }),
            page: Some(Page {
                groups: None,
                generation: 0,
                start: 0,
                total: paths.len() as u64,
                current: Some(0),
                items,
                unavailable: 0,
            }),
            texture_sizes: sizes,
            selection: Some(0),
            focus_selection: true,
            grid_focus_intent: true,
            policy_identity: identity,
            glow: GlowState {
                keyboard: true,
                ..Default::default()
            },
            ..Default::default()
        };
        for (path, texture) in textures {
            state.insert_texture(path, texture);
        }
        state
    }
    pub(crate) fn visual_fixture(
        ctx: &egui::Context,
        policy: Arc<RwLock<PrivacySnapshot>>,
        root: PathBuf,
    ) -> Self {
        let paths: Arc<Vec<PathBuf>> = Arc::new(
            (0..24)
                .map(|n| root.join(format!("photo-{n}.jpg")))
                .collect(),
        );
        let items = paths
            .iter()
            .enumerate()
            .map(|(n, path)| Item {
                index: n as u64,
                path: path.clone(),
                root: Some(root.clone()),
                source_position: n as u64,
                playback: None,
            })
            .collect();
        let (tx, _commands) = mpsc::channel();
        let (_send, rx) = mpsc::channel();
        let mut tree = crate::folder_tree::FolderTree::new(ctx.clone(), policy);
        tree.open = true;
        let mut textures = std::collections::HashMap::new();
        for (n, path) in paths.iter().enumerate() {
            let mut image = egui::ColorImage::filled([96, 80], egui::Color32::BLACK);
            for y in 0..80 {
                for x in 0..96 {
                    image.pixels[y * 96 + x] = egui::Color32::from_rgb(
                        ((x * 2 + n * 37) % 256) as u8,
                        ((y * 3 + n * 53) % 256) as u8,
                        (((x + y) * 2 + n * 23) % 256) as u8,
                    );
                }
            }
            textures.insert(
                path.clone(),
                ctx.load_texture(
                    format!("visual-thumb-{n}"),
                    image,
                    egui::TextureOptions::LINEAR,
                ),
            );
        }
        let mut state = Self {
            folder_tree: Some(tree),
            folder_root: Some(root),
            expanded: true,
            source: Some(Source::Paths(paths)),
            worker: Some(Worker {
                tx,
                rx,
                cancel: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            }),
            page: Some(Page {
                groups: None,
                generation: 0,
                start: 0,
                total: 24,
                current: Some(0),
                items,
                unavailable: 0,
            }),
            selection: Some(0),
            focus_selection: true,
            grid_focus_intent: true,
            glow: GlowState {
                keyboard: true,
                ..Default::default()
            },
            ..Default::default()
        };
        for (path, texture) in textures {
            state.insert_texture(path, texture);
        }
        state
    }
    pub(crate) fn visual_geometry(&self) -> (Option<egui::Rect>, Option<egui::Rect>, bool) {
        (
            self.selection_frame,
            self.grid_rect,
            self.glow.slots.iter().any(|slot| slot.alpha > 0.99),
        )
    }
}
impl Default for State {
    fn default() -> Self {
        Self {
            locked_folder_snapshot: false,
            folder_tree: None,
            folder_drag_start: None,
            favorite_folders: Vec::new(),
            virtual_origin: 0,
            toolbar_focus: false,
            tree_focus_pending: false,
            folder_root: None,
            folder_recursive: false,
            show_names: false,
            header_navigation: Default::default(),
            filename_font_size: 14.0,
            search_query: String::new(),
            search_worker: None,
            search_key: None,
            search_token: None,
            search_source: None,
            sort_options: (crate::library::Sort::Name, false),
            sort_change: None,
            sort_enabled: true,
            recursive_change: None,
            context: Context::Folder,
            expanded: false,
            grid_available: false,
            playback_pending: false,
            slideshow_unlock_requested: false,
            favorites_open_folder_requested: false,
            empty_favorites_action: None,
            hold_playback_prefixes: false,
            playback_grid: false,
            grid_known_end: 0,
            grid_backward_limit: None,
            grid_complete: false,
            grid_truncated: false,
            grid_demand: None,
            playback_viewport: 0..0,
            generation: 0,
            source: None,
            worker: None,
            favorite_worker: None,
            favorite_database: None,
            favorite_anchor: None,
            thumbnails: None,
            favorite_verifier: None,
            favorite_pending: None,
            page: None,
            requested: None,
            tombstones: Default::default(),
            hidden_grid_indices: Default::default(),
            thumb_batch: vec![],
            active_thumbnails: Default::default(),
            textures: Default::default(),
            loading_since: Default::default(),
            failed_thumbnails: Default::default(),
            deferred_thumbnails: Default::default(),
            was_expanded: false,
            grid_opened: None,
            chrome_opacity: 1.0,
            texture_sizes: Default::default(),
            texture_arrivals: Default::default(),
            texture_recency: Default::default(),
            texture_lru: Default::default(),
            texture_bytes: 0,
            active_bytes: 0,
            texture_clock: 0,
            cache_monitor: Default::default(),
            cache_budget: TEXTURE_BUDGET,
            cache_manual_limit: None,
            glow: GlowState::default(),
            selection_frame: None,
            selection_content_origin: None,
            selection_velocity: [egui::Vec2::ZERO; 2],
            strip_target_offset: None,
            strip_velocity: 0.0,
            error: None,
            focus_selection: false,
            grid_focus_intent: false,
            grid_focus_id: None,
            pending_focus_origin: None,
            pending_tree_origin: None,
            selection: None,
            center: false,
            columns: 1,
            group_layout: None,
            group_header_height: GROUP_HEADER_HEIGHT,
            grid_scale: 1.0,
            grid_step: egui::vec2(165.0, 150.0),
            grid_gutter: 0.0,
            grid_reference_width: 0.0,
            grid_wheel_remainder: 0.0,
            grid_rect: None,
            visible_card_rects: Vec::new(),
            grid_offset: 0.0,
            manual_grid_scroll: false,
            grid_scroll_id: None,
            grid_anchor: None,
            photo_actions: Default::default(),
            favorites: Default::default(),
            photo_capability: None,
            favorite_removed_during_verification: Default::default(),
            item_focused: false,
            recenter_current: false,
            revision: 0,
            policy_identity: None,
            strip_offset: 0.0,
            removal_motion: removal::Motion::default(),
            removal_direction: 1,
            pending_grid_removal: None,
            pending_grid_rename: None,
            strip_rect: None,
            strip_id: None,
            strip_hovered: false,
            strip_leave_deadline: None,
            strip_shift: 0,
            strip_snap: true,
            detail_selection: None,
            last_strip_frame: None,
        }
    }
}
impl State {
    pub(crate) fn capture_reveal(
        &self,
        ctx: &egui::Context,
        item: &Item,
    ) -> Option<RevealSnapshot> {
        let (_, origin, clip) = self
            .visible_card_rects
            .iter()
            .find(|(index, _, _)| *index == item.index)?;
        if !origin.intersect(*clip).is_positive() {
            return None;
        }
        let thumbnail = self.textures.get(&item.path)?.clone();
        let shapes = ctx.graphics_mut(|graphics| {
            ["gallery-panel", "folder-drawer", "folder-edge"]
                .into_iter()
                .filter(|id| *id == "gallery-panel" || self.has_open_folder_tree())
                .flat_map(|name| {
                    graphics
                        .get(egui::LayerId::new(
                            egui::Order::Foreground,
                            egui::Id::unique(name),
                        ))
                        .map(|list| list.all_entries().cloned().collect::<Vec<_>>())
                        .unwrap_or_default()
                })
                .collect::<Vec<_>>()
        });
        if shapes.is_empty() {
            return None;
        }
        Some(RevealSnapshot {
            shapes,
            thumbnail,
            origin: *origin,
            clip: *clip,
            viewport: ctx.content_rect(),
            _textures: self
                .active_thumbnails
                .iter()
                .filter_map(|path| self.textures.get(path).cloned())
                .collect(),
        })
    }
    pub(crate) fn prepare_rename_reselect(&mut self, old: &std::path::Path, new: &std::path::Path) {
        if self.expanded {
            self.pending_grid_rename = self
                .page
                .as_ref()
                .and_then(|page| {
                    page.items
                        .iter()
                        .find(|item| Some(item.index) == self.selection)
                })
                .map(|item| {
                    if item.path.as_path() == old {
                        new.to_owned()
                    } else {
                        item.path.clone()
                    }
                });
        }
    }
    pub(crate) fn set_removal_direction(&mut self, direction: i64) {
        self.removal_direction = if direction < 0 { -1 } else { 1 };
    }
    pub fn stage_deleted(&mut self, path: &PathBuf) {
        if self.expanded
            && let Some(page) = &self.page
            && let Some(removed) = page
                .items
                .iter()
                .find(|item| &item.path == path)
                .map(|item| item.index)
            && let Some(selected) = self.selection
        {
            let target = if selected == removed {
                if self.removal_direction < 0 {
                    removed.saturating_sub(1)
                } else {
                    removed
                }
            } else if selected > removed {
                selected - 1
            } else {
                selected
            };
            self.pending_grid_removal = Some(target);
        }
        self.removal_direction = 1;
        self.removal_motion.remove(path, self.expanded);
        self.tombstones.insert(path.clone());
        if let Some(page) = &mut self.page {
            page.items.retain(|item| &item.path != path);
        }
        self.remove_texture(path);
        self.loading_since.remove(path);
        self.failed_thumbnails.remove(path);
        self.deferred_thumbnails.remove(path);
        self.thumb_batch.retain(|(p, _)| p != path);
        self.active_thumbnails.remove(path);
    }
    pub(crate) fn retry_thumbnails_after_codec_install(&mut self) {
        self.clear_thumb_batch();
        if let Some(worker) = &mut self.thumbnails {
            worker.request(self.generation, vec![]);
        }
    }

    pub(crate) fn invalidate_photo_thumbnail(&mut self, path: &PathBuf) {
        self.remove_texture(path);
        self.loading_since.remove(path);
        self.failed_thumbnails.remove(path);
        self.deferred_thumbnails.remove(path);
        self.thumb_batch.retain(|(candidate, _)| candidate != path);
        self.active_thumbnails.remove(path);
        if let Some(worker) = &mut self.thumbnails {
            worker.request(self.generation, vec![]);
        }
    }
    pub fn restore_deleted(&mut self, path: &PathBuf) {
        self.removal_motion.restore(path);
        self.tombstones.remove(path);
    }
    pub fn sync_policy(&mut self, policy: &Arc<RwLock<PrivacySnapshot>>) -> bool {
        let identity = policy
            .read()
            .ok()
            .map(|p| (p.epoch, p.unlocked, p.folders.clone()));
        if identity != self.policy_identity {
            self.policy_identity = identity;
            self.invalidate();
            return true;
        }
        false
    }
    pub fn invalidate(&mut self) {
        let _ = self.invalidate_release();
    }
    pub(crate) fn invalidate_for_refresh(&mut self, ctx: &egui::Context, preserve_removal: bool) {
        let control_focused = self.header_navigation.has_focus(ctx) || self.has_tree_focus(ctx);
        let _ = self.invalidate_internal(preserve_removal && self.pending_grid_removal.is_some());
        if control_focused {
            self.relinquish_grid_focus();
        }
    }
    pub fn invalidate_release(&mut self) -> mpsc::Receiver<()> {
        self.invalidate_internal(false)
    }
    /// Release the old source before a same-collection removal while keeping
    /// the visible strip and its already-decoded thumbnail cache available.
    pub(crate) fn invalidate_for_removal_release(&mut self) -> mpsc::Receiver<()> {
        self.invalidate_internal(true)
    }
    fn invalidate_internal(&mut self, preserve_removal: bool) -> mpsc::Receiver<()> {
        self.locked_folder_snapshot = false;
        if let Some(worker) = &self.search_worker {
            worker.cancel();
        }
        self.search_key = None;
        self.search_token = None;
        self.search_source = None;
        self.generation = self.generation.wrapping_add(1);
        if let Some(verifier) = &self.favorite_verifier {
            verifier.cancel();
        }
        self.favorite_pending = None;
        self.favorite_database = None;
        self.favorite_anchor = None;
        self.page = None;
        self.group_layout = None;
        self.hidden_grid_indices.clear();
        self.source = None;
        if !preserve_removal {
            self.removal_motion = removal::Motion::default();
            self.pending_grid_removal = None;
            self.pending_grid_rename = None;
            self.strip_offset = 0.0;
            self.strip_rect = None;
            self.strip_hovered = false;
            self.strip_leave_deadline = None;
            self.strip_shift = 0;
            self.strip_snap = true;
            self.detail_selection = None;
            self.last_strip_frame = None;
        }
        self.playback_pending = false;
        self.hold_playback_prefixes = false;
        self.playback_grid = false;
        self.grid_demand = None;
        self.requested = None;
        if !preserve_removal || !self.expanded {
            self.selection = None;
            self.grid_anchor = None;
            self.grid_offset = 0.0;
            self.manual_grid_scroll = false;
            self.center = true;
        } else {
            self.selection = self.pending_grid_removal.or(self.selection);
            self.center = false;
        }
        self.virtual_origin = 0;
        self.recenter_current = false;
        self.clear_thumb_batch();
        if !preserve_removal {
            self.clear_textures();
            self.loading_since.clear();
            self.failed_thumbnails.clear();
            self.deferred_thumbnails.clear();
            self.glow = GlowState::default();
            self.selection_frame = None;
            self.selection_content_origin = None;
            self.selection_velocity = [egui::Vec2::ZERO; 2];
            self.strip_target_offset = None;
            self.strip_velocity = 0.0;
        }
        self.error = None;
        if !preserve_removal {
            self.focus_selection = self.expanded;
            self.grid_focus_intent = self.expanded;
            self.grid_focus_id = None;
            self.pending_focus_origin = None;
        } else if self.expanded && self.grid_focus_intent {
            self.focus_selection = true;
            self.pending_focus_origin = None;
        }
        if let Some(t) = &mut self.thumbnails {
            t.request(self.generation, vec![]);
        }
        let (ack, ready) = mpsc::channel();
        if let Some(worker) = &self.worker {
            worker
                .cancel
                .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
            let _ = worker.tx.send(Work::Release(ack));
        } else {
            let _ = ack.send(());
        }
        ready
    }
    pub fn begin_playback(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.hold_playback_prefixes = self.is_playback();
        self.playback_pending = true;
        self.requested = None;
        if !self.is_playback() {
            self.page = None;
            self.source = None;
            self.selection = None;
        }
        if let Some(t) = &mut self.thumbnails {
            t.request(self.generation, vec![]);
        }
        self.clear_thumb_batch();
    }
    pub fn hold_playback_prefixes(&self) -> bool {
        self.hold_playback_prefixes
    }
    pub fn replace_playback(
        &mut self,
        snapshot: Arc<crate::slideshow::PlaybackPreview>,
        version: u64,
    ) {
        self.generation = self.generation.wrapping_add(1);
        self.playback_pending = false;
        self.detail_selection = None;
        let was_playback_grid = self.playback_grid;
        self.playback_grid = false;
        self.virtual_origin = 0;
        self.requested = None;
        self.error = None;
        let current = snapshot.current_index;
        let selected = snapshot.photos[current].clone();
        let shift = self
            .page
            .as_ref()
            .filter(|_| !was_playback_grid)
            .and_then(|page| playback_preview_shift(page, &snapshot, self.selection));
        if let Some(shift) = shift {
            self.rebase_strip_indices(shift);
        } else {
            // The replacement has no shared occurrence to anchor the strip.
            self.reset_strip_coordinates();
            self.selection_frame = None;
            self.selection_content_origin = None;
            self.selection_velocity = [egui::Vec2::ZERO; 2];
        }
        let items = snapshot
            .photos
            .iter()
            .enumerate()
            .map(|(i, photo)| Item {
                index: i as u64,
                path: photo.path.clone(),
                root: Some(photo.root.clone()),
                source_position: photo.position,
                playback: Some(PlaybackPick {
                    version,
                    current: selected.clone(),
                    target: photo.clone(),
                }),
            })
            .collect();
        self.select_current_index(current as u64);
        self.page = Some(Page {
            groups: None,
            generation: self.generation,
            start: 0,
            total: snapshot.photos.len() as u64,
            current: Some(current as u64),
            items,
            unavailable: 0,
        });
        self.source = Some(Source::Playback { snapshot, version });
    }
    pub fn playback_version(&self) -> Option<u64> {
        match &self.source {
            Some(Source::Playback { version, .. }) => Some(*version),
            _ => None,
        }
    }
    pub fn is_playback_grid(&self) -> bool {
        self.playback_grid
    }
    pub fn start_playback_grid(&mut self) {
        let Some(Source::Playback { snapshot, .. }) = &self.source else {
            return;
        };
        let history = snapshot.current_index as u64;
        self.generation = self.generation.wrapping_add(1);
        self.hidden_grid_indices.clear();
        self.playback_grid = true;
        // Any unrendered strip rebase belongs to the previous preview. The grid
        // has its own virtual coordinates and a later preview starts afresh.
        self.strip_shift = 0;
        // Only the already visited photos in the playback snapshot precede
        // the current one. Never reserve a virtual page before that history.
        self.virtual_origin = history;
        self.context = Context::Playback;
        self.playback_pending = true;
        self.grid_known_end = 0;
        self.grid_backward_limit = None;
        self.grid_complete = false;
        self.grid_truncated = false;
        self.grid_demand = Some(0);
        self.playback_viewport = 0..0;
        self.page = None;
        self.selection = Some(self.virtual_origin);
        self.center = true;
        self.focus_selection = true;
        self.grid_focus_intent = true;
        self.grid_focus_id = None;
        self.pending_focus_origin = None;
        self.clear_thumb_batch();
        self.clear_textures();
        self.loading_since.clear();
        self.failed_thumbnails.clear();
        self.glow = GlowState::default();
        self.selection_frame = None;
        self.selection_content_origin = None;
        self.selection_velocity = [egui::Vec2::ZERO; 2];
        self.strip_target_offset = None;
        self.strip_velocity = 0.0;
        if let Some(t) = &mut self.thumbnails {
            t.request(self.generation, vec![]);
        }
    }
    pub fn take_grid_demand(&mut self) -> Option<u64> {
        self.grid_demand.take()
    }
    pub(crate) fn accept_grid_page(&mut self, reply: crate::library::PlaybackGridReply) {
        let crate::library::PlaybackGridReply {
            version,
            start,
            known_end,
            backward_limit,
            items: photos,
            truncated,
            complete,
            ..
        } = reply;
        let Some(Source::Playback {
            snapshot,
            version: expected,
        }) = &self.source
        else {
            return;
        };
        if !self.playback_grid || version != *expected {
            return;
        }
        let current = snapshot.photos[snapshot.current_index].clone();
        let page = self.page.get_or_insert_with(|| Page {
            groups: None,
            generation: self.generation,
            start: 0,
            total: 0,
            current: Some(self.virtual_origin),
            items: Vec::new(),
            unavailable: 0,
        });
        for photo in photos {
            let index = (self.virtual_origin as i64 + photo.offset as i64) as u64;
            if self.tombstones.contains(&photo.path) {
                self.hidden_grid_indices.insert(index);
                continue;
            }
            self.hidden_grid_indices.remove(&index);
            page.items.retain(|item| item.index != index);
            page.items.push(Item {
                index,
                path: photo.path.clone(),
                root: Some(photo.root.clone()),
                source_position: photo.position,
                playback: Some(PlaybackPick {
                    version,
                    current: current.clone(),
                    target: photo,
                }),
            });
        }
        // Bound metadata to a viewport-centered window; pages may be requested again.
        let viewport = &self.playback_viewport;
        let capacity = (viewport.end.saturating_sub(viewport.start) + 2 * PAGE_SIZE)
            .clamp(MIN_PLAYBACK_PAGES * PAGE_SIZE, MAX_PAGES * PAGE_SIZE);
        if page.items.len() > capacity as usize {
            // Keep the entire visible range when the next page arrives at one end.
            page.items
                .sort_by_key(|item| (!viewport.contains(&item.index), item.index.abs_diff(start)));
            page.items.truncate(capacity as usize);
        }
        page.items.sort_by_key(|item| item.index);
        self.grid_known_end = self.grid_known_end.max(known_end);
        if let Some(limit) = backward_limit {
            self.grid_backward_limit = Some(limit);
        }
        // Seeking backwards does not reopen the known end of playback.
        self.grid_complete |= complete;
        self.grid_truncated = truncated;
        page.total = self.virtual_origin
            + self.grid_known_end
            + if self.grid_complete || truncated {
                0
            } else {
                PAGE_SIZE
            };
        self.playback_pending = false;
    }
    pub fn grid_error(&mut self, error: String) {
        self.error = Some(error);
        self.playback_pending = true;
        self.grid_truncated = true;
        self.page = None;
        self.clear_textures();
        self.loading_since.clear();
        self.failed_thumbnails.clear();
        self.glow = GlowState::default();
        self.selection_frame = None;
        self.selection_content_origin = None;
        self.selection_velocity = [egui::Vec2::ZERO; 2];
        self.strip_target_offset = None;
        self.strip_velocity = 0.0;
        self.clear_thumb_batch();
        self.generation = self.generation.wrapping_add(1);
        if let Some(t) = &mut self.thumbnails {
            t.request(self.generation, vec![]);
        }
    }
    pub fn is_playback(&self) -> bool {
        matches!(self.source, Some(Source::Playback { .. }))
    }
    pub(crate) fn prepare_detail_selection(&mut self, index: u64) {
        self.detail_selection = Some(
            if self.context == Context::Folder && self.search_key.is_some() {
                self.page
                    .as_ref()
                    .and_then(|page| page.items.iter().find(|item| item.index == index))
                    .map_or(index, |item| item.source_position)
            } else {
                index
            },
        );
        self.strip_snap = true;
    }
    fn reset_strip_coordinates(&mut self) {
        self.strip_snap = true;
        self.strip_shift = 0;
        self.strip_target_offset = None;
        self.strip_velocity = 0.0;
    }

    fn rebase_strip_indices(&mut self, shift: i64) {
        // Rebasing changes where the same selection lives in the list. The
        // scroll and spring coordinates are adjusted together at render time.
        self.selection = self
            .selection
            .and_then(|index| index.checked_add_signed(shift));
        self.strip_shift += shift;
        for slot in &mut self.glow.slots {
            if !slot.key.full {
                slot.key.occurrence = slot.key.occurrence.saturating_add(shift);
            }
        }
        if let Some(key) = &mut self.glow.candidate
            && !key.full
        {
            key.occurrence = key.occurrence.saturating_add(shift);
        }
    }

    fn select_current_index(&mut self, index: u64) {
        self.center |= self.expanded || self.selection != Some(index) || self.recenter_current;
        self.selection = Some(index);
        self.recenter_current = false;
    }

    fn restore_collapsed_selection(&mut self, current: Option<&PathBuf>) {
        // The strip starts in new coordinates when the grid closes.
        self.reset_strip_coordinates();
        let selected = self.detail_selection.take().or_else(|| {
            self.page.as_ref().and_then(|page| {
                if self.is_playback() {
                    // Playback may contain the same path multiple times; current is an occurrence.
                    page.current
                } else {
                    page.items
                        .iter()
                        .find(|item| Some(&item.path) == current)
                        .map(|item| item.index)
                        .or(page.current)
                }
            })
        });
        if let Some(index) = selected {
            self.select_current_index(index);
            self.focus_selection = false;
        } else if !self.is_prepared() {
            self.selection = None;
            self.recenter_current = true;
            self.requested = None;
        }
    }
    pub fn set_current(&mut self, path: Option<&PathBuf>) {
        if self.expanded
            && (self.pending_grid_removal.is_some() || self.pending_grid_rename.is_some())
        {
            return;
        }
        if self.is_prepared() {
            return;
        }
        self.requested = None;
        if let Some(index) = self
            .page
            .as_ref()
            .and_then(|p| p.items.iter().find(|item| Some(&item.path) == path))
            .map(|item| item.index)
        {
            self.select_current_index(index);
        } else {
            self.recenter_current = true;
        }
    }
    pub fn reopen_current(&mut self, path: Option<&PathBuf>) {
        self.manual_grid_scroll = false;
        self.set_current(path);
        self.request_grid_focus();
    }
    pub fn favorites_snapshot(&self) -> Option<Vec<PathBuf>> {
        match &self.source {
            Some(Source::Favorites(paths) | Source::VerifiedFavorites(paths)) => Some(
                paths
                    .iter()
                    .filter(|p| !self.tombstones.contains(*p))
                    .cloned()
                    .collect(),
            ),
            _ => None,
        }
    }
    pub(crate) fn favorite_database_query(&self) -> Option<crate::photo_favorites::Query> {
        match &self.source {
            Some(Source::FavoriteDatabase(query)) => Some(query.clone()),
            _ => None,
        }
    }

    pub(crate) fn set_favorite_database(
        &mut self,
        query: crate::photo_favorites::Query,
        locked_paths: Option<Arc<Vec<PathBuf>>>,
    ) {
        self.favorite_database = Some(query.clone());
        self.set_source(match locked_paths {
            Some(paths) => Source::Favorites(paths),
            None => Source::FavoriteDatabase(query),
        });
    }
    pub(crate) fn reorder_favorite_database(&mut self, mut updated: crate::photo_favorites::Query) {
        self.favorite_database = Some(updated.clone());
        if let Some(Source::FavoriteDatabase(query)) = &self.source {
            self.favorite_anchor = self.selected_path().map(std::path::Path::to_owned);
            updated.verified.clone_from(&query.verified);
            self.source = Some(Source::FavoriteDatabase(updated));
            self.generation = self.generation.wrapping_add(1);
            self.requested = None;
            self.page = None;
            self.recenter_current = true;
            self.strip_snap = true;
        }
    }
    /// Remove an unfavorited item from the favorites collection without reopening a photo.
    pub(crate) fn remove_favorite_from_source(&mut self, path: &std::path::Path) -> bool {
        if self.context != Context::Favorites {
            return false;
        }
        let Some(source) = &self.source else {
            return false;
        };
        let (source, index, total, verified) = match source {
            Source::FavoriteDatabase(query) => {
                let Some(page) = &self.page else { return false };
                let Some(item) = page.items.iter().find(|item| item.path == path) else {
                    return false;
                };
                let mut query = query.clone();
                let verified = query.verified.is_some();
                if let Some(paths) = &mut query.verified {
                    Arc::make_mut(paths).retain(|p| p != path);
                }
                (
                    Source::FavoriteDatabase(query),
                    item.index,
                    page.total.saturating_sub(1),
                    verified,
                )
            }
            Source::Favorites(paths) | Source::VerifiedFavorites(paths) => {
                let Some(index) = paths.iter().position(|p| p == path) else {
                    return false;
                };
                let verified = matches!(source, Source::VerifiedFavorites(_));
                let mut updated = paths.as_ref().clone();
                updated.remove(index);
                let total = updated.len() as u64;
                let source = if verified {
                    Source::VerifiedFavorites(Arc::new(updated))
                } else {
                    Source::Favorites(Arc::new(updated))
                };
                (source, index as u64, total, verified)
            }
            _ => return false,
        };
        if verified && self.favorite_pending.is_some() {
            self.favorite_removed_during_verification
                .insert(path.to_owned());
        }
        self.source = Some(source);
        self.generation = self.generation.wrapping_add(1);
        self.revision = self.revision.wrapping_add(1);
        self.requested = None;
        self.photo_capability = None;
        let adjust = |value: Option<u64>| {
            value.and_then(|v| {
                if total == 0 {
                    None
                } else if v > index {
                    Some(v - 1)
                } else {
                    Some(v.min(total - 1))
                }
            })
        };
        self.selection = adjust(self.selection);
        self.detail_selection = adjust(self.detail_selection);
        if let Some(page) = &mut self.page {
            page.generation = self.generation;
            page.total = total;
            page.current = adjust(page.current);
            if page.start > index {
                page.start -= 1;
            }
            page.items.retain(|item| item.path != path);
            for item in &mut page.items {
                if item.index > index {
                    item.index -= 1;
                    item.source_position -= 1;
                }
            }
        }
        // Preserve viewport and the logical keyboard focus; the next fetch fills the last gap.
        self.center = false;
        if self.item_focused {
            self.focus_selection = true;
            self.grid_focus_intent = true;
        }
        if let Some(worker) = &mut self.thumbnails {
            worker.request(self.generation, vec![]);
        }
        true
    }
    pub fn set_source(&mut self, source: Source) {
        self.locked_folder_snapshot = false;
        self.favorite_removed_during_verification.clear();
        if self.context == Context::Folder
            && self.folder_recursive
            && self.sort_options.0 == crate::library::Sort::Path
        {
            self.reset_search_page();
        }
        self.detail_selection = None;
        self.reset_strip_coordinates();
        if matches!(source, Source::Prepared(..)) {
            self.virtual_origin = 0;
            self.selection = Some(0);
        }
        self.source = Some(source);
        self.requested = None;
        self.center = !(self.expanded
            && (self.pending_grid_removal.is_some() || self.pending_grid_rename.is_some()));
    }
    pub(crate) fn set_folder_snapshot(&mut self, source: Source, locked: bool) {
        self.set_source(source);
        self.locked_folder_snapshot = locked;
    }

    fn empty_favorites_message(&self) -> Option<&'static str> {
        if self.context != Context::Favorites {
            return None;
        }
        if let Some(pending) = &self.favorite_pending {
            if pending.paths.is_empty() {
                return Some(tr("no-favorite-photos"));
            }
            return (pending.remaining == 0
                && (matches!(&self.source, Some(Source::VerifiedFavorites(paths)) if paths.is_empty())
                    || matches!(&self.source, Some(Source::FavoriteDatabase(query)) if query.verified.as_ref().is_some_and(|paths| paths.is_empty()))))
                .then_some(tr("private-content"));
        }
        if matches!(&self.source, Some(Source::FavoriteDatabase(_))) {
            return self
                .page
                .as_ref()
                .is_some_and(|page| page.total == 0)
                .then_some(tr("no-favorite-photos"));
        }
        matches!(&self.source, Some(Source::Favorites(paths) | Source::VerifiedFavorites(paths)) if paths.is_empty())
            .then_some(tr("no-favorite-photos"))
    }
    #[cfg(test)]
    pub(crate) fn visual_search_query(&mut self, query: &str) {
        self.search_query = query.to_owned();
        self.worker = None;
    }
    pub fn show_names(&self) -> bool {
        self.show_names
    }
    pub fn restore_show_names(&mut self, show: bool) {
        self.show_names = show;
    }
    pub fn set_filename_font_size(&mut self, size: f32) {
        self.filename_font_size = if size.is_finite() {
            size.clamp(11.0, 24.0)
        } else {
            14.0
        };
    }
    pub fn set_sort_options(&mut self, sort: crate::library::Sort, descending: bool) {
        if self.context == Context::Folder
            && self.folder_recursive
            && self.sort_options != (sort, descending)
            && (self.sort_options.0 == crate::library::Sort::Path
                || sort == crate::library::Sort::Path)
        {
            self.reset_search_page();
        }
        self.sort_options = (sort, descending);
    }
    pub fn set_sort_enabled(&mut self, enabled: bool) {
        self.sort_enabled = enabled;
    }
    pub fn take_sort_change(&mut self) -> Option<(crate::library::Sort, bool)> {
        self.sort_change.take()
    }
    fn filename_search_input(
        &mut self,
        ui: &mut egui::Ui,
        width: f32,
        register: bool,
    ) -> egui::Response {
        let height = grid_header_height(ui);
        let response = ui.add_sized(
            egui::vec2(width.max(40.0), height),
            crate::widgets::text_input(
                egui::TextEdit::singleline(&mut self.search_query)
                    .id(egui::Id::unique("gallery-filename-query"))
                    .hint_text(tr("search-by-filename"))
                    .font(egui::TextStyle::Body)
                    .align(egui::Align2::LEFT_CENTER)
                    .margin(egui::vec2(27.0, 5.0)),
            ),
        );
        if register {
            self.register_header_control(&response, header_navigation::Kind::Text);
        }
        let color = ui.visuals().weak_text_color();
        let center = egui::pos2(response.rect.left() + 12.0, response.rect.center().y - 1.0);
        ui.painter()
            .circle_stroke(center, 4.5, egui::Stroke::new(1.5, color));
        ui.painter().line_segment(
            [center + egui::vec2(3.0, 3.0), center + egui::vec2(7.0, 7.0)],
            egui::Stroke::new(1.5, color),
        );
        if !self.search_query.is_empty() {
            let rect = egui::Rect::from_center_size(
                egui::pos2(response.rect.right() - 13.0, response.rect.center().y),
                egui::vec2(23.0, height - 4.0),
            );
            let clear = ui
                .put(rect, egui::Button::new("×").frame(false))
                .on_hover_cursor(egui::CursorIcon::Default)
                .on_hover_text(tr("clear-search"));
            #[cfg(test)]
            ui.ctx().data_mut(|d| {
                d.insert_temp(
                    egui::Id::unique("gallery-search-clear-test-rect"),
                    clear.rect,
                );
                d.insert_temp(egui::Id::unique("gallery-search-clear-test-id"), clear.id)
            });
            if register {
                self.register_header_control(&clear, header_navigation::Kind::Button);
            }
            if clear.clicked() {
                self.search_query.clear();
                response.request_focus();
            }
        }
        #[cfg(test)]
        ui.ctx().data_mut(|d| {
            d.insert_temp(egui::Id::unique("gallery-search-test-rect"), response.rect)
        });
        response
    }
    fn header_controls(
        &mut self,
        ui: &mut egui::Ui,
        count_slot: f32,
        overflow: bool,
        migrate_focus: bool,
        sort_width: f32,
        row_height: f32,
    ) {
        let label_width = |text: &str| {
            ui.painter()
                .layout_no_wrap(
                    text.into(),
                    egui::TextStyle::Body.resolve(ui.style()),
                    ui.visuals().text_color(),
                )
                .size()
                .x
                + 38.0
        };
        let mut controls = vec![("count", count_slot)];
        let favorite_sort = self.favorite_database.is_some();
        if self.context == Context::Folder || favorite_sort {
            controls.push(("sort", sort_width));
            if self.context == Context::Folder && !overflow {
                controls.push(("recursive", label_width(tr("include-subfolders"))));
            }
        }
        if overflow {
            controls.push(("more", row_height.max(GRID_OPTIONS_MIN_WIDTH)));
        } else {
            controls.push(("names", label_width(tr("show-filenames"))));
        }
        let left = ui.max_rect().left();
        let right = ui.max_rect().right();
        let mut edge = right;
        let top = ui.cursor().top();
        for (control, desired_width) in controls {
            let width = desired_width.min((edge - left).max(0.0)).max(0.0);
            let rect = egui::Rect::from_min_size(
                egui::pos2(edge - width, top),
                egui::vec2(width, row_height),
            );
            let response = ui.scope_builder(
                egui::UiBuilder::new()
                    .scope_id(egui::Id::unique(("gallery-header-control", control)))
                    .max_rect(rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    ui.set_min_height(row_height);
                    ui.spacing_mut().interact_size.y = row_height;
                    ui.set_clip_rect(ui.clip_rect().intersect(rect.expand(4.0)));
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                    match control {
                        "count" => {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.set_min_height(row_height);
                                    let response = ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(file_count(
                                                self.page.as_ref().map_or(0, |page| page.total),
                                            ))
                                            .color(CANVAS_TEXT),
                                        )
                                        .truncate(),
                                    );
                                    #[cfg(test)]
                                    ui.ctx().data_mut(|d| {
                                        d.insert_temp(
                                            egui::Id::unique("gallery-count-test-rect"),
                                            response.rect,
                                        )
                                    });
                                    let _ = response;
                                },
                            );
                        }
                        "sort" => {
                            if !self.sort_enabled {
                                ui.disable();
                            }
                            let old = self.sort_options;
                            let (orders, label): (&[_], fn(_) -> _) = if favorite_sort {
                                (
                                    &crate::photo_favorites::ORDERS,
                                    crate::photo_favorites::order_label,
                                )
                            } else {
                                (&crate::library::Sort::ALL, crate::library::Sort::label)
                            };
                            let combo_width = (width
                                - crate::widgets::SORT_DIRECTION_WIDTH
                                - ui.spacing().item_spacing.x)
                                .max(1.0);
                            let combo_rect = egui::Rect::from_min_size(
                                rect.min,
                                egui::vec2(combo_width, row_height),
                            );
                            let sorting = ui
                                .scope_builder(egui::UiBuilder::new().max_rect(combo_rect), |ui| {
                                    crate::menu_navigation::combo(
                                        ui,
                                        "gallery-sort-navigation",
                                        egui::ComboBox::from_id_salt("gallery-sort")
                                            .selected_text(trf(
                                                "sort-by",
                                                &[("a", label(self.sort_options.0).to_string())],
                                            ))
                                            .width(combo_width)
                                            .wrap_mode(egui::TextWrapMode::Truncate),
                                        |ui, menu| {
                                            for &sort in orders {
                                                menu.item(ui.selectable_value(
                                                    &mut self.sort_options.0,
                                                    sort,
                                                    label(sort),
                                                ));
                                            }
                                        },
                                    )
                                })
                                .inner;
                            #[cfg(test)]
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(
                                    egui::Id::unique("gallery-sort-focus-id"),
                                    sorting.response.id,
                                );
                                d.insert_temp(
                                    egui::Id::unique("gallery-sort-response-rect"),
                                    sorting.response.rect,
                                );
                                d.insert_temp(
                                    egui::Id::unique("gallery-sort-clip-rect"),
                                    ui.clip_rect(),
                                );
                            });
                            self.register_header_control(
                                &sorting.response,
                                header_navigation::Kind::Button,
                            );
                            let direction = crate::widgets::sort_direction_button(
                                ui,
                                self.sort_options.1,
                                row_height,
                            );
                            #[cfg(test)]
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(
                                    egui::Id::unique("gallery-sort-direction-test-rect"),
                                    direction.rect,
                                )
                            });
                            self.register_header_control(
                                &direction,
                                header_navigation::Kind::Button,
                            );
                            if direction.clicked() {
                                self.sort_options.1 = !self.sort_options.1;
                            }
                            if self.sort_options != old {
                                self.sort_change = Some(self.sort_options);
                                if self.folder_recursive
                                    && (old.0 == crate::library::Sort::Path
                                        || self.sort_options.0 == crate::library::Sort::Path)
                                {
                                    self.reset_search_page();
                                }
                            }
                            #[cfg(test)]
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(egui::Id::unique("gallery-sort-test-rect"), rect)
                            });
                        }
                        "recursive" => {
                            let response = crate::widgets::checkbox(
                                ui,
                                &mut self.folder_recursive,
                                egui::RichText::new(tr("include-subfolders")).color(CANVAS_TEXT),
                            );
                            self.register_header_control(
                                &response,
                                header_navigation::Kind::Button,
                            );
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(
                                    egui::Id::unique("gallery-recursive-focus-id"),
                                    response.id,
                                )
                            });
                            #[cfg(test)]
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(
                                    egui::Id::unique("gallery-checkbox-test-rect"),
                                    response.rect,
                                )
                            });
                            if response.changed() {
                                self.recursive_change = Some(self.folder_recursive);
                                if self.sort_options.0 == crate::library::Sort::Path {
                                    self.reset_search_page();
                                }
                            }
                        }
                        "more" => {
                            let label = tr("more-gallery-options");
                            let response = ui
                                .add_sized(egui::vec2(width, row_height), egui::Button::new(""))
                                .on_hover_text(label);
                            response.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::Role::Button,
                                    ui.is_enabled(),
                                    label,
                                )
                            });
                            crate::widgets::paint_more_icon(
                                ui.painter(),
                                response.rect.center(),
                                ui.visuals().text_color(),
                                response.rect.width().min(response.rect.height())
                                    / GRID_HEADER_HEIGHT,
                            );
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(
                                    egui::Id::unique("gallery-more-focus-id"),
                                    response.id,
                                )
                            });
                            if migrate_focus {
                                response.request_focus();
                                ui.ctx()
                                    .memory_mut(|m| m.move_focus(egui::FocusDirection::None));
                            }
                            self.register_header_control(
                                &response,
                                header_navigation::Kind::Button,
                            );
                            #[cfg(test)]
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(
                                    egui::Id::unique("gallery-more-test-rect"),
                                    response.rect,
                                )
                            });
                            crate::menu_navigation::popup(&response, None, |ui, menu| {
                                if self.context == Context::Folder {
                                    let response = menu.item(crate::widgets::checkbox(
                                        ui,
                                        &mut self.folder_recursive,
                                        tr("include-subfolders"),
                                    ));
                                    if response.changed() {
                                        self.recursive_change = Some(self.folder_recursive);
                                    }
                                }
                                menu.item(crate::widgets::checkbox(
                                    ui,
                                    &mut self.show_names,
                                    tr("show-filenames"),
                                ));
                            });
                        }
                        _ => {
                            let response = crate::widgets::checkbox(
                                ui,
                                &mut self.show_names,
                                egui::RichText::new(tr("show-filenames")).color(CANVAS_TEXT),
                            );
                            self.register_header_control(
                                &response,
                                header_navigation::Kind::Button,
                            );
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(
                                    egui::Id::unique("gallery-names-focus-id"),
                                    response.id,
                                )
                            });
                            if migrate_focus {
                                response.request_focus();
                                ui.ctx()
                                    .memory_mut(|m| m.move_focus(egui::FocusDirection::None));
                            }
                            #[cfg(test)]
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(
                                    egui::Id::unique("gallery-names-test-rect"),
                                    response.rect,
                                )
                            });
                            let _ = response;
                        }
                    }
                },
            );
            #[cfg(test)]
            if control == "sort" {
                ui.ctx()
                    .data_mut(|d| d.insert_temp(egui::Id::unique("gallery-sort-test-rect"), rect));
            }
            edge = rect.left() - ui.spacing().item_spacing.x;
            let _ = response;
        }
        ui.advance_cursor_after_rect(egui::Rect::from_min_max(
            egui::pos2(left, ui.min_rect().top()),
            egui::pos2(right, top + row_height),
        ));
    }
    fn grid_header(
        &mut self,
        ui: &mut egui::Ui,
        cards_right: f32,
        folder: Option<&std::path::Path>,
    ) {
        self.header_navigation.begin();
        let left =
            ui.max_rect().left() + GRID_HORIZONTAL_PADDING + ui.spacing().scroll.allocated_width();
        let width = (cards_right - left).max(1.0);
        let top = ui.cursor().top();
        let height = grid_header_height(ui);
        let font = egui::TextStyle::Body.resolve(ui.style());
        let scale = font.size / 14.0;
        let text_width = |text: &str| {
            ui.painter()
                .layout_no_wrap(text.to_owned(), font.clone(), ui.visuals().text_color())
                .size()
                .x
        };
        let path = folder
            .map(crate::path_display::display_path)
            .unwrap_or_default();
        let path_width = text_width(&path) + 2.0;
        let count_actual =
            text_width(&file_count(self.page.as_ref().map_or(0, |page| page.total))) + 12.0;
        let mut count = (text_width(&file_count(100_000_000)) + 12.0).max(count_actual);
        let count_min = text_width("…") + 2.0;
        let search_desired = (220.0 * scale).max(text_width(tr("search-by-filename")) + 54.0);
        let search_icon = 32.0;
        let gap = ui.spacing().item_spacing.x;
        let is_folder = self.context == Context::Folder;
        let has_sort = is_folder || self.favorite_database.is_some();
        let sort_full = if self.favorite_database.is_some() {
            let label = crate::photo_favorites::ORDERS
                .into_iter()
                .map(|order| {
                    text_width(&trf(
                        "sort-by",
                        &[("a", crate::photo_favorites::order_label(order).to_owned())],
                    ))
                })
                .fold(0.0, f32::max);
            (204.0 * scale).max(
                label
                    + ui.spacing().icon_width
                    + ui.spacing().icon_spacing
                    + ui.spacing().button_padding.x * 2.0
                    + gap
                    + crate::widgets::SORT_DIRECTION_WIDTH,
            )
        } else if is_folder {
            204.0 * scale
        } else {
            0.0
        };
        let control_gaps = if has_sort { gap * 2.0 } else { gap };
        let names = text_width(tr("show-filenames")) + 38.0;
        let recursive = if is_folder {
            text_width(tr("include-subfolders")) + 38.0
        } else {
            0.0
        };
        let leading = if is_folder {
            path_width + search_desired + gap * 2.0
        } else {
            0.0
        };
        let inline_options = names + recursive + if is_folder { gap } else { 0.0 };
        let overflow = width < leading + count + sort_full + inline_options + gap * 2.0;
        let options_width = if overflow {
            height.max(GRID_OPTIONS_MIN_WIDTH)
        } else {
            inline_options
        };
        let mut controls_width = count + sort_full + options_width + control_gaps;
        if has_sort && width < leading + controls_width {
            count = count_actual;
            controls_width = count + sort_full + options_width + control_gaps;
        }
        let compact_search = is_folder && width < leading + controls_width;
        let search_width = if is_folder {
            if compact_search {
                search_icon
            } else {
                search_desired
            }
        } else {
            0.0
        };
        // Even tiny viewports retain one row; compress count and sort before clipping the path.
        let fixed = if is_folder {
            search_width + gap * 2.0
        } else {
            0.0
        };
        let budget = (width - fixed).max(0.0);
        let mut sort_width = sort_full;
        if controls_width > budget {
            let excess = controls_width - budget;
            let count_cut = excess.min((count - count_min).max(0.0));
            count -= count_cut;
            let remaining = excess - count_cut;
            sort_width = (sort_width - remaining).max(0.0);
            controls_width = (count + sort_width + options_width + control_gaps).min(budget);
        }
        let focused = ui.ctx().memory(|m| m.focused());
        let migrate_focus = !egui::Popup::is_any_open(ui.ctx())
            && ui.ctx().data(|d| {
                let previous = d.get_temp::<bool>(egui::Id::unique("gallery-header-overflow"));
                let id = |name| d.get_temp::<egui::Id>(egui::Id::unique(name));
                previous.is_some_and(|old| old != overflow)
                    && focused.is_some()
                    && if overflow {
                        focused == id("gallery-names-focus-id")
                            || focused == id("gallery-recursive-focus-id")
                    } else {
                        focused == id("gallery-more-focus-id")
                    }
            });
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::unique("gallery-header-overflow"), overflow));
        let popup_id = egui::Id::unique("gallery-search-popup");
        let query_id = egui::Id::unique("gallery-filename-query");
        let old_compact = ui
            .ctx()
            .data(|d| d.get_temp::<bool>(egui::Id::unique("gallery-search-compact")))
            .unwrap_or(compact_search);
        let popup_open = egui::Popup::is_id_open(ui.ctx(), popup_id);
        let move_to_inline = old_compact && !compact_search && popup_open;
        let move_to_popup = !old_compact && compact_search && focused == Some(query_id);
        if move_to_inline {
            egui::Popup::close_id(ui.ctx(), popup_id);
        }
        if move_to_popup {
            egui::Popup::open_id(ui.ctx(), popup_id);
        }
        ui.ctx().data_mut(|d| {
            d.insert_temp(egui::Id::unique("gallery-search-compact"), compact_search)
        });
        let controls_left = (left + width - controls_width).max(left);
        let leading_right = (controls_left - if is_folder { gap } else { 0.0 }).max(left);
        if is_folder {
            let search_left = (leading_right - search_width).max(left);
            let path_right = (search_left - gap).max(left);
            let path_rect = egui::Rect::from_min_max(
                egui::pos2(left, top),
                egui::pos2(path_right, top + height),
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(path_rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    ui.set_min_height(height);
                    ui.set_clip_rect(ui.clip_rect().intersect(path_rect));
                    ui.set_max_width(path_rect.width());
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(egui::Id::unique("gallery-path-test-rect"), path_rect)
                    });
                    let label = ui.add(
                        egui::Label::new(egui::RichText::new(&path).color(CANVAS_TEXT))
                            .truncate()
                            .selectable(false),
                    );
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(egui::Id::unique("gallery-path-label-test-rect"), label.rect)
                    });
                    label.on_hover_text(path.clone());
                },
            );
            let search_rect = egui::Rect::from_min_size(
                egui::pos2(search_left, top),
                egui::vec2(search_width, height),
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .scope_id(egui::Id::unique("gallery-search-scope"))
                    .max_rect(search_rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    ui.set_min_height(height);
                    if compact_search {
                        let mut button = egui::Button::new("");
                        if !self.search_query.is_empty() {
                            button = button.fill(crate::theme::accent(ui.ctx()));
                        }
                        let response = ui.add_sized(egui::vec2(search_width, height), button);
                        let rect = response.rect;
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::Role::Button,
                                ui.is_enabled(),
                                tr("search-by-filename"),
                            )
                        });
                        let color = if self.search_query.is_empty() {
                            ui.visuals().text_color()
                        } else {
                            crate::theme::on_accent(ui.ctx())
                        };
                        let center = rect.center() - egui::vec2(2.0, 2.0);
                        ui.painter()
                            .circle_stroke(center, 5.0, egui::Stroke::new(1.6, color));
                        ui.painter().line_segment(
                            [center + egui::vec2(3.5, 3.5), center + egui::vec2(8.0, 8.0)],
                            egui::Stroke::new(1.6, color),
                        );
                        self.register_header_control(&response, header_navigation::Kind::Button);
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(egui::Id::unique("gallery-search-icon-test-rect"), rect);
                            d.insert_temp(
                                egui::Id::unique("gallery-search-icon-test-id"),
                                response.id,
                            );
                        });
                        let response = response.on_hover_text(if self.search_query.is_empty() {
                            tr("search-by-filename").to_owned()
                        } else {
                            trf("search", &[("a", (self.search_query).to_string())])
                        });
                        let clicked = response.clicked() || move_to_popup;
                        let escape = egui::Popup::is_id_open(ui.ctx(), popup_id)
                            && ui.input(|input| input.key_pressed(egui::Key::Escape));
                        egui::Popup::menu(&response)
                            .id(popup_id)
                            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                            .show(|ui| {
                                let input = self.filename_search_input(ui, search_desired, false);
                                if clicked {
                                    input.request_focus();
                                    ui.ctx()
                                        .memory_mut(|m| m.move_focus(egui::FocusDirection::None));
                                }
                            });
                        if escape {
                            egui::Popup::close_id(ui.ctx(), popup_id);
                            response.request_focus();
                            ui.ctx()
                                .memory_mut(|m| m.move_focus(egui::FocusDirection::None));
                        }
                    } else {
                        let input = self.filename_search_input(ui, search_width, true);
                        if move_to_inline {
                            input.request_focus();
                            ui.ctx()
                                .memory_mut(|m| m.move_focus(egui::FocusDirection::None));
                        }
                    }
                },
            );
        }
        let controls_rect = egui::Rect::from_min_max(
            egui::pos2(controls_left, top),
            egui::pos2(left + width, top + height),
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(controls_rect)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
            |ui| {
                self.header_controls(ui, count, overflow, migrate_focus, sort_width, height);
            },
        );
        let header_rect =
            egui::Rect::from_min_size(egui::pos2(left, top), egui::vec2(width, height));
        ui.advance_cursor_after_rect(header_rect);
        #[cfg(test)]
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::unique("gallery-header-test-rect"), header_rect));
    }
    fn reset_search_page(&mut self) {
        if let Some(worker) = &self.worker {
            worker
                .cancel
                .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        }
        self.generation = self.generation.wrapping_add(1);
        self.page = None;
        self.group_layout = None;
        self.requested = None;
        self.selection = None;
        self.center = true;
        self.grid_offset = 0.0;
        self.grid_anchor = None;
        self.grid_rect = None;
        self.clear_thumb_batch();
        if let Some(worker) = &mut self.thumbnails {
            worker.request(self.generation, vec![]);
        }
    }
    fn sync_folder_search(&mut self, ctx: &egui::Context) {
        if self.context != Context::Folder {
            self.search_query.clear();
        }
        let source = match &self.source {
            Some(Source::Paths(paths))
                if self.expanded
                    && self.context == Context::Folder
                    && !self.search_query.trim().is_empty() =>
            {
                Some(paths.clone())
            }
            _ => None,
        };
        let key = source.as_ref().map(|paths| {
            (
                Arc::as_ptr(paths) as usize,
                self.search_query.trim().to_lowercase(),
            )
        });
        if key != self.search_key {
            if let Some(worker) = &self.search_worker {
                worker.cancel();
            }
            self.search_source = None;
            self.search_token = None;
            self.search_key = key;
            self.reset_search_page();
            if let Some(paths) = source {
                let worker = self
                    .search_worker
                    .get_or_insert_with(|| search::Worker::new(ctx.clone()));
                self.search_token = Some(worker.submit(paths, self.search_query.clone()));
            }
        }
        if let Some((token, positions)) = self.search_worker.as_ref().and_then(search::Worker::poll)
            && self.search_token == Some(token)
            && let Some(Source::Paths(paths)) = &self.source
        {
            self.search_source = Some(Source::FolderMatches {
                paths: paths.clone(),
                positions,
            });
            self.reset_search_page();
        }
    }
    pub fn is_prepared(&self) -> bool {
        matches!(self.source, Some(Source::Prepared(..)))
    }
    pub(crate) fn slideshow_locked(&self, policy: &RwLock<PrivacySnapshot>) -> bool {
        matches!(&self.source, Some(Source::Prepared(sources, _))
            if crate::slideshow::all_sources_locked(sources, policy))
    }
    pub fn virtual_origin(&self) -> u64 {
        self.virtual_origin
    }
    pub fn set_favorite_folders(&mut self, paths: Vec<PathBuf>) {
        self.favorite_folders = paths;
        if let Some(tree) = &mut self.folder_tree {
            tree.set_favorites(self.favorite_folders.clone());
        }
    }
    pub fn take_favorite_folders_change(&mut self) -> Option<Vec<PathBuf>> {
        self.folder_tree
            .as_mut()
            .and_then(|tree| tree.take_favorites_change())
    }
    fn fetch(
        &mut self,
        ctx: &egui::Context,
        policy: &Arc<RwLock<PrivacySnapshot>>,
        start: u64,
        pages: u64,
        current: Option<PathBuf>,
    ) {
        let current = self
            .pending_grid_rename
            .clone()
            .or_else(|| self.favorite_anchor.clone())
            .or(current);
        let effective = if self.search_key.is_some() {
            &self.search_source
        } else {
            &self.source
        };
        let Some(source) = effective.clone() else {
            return;
        };
        if matches!(source, Source::Playback { .. }) || self.playback_pending {
            return;
        }
        let request = (start / PAGE_SIZE * PAGE_SIZE, pages.clamp(1, MAX_PAGES));
        if self.requested == Some(request) {
            return;
        }
        // Favorites already have an in-memory ordered snapshot. Serving it here
        // keeps a previous, uninterruptible catalog request from delaying the grid.
        let is_favorites = matches!(source, Source::Favorites(_) | Source::VerifiedFavorites(_));
        let policy_guard = policy.read().ok();
        let immediate = match (&source, policy_guard.as_ref()) {
            (Source::Favorites(paths), Some(p)) if p.unlocked || p.folders.is_empty() => {
                Some(paths.clone())
            }
            (Source::VerifiedFavorites(paths), Some(p))
                if self.favorite_pending.as_ref().is_some_and(|v| {
                    (p.epoch, p.unlocked, &p.folders) == (v.policy.0, v.policy.1, &v.policy.2)
                }) =>
            {
                Some(paths.clone())
            }
            _ => None,
        };
        if let Some(paths) = immediate {
            self.revision = self.revision.wrapping_add(1);
            let total = paths.len() as u64;
            let current = current
                .as_ref()
                .and_then(|p| paths.iter().position(|v| v == p))
                .map(|n| n as u64);
            let end = request.0.saturating_add(PAGE_SIZE * request.1).min(total);
            let items = (request.0..end)
                .filter_map(|i| {
                    let path = &paths[i as usize];
                    (!self.tombstones.contains(path)).then(|| Item {
                        index: i,
                        path: path.clone(),
                        root: None,
                        source_position: i,
                        playback: None,
                    })
                })
                .collect();
            self.page = Some(Page {
                groups: None,
                generation: self.generation,
                start: request.0,
                total,
                current,
                items,
                unavailable: 0,
            });
            if self.recenter_current && current.is_some() {
                self.selection = current;
                self.center = true;
                self.recenter_current = false;
            } else if self.recenter_current {
                self.selection = self
                    .page
                    .as_ref()
                    .and_then(|page| page.items.first().map(|item| item.index));
                self.recenter_current = false;
                self.center = self.selection.is_some();
            } else if self.selection.is_none() {
                self.selection = current.or((total > 0).then_some(0));
            }
            self.requested = Some(request);
            // The UI for this frame was already built before the in-memory page.
            // Unlike an asynchronous worker, this path has no reply wakeup.
            ctx.request_repaint();
            return;
        }
        if is_favorites {
            return;
        }
        drop(policy_guard);
        let slot = if matches!(source, Source::FavoriteDatabase(_)) {
            &mut self.favorite_worker
        } else {
            &mut self.worker
        };
        let worker = slot.get_or_insert_with(|| Worker::new(ctx.clone(), policy.clone()));
        self.revision = self.revision.wrapping_add(1);
        worker
            .cancel
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        let _ = worker.tx.send(Work::Page(Request {
            group_root: if self.context == Context::Folder
                && self.folder_recursive
                && self.sort_options.0 == crate::library::Sort::Path
            {
                self.folder_root.clone()
            } else {
                None
            },
            revision: self.revision,
            generation: self.generation,
            start: request.0,
            pages: request.1,
            origin: self.virtual_origin,
            source,
            current,
        }));
        self.requested = Some(request);
    }
    pub fn poll(&mut self, ctx: &egui::Context, policy: &Arc<RwLock<PrivacySnapshot>>) {
        for worker in [&self.worker, &self.favorite_worker].into_iter().flatten() {
            while let Ok(reply) = worker.rx.try_recv() {
                if reply.generation != self.generation || reply.revision != self.revision {
                    continue;
                }
                if let Ok(mut page) = reply.result {
                    self.favorite_anchor = None;
                    if reply.prepared_pending {
                        // The same viewport needs another slice of the worker's planner.
                        self.requested = None;
                    }
                    page.items
                        .retain(|item| !self.tombstones.contains(&item.path));
                    self.error = None;
                    if self.recenter_current && page.current.is_some() {
                        let changed = self.selection != page.current;
                        self.selection = page.current;
                        self.center = true;
                        self.recenter_current = false;
                        if changed
                            && self.grid_focus_intent
                            && (self.focus_selection
                                || self
                                    .grid_focus_id
                                    .is_some_and(|id| ctx.memory(|m| m.has_focus(id))))
                        {
                            self.focus_selection = true;
                            self.pending_focus_origin = None;
                        }
                    } else if self.recenter_current {
                        let fallback = page.items.first().map(|item| item.index);
                        let changed = self.selection != fallback;
                        self.selection = fallback;
                        self.recenter_current = false;
                        self.center = self.selection.is_some();
                        if changed
                            && self.grid_focus_intent
                            && (self.focus_selection
                                || self
                                    .grid_focus_id
                                    .is_some_and(|id| ctx.memory(|m| m.has_focus(id))))
                        {
                            self.focus_selection = true;
                            self.pending_focus_origin = None;
                        }
                    } else if self.selection.is_none() {
                        self.selection = page.current.or((page.total > 0).then_some(0));
                    }
                    self.page = Some(page);
                } else if let Err(error) = reply.result {
                    self.error = Some(error);
                }
            }
        }
        // Merely compare snapshots in the UI; all path checks are on workers.
        let _ = policy;
    }
    fn clear_thumb_batch(&mut self) {
        self.thumb_batch.clear();
        self.active_thumbnails.clear();
        self.active_bytes = 0;
    }

    fn set_thumb_batch(&mut self, batch: Vec<(PathBuf, u32)>) -> bool {
        if self.thumb_batch == batch {
            return false;
        }
        // Recency changes when the viewport changes or new textures arrive.
        // Revisiting the same controls each frame must not walk the cache.
        self.clear_thumb_batch();
        for (path, _) in &batch {
            if self.active_thumbnails.insert(path.clone())
                && let Some(texture) = self.textures.get(path)
            {
                self.active_bytes += texture.byte_size();
                self.touch_texture(path);
            }
        }
        self.thumb_batch = batch;
        self.loading_since
            .retain(|path, _| self.active_thumbnails.contains(path));
        self.failed_thumbnails.clear();
        self.deferred_thumbnails.clear();
        true
    }

    fn remove_texture(&mut self, path: &PathBuf) {
        if let Some(texture) = self.textures.remove(path) {
            let bytes = texture.byte_size();
            self.texture_bytes -= bytes;
            if self.active_thumbnails.contains(path) {
                self.active_bytes -= bytes;
            }
        }
        self.texture_sizes.remove(path);
        self.texture_arrivals.remove(path);
        if let Some(stamp) = self.texture_recency.remove(path) {
            self.texture_lru.remove(&stamp);
        }
    }

    fn clear_textures(&mut self) {
        self.textures.clear();
        self.texture_sizes.clear();
        self.texture_arrivals.clear();
        self.texture_recency.clear();
        self.texture_lru.clear();
        self.texture_bytes = 0;
        self.active_bytes = 0;
        self.texture_clock = 0;
    }

    fn touch_texture(&mut self, path: &std::path::Path) {
        self.texture_clock += 1;
        if let Some(old) = self
            .texture_recency
            .insert(path.to_path_buf(), self.texture_clock)
        {
            self.texture_lru.remove(&old);
        }
        self.texture_lru
            .insert(self.texture_clock, path.to_path_buf());
    }

    fn trim_textures(&mut self, limit: usize, visible: bool, replacing: Option<&PathBuf>) {
        while self.texture_bytes > limit && (!visible || self.texture_bytes > self.active_bytes) {
            let Some(victim) = self
                .texture_lru
                .values()
                .find(|path| {
                    Some(*path) != replacing
                        && (!visible || !self.active_thumbnails.contains(*path))
                })
                .cloned()
            else {
                break;
            };
            self.remove_texture(&victim);
        }
    }

    pub fn set_chrome_opacity(&mut self, opacity: f32) {
        self.chrome_opacity = opacity.clamp(0.0, 1.0);
    }

    pub fn set_cache_preferences(&mut self, automatic: bool, mib: u32) {
        self.cache_manual_limit =
            (!automatic).then_some(mib.clamp(32, 2048) as usize * 1024 * 1024);
        if let Some(limit) = self.cache_manual_limit {
            self.cache_budget = self.cache_budget.min(limit);
        }
    }

    pub fn set_cache_adapter(ctx: &egui::Context, vendor: u32, device: u32) {
        ctx.data_mut(|data| data.insert_temp(egui::Id::unique(CACHE_ADAPTER_ID), (vendor, device)));
    }

    pub(crate) fn cache_stats(
        &self,
    ) -> (usize, usize, usize, Option<crate::memory_budget::Snapshot>) {
        (
            self.textures.len(),
            self.texture_bytes,
            self.cache_budget,
            self.cache_monitor.last_snapshot,
        )
    }

    pub fn maintain_cache(&mut self, ctx: &egui::Context, visible: bool) {
        if self.textures.is_empty() && !(visible && self.source.is_some()) {
            return;
        }
        let adapter =
            ctx.data(|data| data.get_temp::<(u32, u32)>(egui::Id::unique(CACHE_ADAPTER_ID)));
        self.cache_budget =
            self.cache_monitor
                .update(ctx, adapter, self.texture_bytes, self.cache_manual_limit);
        self.trim_textures(self.cache_budget, visible, None);
    }

    fn admit_texture(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        size: u32,
        image: &egui::ColorImage,
    ) -> bool {
        let bytes = image.pixels.len().saturating_mul(4);
        let old = self
            .textures
            .get(&path)
            .map_or(0, egui::TextureHandle::byte_size);
        let active = self.active_thumbnails.contains(&path);
        let protected = if active {
            self.active_bytes - old
        } else {
            self.active_bytes
        };
        if protected.saturating_add(bytes) > self.cache_budget {
            return false;
        }
        // Check feasibility before evicting anything. Keep the old texture until
        // its replacement fits and preserve the original fade-in timestamp.
        self.trim_textures(self.cache_budget - bytes + old, true, Some(&path));
        let tex = ctx.load_texture(
            format!("gallery-{}-{}", self.generation, self.texture_clock),
            image.clone(),
            egui::TextureOptions::LINEAR,
        );
        self.texture_arrivals
            .entry(path.clone())
            .or_insert_with(std::time::Instant::now);
        self.texture_sizes.insert(path.clone(), size);
        self.insert_texture(path, tex);
        true
    }

    fn insert_texture(&mut self, path: PathBuf, texture: egui::TextureHandle) {
        let bytes = texture.byte_size();
        let old = self
            .textures
            .insert(path.clone(), texture)
            .map_or(0, |previous| previous.byte_size());
        self.texture_bytes = self.texture_bytes - old + bytes;
        if self.active_thumbnails.contains(&path) {
            self.active_bytes = self.active_bytes - old + bytes;
        }
        self.touch_texture(&path);
    }

    fn missing_thumbnails(&self) -> Vec<(PathBuf, u32)> {
        self.thumb_batch
            .iter()
            .filter(|(path, size)| {
                !self.failed_thumbnails.contains(path)
                    && !self.deferred_thumbnails.contains_key(path)
                    && self
                        .texture_sizes
                        .get(path)
                        .is_none_or(|cached| cached < size)
            })
            .cloned()
            .collect()
    }

    fn retry_deferred_thumbnails(&mut self) -> bool {
        let before = self.deferred_thumbnails.len();
        self.deferred_thumbnails.retain(|path, budget| {
            self.active_thumbnails.contains(path) && self.cache_budget <= *budget
        });
        self.deferred_thumbnails.len() != before
    }

    fn poll_thumbnails(&mut self, ctx: &egui::Context) {
        while let Some(r) = self.thumbnails.as_mut().and_then(|t| t.poll()) {
            if r.generation != self.generation || !self.active_thumbnails.contains(&r.path) {
                continue;
            }
            self.loading_since.remove(&r.path);
            match r.image {
                Ok(image) => {
                    self.failed_thumbnails.remove(&r.path);
                    if !self.admit_texture(ctx, r.path.clone(), r.size, &image) {
                        self.deferred_thumbnails.insert(r.path, self.cache_budget);
                    } else {
                        self.deferred_thumbnails.remove(&r.path);
                    }
                }
                Err(_) => {
                    self.failed_thumbnails.insert(r.path);
                }
            }
        }
    }
    pub fn zoom_grid(&mut self, factor: f32) {
        if !self.expanded || !factor.is_finite() || factor <= 0.0 || factor == 1.0 {
            return;
        }
        let Some(rect) = self.grid_rect else {
            return;
        };
        let reference_width = if self.grid_reference_width > 0.0 {
            self.grid_reference_width
        } else {
            rect.width() + self.grid_gutter
        };
        let count = grid_columns(reference_width, self.grid_scale, self.grid_gutter);
        let usable =
            (reference_width - 2.0 * (GRID_HORIZONTAL_PADDING + self.grid_gutter)).max(0.0);
        // Keep thumbnail sizes within the former zoom range, apart from the
        // unavoidable single-column case in a very narrow viewport.
        let maximum = (((usable + 10.0) / (155.0 * 0.9 + 10.0)).floor() as u64)
            .clamp(1, 128)
            .max(count);
        let minimum = (((usable + 10.0) / (155.0 * 3.0 + 10.0)).ceil() as u64).clamp(1, count);
        let target = if factor > 1.0 {
            count.saturating_sub(1).max(minimum)
        } else {
            (count + 1).min(maximum)
        };
        if target == count {
            return;
        }
        self.grid_scale = ((usable - (target - 1) as f32 * 10.0) / target as f32 / 155.0).max(0.01);
        if self.grid_anchor.is_none()
            && let Some(index) = self.selection
        {
            let y = GRID_PADDING + self.grid_position(index).1 - self.grid_offset;
            if y + self.grid_step.y >= 0.0 && y <= rect.height() {
                self.grid_anchor = Some((index, y));
            } else {
                self.center = true;
            }
        }
    }
    fn grid_position(&self, index: u64) -> (u64, f32) {
        if let Some(layout) = &self.group_layout {
            layout.position(index, self.grid_step.y, self.group_header_height)
        } else {
            (
                index % self.columns.max(1),
                (index / self.columns.max(1)) as f32 * self.grid_step.y,
            )
        }
    }
    fn grid_index_at(&self, y: f32, column: u64, total: u64) -> u64 {
        if let Some(layout) = &self.group_layout {
            layout.at_y(
                y.max(0.0),
                column,
                self.grid_step.y,
                self.group_header_height,
            )
        } else {
            (((y.max(0.0) / self.grid_step.y.max(1.0)).floor() as u64) * self.columns.max(1)
                + column.min(self.columns.saturating_sub(1)))
            .min(total.saturating_sub(1))
        }
    }
    fn grid_move_rows(&self, index: u64, rows: i64, total: u64) -> u64 {
        if let Some(layout) = &self.group_layout {
            layout.move_rows(index, rows)
        } else {
            index
                .saturating_add_signed(rows.saturating_mul(self.columns.max(1) as i64))
                .min(total.saturating_sub(1))
        }
    }
    pub(crate) fn grid_thumbnail_scale(&self) -> f32 {
        self.grid_scale
    }
    pub(crate) fn restore_grid_thumbnail_scale(&mut self, scale: f32) {
        self.grid_scale = if scale.is_finite() {
            scale.clamp(0.5, 4.0)
        } else {
            1.0
        };
    }
    #[cfg(test)]
    pub(crate) fn test_strip_offset(&self) -> f32 {
        self.strip_offset
    }
    #[cfg(test)]
    pub fn test_grid_scale(&self) -> f32 {
        self.grid_scale
    }
    fn grid_wheel(&mut self, ctx: &egui::Context) {
        let Some(rect) = self
            .grid_rect
            .filter(|r| ctx.input(|i| i.pointer.hover_pos().is_some_and(|p| r.contains(p))))
        else {
            return;
        };
        let delta = ctx.input_mut(|i| {
            let mut delta = 0.0;
            i.events.retain(|event| {
                if let egui::Event::MouseWheel {
                    unit,
                    delta: wheel,
                    modifiers,
                    ..
                } = event
                    && modifiers.ctrl
                    && !modifiers.alt
                    && !modifiers.mac_cmd
                {
                    let unit_scale = match unit {
                        egui::MouseWheelUnit::Point => 0.002,
                        egui::MouseWheelUnit::Line => 0.18,
                        egui::MouseWheelUnit::Page => 0.6,
                    };
                    delta += wheel.y * unit_scale;
                    false
                } else {
                    true
                }
            });
            if delta != 0.0 {
                i.smooth_scroll_delta = egui::Vec2::ZERO;
            }
            delta
        });
        self.grid_wheel_remainder += delta;
        let steps = (self.grid_wheel_remainder / 0.18)
            .trunc()
            .clamp(-128.0, 128.0) as i32;
        if steps != 0 {
            self.grid_wheel_remainder -= steps as f32 * 0.18;
            if let Some(pointer) = ctx.input(|i| i.pointer.hover_pos()) {
                let step = self.grid_step;
                let col = ((pointer.x - rect.left() - GRID_HORIZONTAL_PADDING - self.grid_gutter)
                    .max(0.0)
                    / step.x)
                    .floor() as u64;
                let index = self.grid_index_at(
                    pointer.y - rect.top() + self.grid_offset - GRID_PADDING,
                    col,
                    self.page.as_ref().map_or(0, |page| page.total),
                );
                if self.page.as_ref().is_some_and(|p| index < p.total) {
                    let top = GRID_PADDING + self.grid_position(index).1 - self.grid_offset;
                    self.grid_anchor = Some((index, top));
                }
            }
            for _ in 0..steps.unsigned_abs() {
                self.zoom_grid(if steps > 0 { 1.2 } else { 1.0 / 1.2 });
            }
        }
    }
    pub fn key(&mut self, ctx: &egui::Context) -> Option<Item> {
        self.key_with_shortcuts(ctx, &crate::shortcuts::Overrides::default())
    }
    pub(crate) fn set_favorites(&mut self, favorites: Arc<std::collections::HashSet<PathBuf>>) {
        self.favorites = favorites;
    }
    pub(crate) fn set_photo_capability(
        &mut self,
        action: &photo_actions::PhotoAction,
        crop_supported: bool,
        rotate_supported: bool,
    ) {
        if self.context == action.context && self.generation == action.generation {
            self.photo_capability = Some((
                action.generation,
                action.item.index,
                action.item.path.clone(),
                crop_supported,
                rotate_supported,
            ));
        }
    }
    pub(crate) fn contains_photo_target(
        &self,
        generation: u64,
        context: Context,
        index: u64,
        path: &std::path::Path,
    ) -> bool {
        self.context == context
            && self.generation == generation
            && self.page.as_ref().is_some_and(|page| {
                page.items
                    .iter()
                    .any(|item| item.index == index && item.path == path)
            })
    }
    pub(crate) fn matches_photo_target(&self, action: &photo_actions::PhotoAction) -> bool {
        self.contains_photo_target(
            action.generation,
            action.context,
            action.item.index,
            &action.item.path,
        )
    }
    pub(crate) fn take_photo_action(&mut self) -> Option<photo_actions::PhotoAction> {
        self.photo_actions.pop_front()
    }
    pub(crate) fn selected_path(&self) -> Option<&std::path::Path> {
        let selected = self.selection?;
        self.page
            .as_ref()?
            .items
            .iter()
            .find(|item| item.index == selected)
            .map(|item| item.path.as_path())
    }
    pub fn has_item_focus(&self) -> bool {
        self.item_focused
    }
    pub(crate) fn has_header_focus(&self, ctx: &egui::Context) -> bool {
        self.header_navigation.has_focus(ctx)
    }
    pub(crate) fn owns_grid_input(&self, ctx: &egui::Context) -> bool {
        if !self.expanded || !(self.item_focused || self.grid_focus_intent) {
            return false;
        }
        let focused = ctx.memory(|memory| memory.focused());
        grid_focus_matches(
            focused,
            self.grid_focus_id,
            self.pending_focus_origin,
            self.focus_selection,
        )
    }
    fn relinquish_grid_focus(&mut self) {
        self.item_focused = false;
        self.focus_selection = false;
        self.grid_focus_intent = false;
        self.pending_focus_origin = None;
        self.selection_frame = None;
        self.selection_velocity = [egui::Vec2::ZERO; 2];
        self.selection_content_origin = None;
    }
    fn register_header_control(
        &mut self,
        response: &egui::Response,
        kind: header_navigation::Kind,
    ) {
        self.header_navigation.register(response, kind);
        if response.has_focus()
            && response.ctx.input(|input| {
                input.pointer.any_pressed()
                    && input
                        .pointer
                        .interact_pos()
                        .is_some_and(|point| response.rect.contains(point))
            })
        {
            self.relinquish_grid_focus();
        }
    }
    fn focus_grid_header(&mut self, ctx: &egui::Context, point: egui::Pos2) -> bool {
        if self.header_navigation.focus_nearest(ctx, point) {
            self.relinquish_grid_focus();
            true
        } else {
            false
        }
    }
    pub fn route_header_keys(&mut self, ctx: &egui::Context) -> bool {
        if !self.expanded {
            return false;
        }
        if let Some((id, rect)) = self.empty_favorites_action()
            && ctx.memory(|m| m.has_focus(id))
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp))
        {
            if !self.focus_grid_header(ctx, rect.center())
                && !Self::focus_header_at(ctx, rect.center().x)
            {
                self.toolbar_focus = true;
            }
            return true;
        }
        match self.header_navigation.route_arrows(ctx) {
            Some(header_navigation::Move::Handled) => {
                self.relinquish_grid_focus();
                true
            }
            Some(header_navigation::Move::Exit { key, origin }) => {
                self.relinquish_grid_focus();
                if key == egui::Key::ArrowUp {
                    if !Self::focus_header_at(ctx, origin.center().x) {
                        self.toolbar_focus = true;
                    }
                } else {
                    self.focus_below_grid_header(ctx, origin.center());
                }
                true
            }
            None => false,
        }
    }
    #[cfg(test)]
    pub(crate) fn test_grid_fade(&mut self, disabled: bool) {
        self.was_expanded = true;
        self.grid_opened = Some(if disabled {
            std::time::Instant::now() + std::time::Duration::from_secs(60)
        } else {
            std::time::Instant::now() - std::time::Duration::from_secs(1)
        });
    }
    #[cfg(test)]
    pub(crate) fn test_grid_page_ready(&self) -> bool {
        self.page.is_some()
    }
    #[cfg(test)]
    pub(crate) fn test_grid_focus_pending(&self) -> bool {
        self.focus_selection
    }
    #[cfg(test)]
    pub(crate) fn test_grid_glow_visible(&self) -> bool {
        self.glow.slots.iter().any(|slot| slot.alpha > 0.0)
    }
    pub fn has_tree_focus(&self, ctx: &egui::Context) -> bool {
        self.has_open_folder_tree()
            && self
                .folder_tree
                .as_ref()
                .is_some_and(|tree| tree.has_navigation_focus(ctx))
    }
    pub fn handle_tree_keys(&mut self, ctx: &egui::Context) {
        if self.has_open_folder_tree()
            && let Some(tree) = &mut self.folder_tree
        {
            tree.handle_tree_keys(ctx);
        }
    }
    fn focus_header_at(ctx: &egui::Context, x: f32) -> bool {
        let ids = ctx
            .data(|d| d.get_temp::<Vec<egui::Id>>(egui::Id::unique("header-keyboard-buttons")))
            .unwrap_or_default();
        if let Some(response) = ids
            .into_iter()
            .filter_map(|id| ctx.read_response(id))
            .min_by(|a, b| {
                (a.rect.center().x - x)
                    .abs()
                    .total_cmp(&(b.rect.center().x - x).abs())
            })
        {
            response.request_focus();
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
            true
        } else {
            false
        }
    }
    pub fn route_tree_spatial_exit(&mut self, ctx: &egui::Context) {
        let exit = self
            .folder_tree
            .as_mut()
            .and_then(|tree| tree.take_spatial_exit());
        if let Some((key, rect)) = exit {
            if key == egui::Key::ArrowUp {
                if !Self::focus_header_at(ctx, rect.center().x) {
                    self.toolbar_focus = true;
                }
            } else if key == egui::Key::ArrowRight && self.page.is_none() {
                ctx.memory_mut(|memory| {
                    memory.surrender_focus(crate::folder_tree::FolderTree::keyboard_id());
                });
                self.request_first_grid_item();
            } else if key == egui::Key::ArrowRight {
                self.focus_grid_at(rect.center());
            }
        }
    }
    fn focus_grid_at(&mut self, point: egui::Pos2) {
        let (Some(rect), Some(page)) = (self.grid_rect, self.page.as_ref()) else {
            return;
        };
        if page.total == 0 || self.columns == 0 {
            return;
        }
        let col = ((point.x - rect.left() - GRID_HORIZONTAL_PADDING - self.grid_gutter)
            / self.grid_step.x)
            .round()
            .max(0.0) as u64;
        self.selection = Some(self.grid_index_at(
            point.y - rect.top() + self.grid_offset - GRID_PADDING,
            col,
            page.total,
        ));
        self.request_grid_focus();
    }
    fn index_visible_in_grid(&self, index: u64) -> bool {
        let Some(rect) = self.grid_rect else {
            return false;
        };
        let top = GRID_PADDING + self.grid_position(index).1 - self.grid_offset;
        top < rect.height() && top + self.grid_step.y - 10.0 > 0.0
    }
    fn visible_navigation_anchor(&self, pointer: Option<egui::Pos2>) -> Option<u64> {
        let rect = self.grid_rect?;
        let page = self.page.as_ref()?;
        if page.total == 0 {
            return None;
        }
        let point = pointer
            .filter(|point| rect.contains(*point))
            .unwrap_or(rect.center());
        let center = |index: u64| {
            egui::pos2(
                rect.left()
                    + GRID_HORIZONTAL_PADDING
                    + self.grid_gutter
                    + self.grid_position(index).0 as f32 * self.grid_step.x
                    + (self.grid_step.x - 10.0).max(0.0) * 0.5,
                rect.top() + GRID_PADDING + self.grid_position(index).1 - self.grid_offset
                    + (self.grid_step.y - 10.0).max(0.0) * 0.5,
            )
        };
        if let Some(item) = page
            .items
            .iter()
            .filter(|item| {
                self.index_visible_in_grid(item.index)
                    && !self.tombstones.contains(&item.path)
                    && !self.hidden_grid_indices.contains(&item.index)
            })
            .min_by(|a, b| {
                center(a.index)
                    .distance_sq(point)
                    .total_cmp(&center(b.index).distance_sq(point))
            })
        {
            return Some(item.index);
        }
        // A delayed page must not send keyboard navigation back to old data.
        let column = ((point.x - rect.left() - GRID_HORIZONTAL_PADDING - self.grid_gutter).max(0.0)
            / self.grid_step.x.max(1.0))
        .floor() as u64;
        Some(self.grid_index_at(
            point.y - rect.top() + self.grid_offset - GRID_PADDING,
            column,
            page.total,
        ))
    }
    pub fn focus_below_header(&mut self, ctx: &egui::Context, point: egui::Pos2) {
        if self.has_open_folder_tree() && self.grid_rect.is_some_and(|rect| point.x < rect.left()) {
            self.focus_below_grid_header(ctx, point);
        } else if !self.focus_grid_header(ctx, point) {
            self.focus_grid_at(point);
        }
    }
    fn focus_below_grid_header(&mut self, ctx: &egui::Context, point: egui::Pos2) {
        if self.has_open_folder_tree()
            && self.grid_rect.is_some_and(|r| point.x < r.left())
            && let Some(tree) = &mut self.folder_tree
            && tree.focus_at(ctx, point)
        {
            self.relinquish_grid_focus();
            return;
        }
        if let Some((id, _)) = self.empty_favorites_action() {
            self.region_focus(ctx, 3, Some(id));
        } else {
            self.focus_grid_at(point);
        }
    }
    pub fn request_tree_focus(&mut self, ctx: &egui::Context) {
        if self.has_open_folder_tree()
            && let Some(tree) = &mut self.folder_tree
        {
            self.item_focused = false;
            self.focus_selection = false;
            self.grid_focus_intent = false;
            self.pending_focus_origin = None;
            self.pending_tree_origin = Some(ctx.memory(|memory| memory.focused()));
            self.tree_focus_pending = true;
            tree.request_tree_focus(ctx, self.folder_root.as_deref());
        }
    }
    pub fn request_grid_focus(&mut self) {
        if self.manual_grid_scroll {
            if self
                .selection
                .is_none_or(|index| !self.index_visible_in_grid(index))
            {
                self.selection = self
                    .visible_navigation_anchor(self.glow.pointer)
                    .or(self.selection);
            }
            self.manual_grid_scroll = false;
        }
        self.tree_focus_pending = false;
        self.pending_tree_origin = None;
        self.item_focused = false;
        self.focus_selection = true;
        self.grid_focus_intent = true;
        self.pending_focus_origin = None;
    }
    pub fn request_first_grid_item(&mut self) {
        self.manual_grid_scroll = false;
        self.selection = Some(0);
        self.center = true;
        self.request_grid_focus();
    }
    pub(crate) fn retain_tree_focus(&mut self, ctx: &egui::Context) {
        self.relinquish_grid_focus();
        self.tree_focus_pending = true;
        self.pending_tree_origin = Some(ctx.memory(|memory| memory.focused()));
        if let Some(tree) = &mut self.folder_tree {
            tree.focus_folder_rows(ctx, self.folder_root.as_deref());
        }
    }
    fn empty_favorites_action(&self) -> Option<(egui::Id, egui::Rect)> {
        self.empty_favorites_action
            .filter(|_| self.empty_favorites_message() == Some(tr("no-favorite-photos")))
    }

    fn show_empty_favorites(&mut self, ui: &mut egui::Ui, bounds: egui::Rect) {
        let button = crate::widgets::empty_favorites(ui, bounds);
        if button.enabled() && bounds.contains_rect(button.rect) {
            self.empty_favorites_action = Some((button.id, button.rect));
            if button.has_focus() {
                ui.ctx().memory_mut(|memory| {
                    memory.set_focus_lock_filter(
                        button.id,
                        egui::EventFilter {
                            tab: true,
                            vertical_arrows: true,
                            ..Default::default()
                        },
                    );
                });
            }
        }
        self.favorites_open_folder_requested |= button.clicked();
    }

    fn region_ids(&self, ctx: &egui::Context) -> Vec<Vec<egui::Id>> {
        let toolbar = ctx
            .data(|d| d.get_temp::<Vec<egui::Id>>(egui::Id::unique("header-keyboard-buttons")))
            .unwrap_or_default();
        let header = self.header_navigation.tab_ids(ctx);
        let sidebar = self
            .folder_tree
            .as_ref()
            .filter(|_| self.has_open_folder_tree())
            .map(|tree| tree.tab_ids(ctx))
            .unwrap_or_default();
        let info = crate::keyboard_navigation::pane_ids(ctx, crate::keyboard_navigation::PHOTO, 3);
        let content = self
            .empty_favorites_action()
            .map(|(id, _)| id)
            .into_iter()
            .collect();
        vec![toolbar, header, sidebar, content, info]
    }

    fn focused_region(&self, ctx: &egui::Context, toolbar_focused: bool) -> Option<usize> {
        if ctx.memory(|m| m.focused()).is_some_and(|id| {
            crate::keyboard_navigation::pane_ids(ctx, crate::keyboard_navigation::PHOTO, 3)
                .contains(&id)
        }) {
            return Some(4);
        }
        if self.has_header_focus(ctx) {
            Some(1)
        } else if self.has_tree_focus(ctx) {
            Some(2)
        } else if self
            .empty_favorites_action()
            .is_some_and(|(id, _)| ctx.memory(|m| m.has_focus(id)))
            || self.item_focused
            || self.focus_selection && self.grid_focus_intent
        {
            Some(3)
        } else if toolbar_focused {
            Some(0)
        } else {
            None
        }
    }

    fn region_focus(&mut self, ctx: &egui::Context, region: usize, id: Option<egui::Id>) {
        if region == 3 && id.is_none() {
            self.request_grid_focus();
        } else if let Some(id) = id {
            self.relinquish_grid_focus();
            ctx.memory_mut(|m| {
                m.request_focus(id);
                m.move_focus(egui::FocusDirection::None);
            });
        } else if region == 0 {
            self.relinquish_grid_focus();
            self.toolbar_focus = true;
        }
    }

    fn route_region_key(
        &mut self,
        ctx: &egui::Context,
        toolbar_focused: bool,
        cycle: bool,
    ) -> bool {
        if !self.expanded || egui::Popup::is_any_open(ctx) {
            return false;
        }
        let regions = self.region_ids(ctx);
        let focused = ctx.memory(|m| m.focused());
        let Some(current) = self.focused_region(ctx, toolbar_focused) else {
            return false;
        };
        let modifiers = ctx.input(|i| i.modifiers);
        if modifiers.ctrl || modifiers.alt || modifiers.mac_cmd {
            return false;
        }
        let keys = if modifiers.shift {
            egui::Modifiers::SHIFT
        } else {
            egui::Modifiers::NONE
        };
        let key = if cycle { egui::Key::F6 } else { egui::Key::Tab };
        if !ctx.input_mut(|i| i.consume_key(keys, key)) {
            return false;
        }
        if let Some(id) = focused {
            ctx.data_mut(|d| {
                d.insert_temp(egui::Id::unique(("gallery-region-focus", current)), id)
            });
        }
        ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
        if !cycle && (current == 1 || current == 2) {
            let ids = &regions[current];
            if let Some(index) = ids.iter().position(|id| Some(*id) == focused) {
                let next = if modifiers.shift {
                    index.checked_sub(1)
                } else {
                    index.checked_add(1).filter(|n| *n < ids.len())
                };
                if let Some(index) = next {
                    self.region_focus(ctx, current, Some(ids[index]));
                    return true;
                }
            }
        }
        for step in 1..=regions.len() {
            let next = if modifiers.shift {
                (current + regions.len() - step) % regions.len()
            } else {
                (current + step) % regions.len()
            };
            if next != 3 && regions[next].is_empty() {
                continue;
            }
            if next == 3
                && regions[next].is_empty()
                && self.page.as_ref().is_none_or(|p| p.total == 0)
            {
                continue;
            }
            let ids = &regions[next];
            let remembered = ctx
                .data(|d| d.get_temp::<egui::Id>(egui::Id::unique(("gallery-region-focus", next))));
            let id = if cycle {
                remembered
                    .filter(|id| {
                        ids.contains(id)
                            || next == 2
                                && self
                                    .folder_tree
                                    .as_ref()
                                    .is_some_and(|tree| tree.navigation_ids().contains(id))
                    })
                    .or_else(|| ids.first().copied())
            } else if modifiers.shift {
                ids.last().copied()
            } else {
                ids.first().copied()
            };
            self.region_focus(ctx, next, id);
            return true;
        }
        true
    }

    pub fn route_region_cycle(&mut self, ctx: &egui::Context, toolbar_focused: bool) -> bool {
        self.route_region_key(ctx, toolbar_focused, true)
    }

    pub fn route_region_tab(&mut self, ctx: &egui::Context, toolbar_focused: bool) -> bool {
        self.route_region_key(ctx, toolbar_focused, false)
    }
    pub fn key_with_shortcuts(
        &mut self,
        ctx: &egui::Context,
        shortcuts: &crate::shortcuts::Overrides,
    ) -> Option<Item> {
        use crate::shortcuts::{Action, consume};
        if !self.owns_grid_input(ctx) || self.playback_pending || egui::Popup::is_any_open(ctx) {
            return None;
        }
        if !ctx.text_edit_focused() {
            for (shortcut, kind) in photo_actions::KEY_ACTIONS {
                if consume(ctx, shortcuts, shortcut, true) {
                    if let Some(item) = self.page.as_ref().and_then(|page| {
                        page.items
                            .iter()
                            .find(|item| Some(item.index) == self.selection)
                    }) {
                        photo_actions::enqueue(
                            &mut self.photo_actions,
                            photo_actions::PhotoAction {
                                item: item.clone(),
                                kind,
                                context: self.context,
                                generation: self.generation,
                                origin: photo_actions::Origin::Grid,
                            },
                        );
                    }
                    return None;
                }
            }
        }
        let mut index = self.selection.unwrap_or(0);
        let resume_visible = self.manual_grid_scroll && !self.index_visible_in_grid(index);
        if resume_visible {
            index = self
                .visible_navigation_anchor(ctx.input(|input| input.pointer.hover_pos()))
                .unwrap_or(index);
        }
        let Some(page) = &self.page else { return None };
        let mut navigated = false;
        // Page keys share Previous/Next bindings in detail, but move by visible
        // rows in a grid. Consume them before single-card navigation, including
        // input delivered by the Windows native shortcut hook.
        let rows = self.grid_rect.map_or(1, |rect| {
            (rect.height() / self.grid_step.y.max(1.0)).floor().max(1.0) as u64
        });

        for (action, key, forward) in [
            (Action::Previous, "PageUp", false),
            (Action::Next, "PageDown", true),
        ] {
            let bindings: Vec<_> = crate::shortcuts::bindings(shortcuts, &action)
                .into_iter()
                .filter(|binding| binding.key.eq_ignore_ascii_case(key))
                .collect();
            if crate::shortcuts::consume_bindings(ctx, &bindings, true) {
                navigated = true;
                ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
                index = if self.group_layout.is_some() {
                    let (column, top) = self.grid_position(index);
                    let distance = self
                        .grid_rect
                        .map_or(self.grid_step.y, |rect| rect.height())
                        .max(self.grid_step.y);
                    let target = self.grid_index_at(
                        top + if forward { distance } else { -distance },
                        column,
                        page.total,
                    );
                    if target == index {
                        self.grid_move_rows(index, if forward { 1 } else { -1 }, page.total)
                    } else {
                        target
                    }
                } else if forward {
                    self.grid_move_rows(index, rows as i64, page.total)
                } else {
                    self.grid_move_rows(index, -(rows as i64), page.total)
                };
            }
        }
        if consume(ctx, shortcuts, Action::First, true) {
            navigated = true;
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
            index = if self.is_prepared() || self.playback_grid {
                page.items
                    .iter()
                    .map(|item| item.index)
                    .min()
                    .unwrap_or(index)
            } else {
                0
            };
        }
        if consume(ctx, shortcuts, Action::Last, true) {
            navigated = true;
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
            index = if self.is_prepared() || self.playback_grid {
                page.items
                    .iter()
                    .map(|item| item.index)
                    .max()
                    .unwrap_or(index)
            } else {
                page.total.saturating_sub(1)
            };
        }
        if consume(ctx, shortcuts, Action::Previous, true) {
            navigated = true;
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
            if self.grid_position(index).0 == 0 && self.has_open_folder_tree() {
                let point = self
                    .grid_focus_id
                    .and_then(|id| ctx.read_response(id))
                    .map(|r| r.rect.center());
                if let (Some(point), Some(tree)) = (point, &mut self.folder_tree)
                    && tree.focus_at(ctx, point)
                {
                    self.selection = Some(index);
                    self.manual_grid_scroll = false;
                    self.item_focused = false;
                    self.focus_selection = false;
                    self.grid_focus_intent = false;
                    self.pending_focus_origin = None;
                    return None;
                }
            }
            index = index.saturating_sub(1);
        }
        if consume(ctx, shortcuts, Action::Next, true) {
            navigated = true;
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
            index = index.saturating_add(1).min(page.total.saturating_sub(1));
        }
        if consume(ctx, shortcuts, Action::GalleryUp, true) {
            navigated = true;
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
            if self
                .group_layout
                .as_ref()
                .map_or(index < self.columns.max(1), |layout| {
                    layout.move_rows(index, -1) == index
                })
            {
                if let Some(response) = self.grid_focus_id.and_then(|id| ctx.read_response(id)) {
                    if !self.focus_grid_header(ctx, response.rect.center())
                        && !Self::focus_header_at(ctx, response.rect.center().x)
                    {
                        self.toolbar_focus = true;
                    }
                } else {
                    self.toolbar_focus = true;
                }
                self.item_focused = false;
                self.relinquish_grid_focus();
                return None;
            }
            index = self.grid_move_rows(index, -1, page.total);
        }
        if consume(ctx, shortcuts, Action::GalleryDown, true) {
            navigated = true;
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
            index = self.grid_move_rows(index, 1, page.total);
        }
        let activate = consume(ctx, shortcuts, Action::Activate, false);
        if navigated || activate {
            if resume_visible {
                self.selection_frame = None;
                self.selection_content_origin = None;
                self.selection_velocity = [egui::Vec2::ZERO; 2];
            }
            self.manual_grid_scroll = false;
            self.glow.keyboard = true;
            self.selection = Some(index);
            self.focus_selection = true;
            self.grid_focus_intent = true;
            self.pending_focus_origin = None;
        }
        if activate {
            return page.items.iter().find(|item| item.index == index).cloned();
        }
        None
    }
    pub(crate) fn take_folder_choice(&mut self) -> Option<crate::folder_tree::FolderChoice> {
        let choice = self
            .folder_tree
            .as_mut()
            .and_then(|tree| tree.take_choice());
        if let Some(choice) = &choice {
            self.folder_root = Some(choice.path.clone());
        }
        choice
    }
    pub fn take_toolbar_focus(&mut self) -> bool {
        std::mem::take(&mut self.toolbar_focus)
    }
    pub fn has_open_folder_tree(&self) -> bool {
        self.expanded
            && self.context == Context::Folder
            && self.folder_tree.as_ref().is_some_and(|tree| tree.open)
    }
    pub fn close_folder_tree(&mut self) {
        if let Some(tree) = &mut self.folder_tree
            && !tree.close_search()
        {
            tree.open = false;
        }
    }
    pub fn toggle_folder_tree(
        &mut self,
        ctx: &egui::Context,
        policy: &Arc<RwLock<PrivacySnapshot>>,
    ) {
        if self.context != Context::Folder {
            return;
        }
        let tree = self.folder_tree.get_or_insert_with(|| {
            crate::folder_tree::FolderTree::new(ctx.clone(), policy.clone())
        });
        tree.set_favorites(self.favorite_folders.clone());
        let opening = !self.expanded || !tree.open;
        if opening {
            tree.reset_width();
        }
        tree.open = opening;
        self.tree_focus_pending = opening;
        self.expanded = true;
        if !opening {
            self.request_grid_focus();
        }
    }
    pub fn set_folder_options(&mut self, root: Option<PathBuf>, recursive: bool) {
        if self.context == Context::Folder
            && self.sort_options.0 == crate::library::Sort::Path
            && (self.folder_recursive != recursive
                || root.as_ref().is_some_and(|new_root| {
                    self.folder_root
                        .as_ref()
                        .is_none_or(|old| !crate::settings::same_folder(old, new_root))
                }))
        {
            self.reset_search_page();
        }
        if let Some(root) = root {
            if self
                .folder_root
                .as_ref()
                .is_some_and(|old| !crate::settings::same_folder(old, &root))
            {
                self.search_query.clear();
            }
            self.folder_root = Some(root);
        }
        self.folder_recursive = recursive;
    }
    pub fn folder_root(&self) -> Option<PathBuf> {
        self.folder_root.clone()
    }
    pub fn take_recursive_change(&mut self) -> Option<bool> {
        self.recursive_change.take()
    }
    fn folder_edge(
        &mut self,
        ctx: &egui::Context,
        policy: &Arc<RwLock<PrivacySnapshot>>,
        bounds: egui::Rect,
        reduce_motion: bool,
    ) -> egui::Rect {
        let drawer_width = if self.expanded {
            self.folder_tree
                .as_ref()
                .map_or(0.0, |tree| tree.visible_width(ctx, bounds, reduce_motion))
        } else {
            0.0
        };
        let hover = ctx.input(|i| {
            i.pointer.hover_pos().is_some_and(|p| {
                p.x >= bounds.left() + drawer_width
                    && p.x <= bounds.left() + drawer_width + 38.0
                    && if self.expanded && self.folder_tree.as_ref().is_some_and(|t| t.open) {
                        (bounds.center().y - 48.0..=bounds.center().y + 48.0).contains(&p.y)
                    } else {
                        bounds.y_range().contains(p.y)
                    }
            })
        });
        let reveal = ctx.animate_bool_with_time(
            egui::Id::unique("folder-edge-reveal"),
            hover,
            if reduce_motion { 0.0 } else { 0.14 },
        );
        let width = 10.0 + reveal * 24.0;
        let tree_open = self.expanded && self.folder_tree.as_ref().is_some_and(|tree| tree.open);
        let shortcut_label = crate::shortcuts::bindings(
            &crate::shortcuts::current(ctx),
            &crate::shortcuts::Action::FolderPanel,
        )
        .iter()
        .map(crate::shortcuts::Binding::display)
        .collect::<Vec<_>>()
        .join(" / ");
        let panel_help = if shortcut_label.is_empty() {
            tr("folder-tree").to_owned()
        } else {
            trf(
                "folder-tree-2",
                &[("shortcut-label", (shortcut_label).to_string())],
            )
        };
        egui::Area::new(egui::Id::unique("folder-edge"))
            .order(egui::Order::Foreground)
            .constrain(false)
            .fixed_pos(egui::pos2(
                bounds.left() + drawer_width,
                bounds.center().y - 48.0,
            ))
            .show(ctx, |ui| {
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(width, 96.0), egui::Sense::click_and_drag());
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, &panel_help)
                });
                ui.painter().rect_filled(
                    rect,
                    egui::CornerRadius {
                        nw: 0,
                        ne: 8,
                        sw: 0,
                        se: 8,
                    },
                    crate::theme::card(ctx),
                );
                ui.painter().line_segment(
                    [
                        rect.center_top() + egui::vec2(0.0, 34.0),
                        rect.center_bottom() - egui::vec2(0.0, 34.0),
                    ],
                    egui::Stroke::new(2.0, crate::theme::accent_text(ctx)),
                );
                if reveal > 0.3 {
                    let icon = egui::Rect::from_center_size(rect.center(), egui::vec2(18.0, 13.0));
                    ui.painter()
                        .rect_filled(icon, 2, crate::theme::accent_text(ctx));
                    ui.painter().rect_filled(
                        egui::Rect::from_min_size(
                            icon.min - egui::vec2(0.0, 3.0),
                            egui::vec2(8.0, 5.0),
                        ),
                        2,
                        crate::theme::accent_text(ctx),
                    );
                }
                let response = response.on_hover_text(if tree_open {
                    trf(
                        "drag-to-resize",
                        &[("shortcut-label", (shortcut_label).to_string())],
                    )
                } else {
                    panel_help
                });
                if tree_open {
                    if response.hovered() || response.dragged() {
                        ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                    }
                    if response.drag_started() {
                        self.folder_drag_start =
                            self.folder_tree.as_ref().map(|tree| tree.width(bounds));
                    }
                    if let Some(delta) = response.total_drag_delta()
                        && let Some(start) = self.folder_drag_start
                        && let Some(tree) = &mut self.folder_tree
                    {
                        // The saved width is from the beginning of the gesture,
                        // so use the whole drag, not this frame's pointer delta.
                        tree.resize_width(start + delta.x, bounds);
                    }
                    if response.drag_stopped() {
                        self.folder_drag_start = None;
                    }
                } else if response.clicked() {
                    self.folder_drag_start = None;
                    self.toggle_folder_tree(ctx, policy);
                }
            });
        egui::Rect::from_min_max(bounds.min + egui::vec2(drawer_width, 0.0), bounds.max)
    }
    fn advance_favorites_verification(
        &mut self,
        ctx: &egui::Context,
        policy: &Arc<RwLock<PrivacySnapshot>>,
    ) {
        // A locked collection is published only after canonical privacy checks.
        // Checks run in independent lanes, so a sleeping network path cannot stall local checks.
        if let Some(Source::Favorites(paths)) = &self.source
            && let Ok(snapshot) = policy.read().map(|p| p.clone())
            && !snapshot.unlocked
            && !snapshot.folders.is_empty()
            && self.favorite_pending.is_none()
        {
            let paths = paths.clone();
            let verifier = self
                .favorite_verifier
                .get_or_insert_with(|| crate::favorite_verify::Verifier::new(ctx.clone()));
            let token = verifier.start(&paths, snapshot.clone());
            self.favorite_pending = Some(FavoritePending {
                allowed: vec![false; paths.len()],
                remaining: paths.len(),
                paths,
                token,
                policy: (snapshot.epoch, snapshot.unlocked, snapshot.folders),
            });
            self.source = Some(Source::VerifiedFavorites(Arc::new(vec![])));
            self.requested = None;
        }
        let mut changed = false;
        if let (Some(verifier), Some(pending)) =
            (&self.favorite_verifier, &mut self.favorite_pending)
        {
            while let Ok(reply) = verifier.rx.try_recv() {
                if reply.token == pending.token
                    && policy.read().is_ok_and(|p| {
                        (p.epoch, p.unlocked, &p.folders)
                            == (pending.policy.0, pending.policy.1, &pending.policy.2)
                    })
                    && reply.index < pending.allowed.len()
                    && let Some(allowed) = reply.allowed
                {
                    pending.remaining = pending.remaining.saturating_sub(1);
                    if allowed {
                        pending.allowed[reply.index] = true;
                        changed = true;
                    }
                }
            }
        }
        if changed {
            let selected = self
                .page
                .as_ref()
                .and_then(|p| p.items.iter().find(|i| Some(i.index) == self.selection))
                .map(|i| i.path.clone());
            let pending = self.favorite_pending.as_ref().unwrap();
            let paths: Vec<_> = pending
                .paths
                .iter()
                .zip(&pending.allowed)
                .filter(|(path, allowed)| {
                    **allowed && !self.favorite_removed_during_verification.contains(*path)
                })
                .map(|(path, _)| path.clone())
                .collect();
            self.generation = self.generation.wrapping_add(1);
            self.source = Some(match self.favorite_database.clone() {
                Some(mut query) => {
                    if let Some(selected) = selected {
                        self.favorite_anchor = Some(selected);
                        self.recenter_current = true;
                    }
                    query.verified = Some(Arc::new(paths));
                    Source::FavoriteDatabase(query)
                }
                None => {
                    self.selection = selected
                        .as_ref()
                        .and_then(|p| paths.iter().position(|x| x == p))
                        .map(|i| i as u64);
                    Source::VerifiedFavorites(Arc::new(paths))
                }
            });
            self.page = None;
            self.requested = None;
            self.clear_thumb_batch();
            if let Some(t) = &mut self.thumbnails {
                t.request(self.generation, vec![]);
            }
        }
    }
    /// Warm a bounded strip neighborhood without creating interactive UI controls.
    pub fn prewarm_strip(
        &mut self,
        ctx: &egui::Context,
        policy: &Arc<RwLock<PrivacySnapshot>>,
        current: Option<PathBuf>,
        width: f32,
    ) {
        self.sync_folder_search(ctx);
        // Do not initiate collection-wide privacy resolution just to warm a
        // hidden strip. An explicitly opened gallery starts verification; its
        // already-running replies may still be consumed below.
        if matches!(self.source, Some(Source::Favorites(_)))
            && !policy
                .read()
                .is_ok_and(|p| p.unlocked || p.folders.is_empty())
        {
            return;
        }
        if !self.expanded {
            let frame = ctx.cumulative_frame_nr();
            if self
                .last_strip_frame
                .is_none_or(|last| frame > last.saturating_add(1))
            {
                self.strip_snap = true;
            }
            self.last_strip_frame = Some(frame);
        }
        self.advance_favorites_verification(ctx, policy);
        self.poll(ctx, policy);
        if self.source.is_none() {
            return;
        }
        if self.page.is_none() {
            self.fetch(ctx, policy, self.virtual_origin, 1, current.clone());
        }
        let Some(page) = self.page.as_ref() else {
            return;
        };
        if self.recenter_current
            && current
                .as_ref()
                .is_some_and(|path| !page.items.iter().any(|item| &item.path == path))
        {
            let start = page.start;
            self.fetch(ctx, policy, start, 1, current);
            return;
        }
        let center = current
            .as_ref()
            .and_then(|path| {
                page.items
                    .iter()
                    .find(|item| &item.path == path)
                    .map(|item| item.index)
            })
            .or(page.current)
            .unwrap_or(self.virtual_origin);
        let visible = ((width.max(0.0) / 122.0).ceil() as u64).clamp(1, 128);
        let first = center.saturating_sub(visible / 2 + 16);
        let last = center.saturating_add(visible / 2 + 17);
        let size = (112.0 * ctx.pixels_per_point()).ceil().clamp(1.0, 512.0) as u32;
        let mut items: Vec<_> = page
            .items
            .iter()
            .filter(|item| {
                item.index >= first && item.index < last && !self.tombstones.contains(&item.path)
            })
            .collect();
        items.sort_by_key(|item| (item.index.abs_diff(center), item.index < center));
        let mut batch = Vec::new();
        for item in items {
            if !batch.iter().any(|(path, _)| path == &item.path) {
                batch.push((item.path.clone(), size));
            }
        }
        let start = first / PAGE_SIZE * PAGE_SIZE;
        let pages = last
            .saturating_sub(start)
            .div_ceil(PAGE_SIZE)
            .clamp(1, MAX_PAGES);
        self.fetch(ctx, policy, start, pages, current);
        let changed = self.set_thumb_batch(batch);
        self.poll_thumbnails(ctx);
        if self.retry_deferred_thumbnails() || changed {
            let missing = self.missing_thumbnails();
            self.thumbnails
                .get_or_insert_with(|| crate::thumbnails::Worker::new(ctx.clone(), policy.clone()))
                .request(self.generation, missing);
        }
    }
    #[allow(clippy::too_many_arguments)] // Explicit viewport and presentation controls share one bounded renderer.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        policy: &Arc<RwLock<PrivacySnapshot>>,
        current: Option<PathBuf>,
        reduce_motion: bool,
        thumbnail_fill: bool,
        bounds: egui::Rect,
        glass_panels: bool,
    ) -> (Option<Item>, Option<Context>) {
        self.empty_favorites_action = None;
        if self.removal_motion.active() {
            self.sync_policy(policy);
        }
        self.removal_motion.tick(
            ctx.input(|input| input.time),
            bounds,
            ctx.pixels_per_point(),
            reduce_motion,
            self.expanded,
        );
        if self.removal_motion.active() {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
        let wheel_scroll = self.expanded
            && ctx.input(|input| {
                self.grid_rect.is_some_and(|rect| {
                    input
                        .pointer
                        .hover_pos()
                        .is_some_and(|point| rect.contains(point))
                }) && input.raw.events.iter().any(|event| {
                    matches!(event,
                    egui::Event::MouseWheel { delta, modifiers, .. }
                    if delta.y != 0.0 && !modifiers.ctrl && !modifiers.alt && !modifiers.command)
                })
            });
        if wheel_scroll {
            self.manual_grid_scroll = true;
            self.focus_selection = false;
            self.pending_focus_origin = None;
            self.glow.keyboard = false;
        }
        if !self.expanded {
            self.focus_selection = false;
            self.grid_focus_intent = false;
            self.pending_focus_origin = None;
        }
        if self.tree_focus_pending && self.has_open_folder_tree() {
            let focused = ctx.memory(|memory| memory.focused());
            let drawer_control_focused = self.folder_tree.as_ref().is_some_and(|tree| {
                tree.has_navigation_focus(ctx) && !tree.has_keyboard_focus(ctx)
            });
            if drawer_control_focused
                || self.pending_tree_origin.is_some_and(|origin| {
                    focused.is_some() && focused != origin && !self.has_tree_focus(ctx)
                })
            {
                self.tree_focus_pending = false;
                self.pending_tree_origin = None;
            } else {
                self.relinquish_grid_focus();
                if let Some(tree) = &mut self.folder_tree {
                    tree.focus_folder_rows(ctx, self.folder_root.as_deref());
                }
            }
        }
        if self.grid_focus_intent && self.expanded {
            let focused = ctx.memory(|memory| memory.focused());
            if self.focus_selection {
                if let Some(origin) = self.pending_focus_origin {
                    if focused.is_some() && focused != origin && focused != self.grid_focus_id {
                        self.focus_selection = false;
                        self.grid_focus_intent = false;
                        self.pending_focus_origin = None;
                    }
                } else {
                    self.pending_focus_origin = Some(focused);
                }
            } else if self.grid_focus_id.is_some()
                && focused.is_some()
                && focused != self.grid_focus_id
            {
                self.grid_focus_intent = false;
            }
        }
        self.sync_folder_search(ctx);
        self.advance_favorites_verification(ctx, policy);
        self.poll(ctx, policy);
        if self.expanded
            && self.pending_grid_rename.is_some()
            && let Some(page) = &self.page
            && let Some(index) = page.current
        {
            self.selection = Some(index);
            self.pending_grid_rename = None;
            self.recenter_current = false;
            self.center = false;
        }
        if self.expanded
            && let Some(index) = self.pending_grid_removal
            && let Some(page) = &self.page
        {
            self.selection = (page.total > 0).then_some(index.min(page.total.saturating_sub(1)));
            self.pending_grid_removal = None;
            self.recenter_current = false;
            self.center = false;
        }
        if self.was_expanded && !self.expanded {
            self.restore_collapsed_selection(current.as_ref());
        }
        if self.expanded && !self.was_expanded {
            self.grid_opened = Some(std::time::Instant::now());
        } else if !self.expanded {
            self.grid_opened = None;
        }
        self.was_expanded = self.expanded;
        let original_bounds = bounds;
        let mut drawer_top =
            bounds.top() + GRID_HEADER_HEIGHT + ctx.global_style().spacing.item_spacing.y;
        let folder_mode = self.context == Context::Folder;
        let folder_current = self.folder_root.clone().or_else(|| {
            current
                .as_deref()
                .and_then(|p| p.parent())
                .map(PathBuf::from)
        });
        let locked_root = folder_current.as_deref().and_then(|root| {
            let policy = policy.read().ok()?;
            let protected = policy.locked_root_for(root)?;
            Some(if crate::privacy::is_under(protected, root) {
                root.to_owned()
            } else {
                protected.to_owned()
            })
        });
        let slideshow_locked = self.slideshow_locked(policy);
        let empty_message = if slideshow_locked
            || folder_mode && (locked_root.is_some() || self.locked_folder_snapshot)
        {
            Some(tr("private-content"))
        } else {
            self.empty_favorites_message()
        };
        let header_folder = locked_root.as_deref().or_else(|| {
            (!self.locked_folder_snapshot)
                .then_some(folder_current.as_deref())
                .flatten()
        });
        let bounds = if folder_mode && self.expanded {
            self.folder_edge(ctx, policy, bounds, reduce_motion)
        } else {
            bounds
        };
        if self.source.is_none() || slideshow_locked {
            if self.expanded && self.removal_motion.active() {
                egui::Area::new(egui::Id::unique("gallery-grid-removal-fallback"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(bounds.min)
                    .constrain(false)
                    .show(ctx, |ui| {
                        ui.set_clip_rect(self.grid_rect.unwrap_or(bounds).intersect(bounds));
                        self.removal_motion.paint_ghosts(ui);
                    });
            }
            if !self.expanded && self.removal_motion.active() {
                egui::Area::new(egui::Id::unique("gallery-removal-fallback"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(egui::pos2(bounds.left(), bounds.bottom() - STRIP_HEIGHT))
                    .constrain(false)
                    .show(ctx, |ui| {
                        ui.set_clip_rect(egui::Rect::from_min_max(
                            egui::pos2(bounds.left(), bounds.bottom() - STRIP_HEIGHT),
                            bounds.max,
                        ));
                        self.removal_motion.paint_fallback(ui, current.as_deref());
                    });
            }
            if self.expanded {
                // The header layout depends on width/font/options, not on the
                // folder reply. Measure and paint it now so the drawer starts
                // at the same height before and after an asynchronous load.
                egui::Area::new(egui::Id::unique("gallery-panel"))
                    .order(egui::Order::Foreground)
                    .constrain(false)
                    .fade_in(false)
                    .fixed_pos(bounds.min)
                    .show(ctx, |ui| {
                        ui.set_min_width(bounds.width().max(1.0));
                        ui.set_max_width(bounds.width().max(1.0));
                        let right = grid_cards_right(
                            ui.max_rect().left(),
                            ui.available_width(),
                            self.grid_scale,
                            ui.spacing().scroll.allocated_width(),
                        );
                        self.grid_header(ui, right, header_folder);
                        drawer_top = ui.cursor().top();
                        if let Some(message) = empty_message {
                            let empty_bounds = egui::Rect::from_min_max(
                                egui::pos2(bounds.left(), drawer_top),
                                bounds.max,
                            );
                            if self.context == Context::Favorites
                                && message == tr("no-favorite-photos")
                            {
                                self.show_empty_favorites(ui, empty_bounds);
                                return;
                            }
                            let text_rect = crate::widgets::paint_empty_message(
                                ui,
                                egui::Rect::from_min_max(
                                    egui::pos2(bounds.left(), drawer_top),
                                    bounds.max,
                                ),
                                message,
                            );
                            if slideshow_locked {
                                let top = text_rect.bottom() + crate::ui_design::group_gap(ui);
                                let button_area = egui::Rect::from_min_max(
                                    egui::pos2(bounds.left(), top.min(bounds.bottom())),
                                    bounds.max,
                                );
                                ui.scope_builder(
                                    egui::UiBuilder::new()
                                        .max_rect(button_area)
                                        .layout(egui::Layout::top_down(egui::Align::Center)),
                                    |ui| {
                                        if ui.button(tr("unlock")).clicked() {
                                            self.slideshow_unlock_requested = true;
                                        }
                                    },
                                );
                            }
                        }
                    });
            }
            if self.expanded
                && folder_mode
                && let Some(tree) = &mut self.folder_tree
            {
                tree.show(
                    ctx,
                    policy,
                    header_folder,
                    egui::Rect::from_min_max(
                        egui::pos2(original_bounds.left(), drawer_top),
                        original_bounds.max,
                    ),
                    reduce_motion,
                );
                if self.tree_focus_pending {
                    if tree.visible_width(ctx, bounds, reduce_motion) > 0.0
                        && ctx
                            .read_response(crate::folder_tree::FolderTree::keyboard_id())
                            .is_some_and(|response| response.enabled() && response.has_focus())
                    {
                        self.tree_focus_pending = false;
                        self.pending_tree_origin = None;
                    } else {
                        ctx.request_repaint();
                    }
                }
            }
            if self.expanded && empty_message.is_none() {
                let (progress, reading_exif) = ctx.data(|d| {
                    (
                        d.get_temp::<u64>(egui::Id::unique("gallery-scan-progress"))
                            .unwrap_or(0),
                        d.get_temp::<bool>(egui::Id::unique("gallery-reading-exif"))
                            .unwrap_or(false),
                    )
                });
                let message = if self.context == Context::Playback {
                    tr("loading-playback-order").to_owned()
                } else if folder_mode && self.folder_recursive {
                    trn(
                        if reading_exif {
                            "loading-subfolders-exif"
                        } else {
                            "loading-subfolders"
                        },
                        progress,
                    )
                } else if folder_mode && reading_exif {
                    tr("loading-photos-exif").to_owned()
                } else {
                    tr("loading-photos").to_owned()
                };
                egui::Area::new(egui::Id::unique("gallery-grid-loading"))
                    .order(egui::Order::Foreground)
                    .pivot(egui::Align2::CENTER_CENTER)
                    .fixed_pos(bounds.center())
                    .show(ctx, |ui| {
                        ui.set_opacity(self.chrome_opacity);
                        egui::Frame::new()
                            .fill(crate::theme::surface(ui.ctx()))
                            .corner_radius(12)
                            .inner_margin(12)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let (dots, _) = ui.allocate_exact_size(
                                        egui::vec2(
                                            crate::loading_indicator::WAVE_SIZE.x,
                                            crate::loading_indicator::WAVE_SIZE
                                                .y
                                                .max(ui.spacing().interact_size.y),
                                        ),
                                        egui::Sense::hover(),
                                    );
                                    let elapsed = self
                                        .grid_opened
                                        .map_or(std::time::Duration::ZERO, |start| start.elapsed());
                                    crate::loading_indicator::paint(
                                        ui,
                                        dots.center(),
                                        elapsed,
                                        crate::loading_indicator::Style::Wave,
                                    );
                                    ui.label(&message);
                                });
                            });
                    });
                #[cfg(test)]
                ctx.data_mut(|d| d.insert_temp(egui::Id::unique("gallery-loading-test"), message));
            }
            return (None, None);
        }
        let mut chosen = None;
        let context_change = None;
        // A pending first page has no measured viewport yet. Start at the
        // planned photo, not at index zero in the reserved history window.
        let mut viewport = (self.virtual_origin, 1u64);
        let mut batch = Vec::new();
        let full = self.expanded;
        if full {
            self.visible_card_rects.clear();
        }
        let prepared = self.is_prepared();
        if full {
            self.grid_wheel(ctx);
        }
        let area = egui::Area::new(egui::Id::unique("gallery-panel"))
            .fade_in(false)
            .order(egui::Order::Foreground);
        let area = if full {
            area.fixed_pos(bounds.min).constrain(false)
        } else {
            area.fixed_pos(egui::pos2(bounds.left(), bounds.bottom() - STRIP_HEIGHT))
                .constrain(false)
        };
        if !full {
            let strip = egui::Rect::from_min_max(
                egui::pos2(bounds.left(), bounds.bottom() - STRIP_HEIGHT),
                bounds.max,
            );
            let pass = ctx.cumulative_pass_nr();
            ctx.data_mut(|d| {
                d.insert_temp(egui::Id::unique("settings-filmstrip-rect"), (pass, strip))
            });
        }
        area.show(ctx, |ui| {
            ui.set_opacity(self.chrome_opacity);
            if full {
                let alpha = self
                    .grid_opened
                    .map_or(1.0, |start| grid_open_alpha(start.elapsed(), reduce_motion));
                ui.set_opacity(alpha * self.chrome_opacity);
                if alpha < 0.05 {
                    ui.disable();
                }
                if alpha < 1.0 {
                    ctx.request_repaint_after(std::time::Duration::from_millis(16));
                }
            }
            let width = bounds.width();
            let height = if full {
                bounds.height().max(0.0)
            } else {
                STRIP_HEIGHT
            };
            egui::Frame::new()
                .fill(if glass_panels {
                    egui::Color32::TRANSPARENT
                } else {
                    egui::Color32::from_black_alpha(if full { 255 } else { 238 })
                })
                .show(ui, |ui| {
                    ui.set_min_size(egui::vec2(width, height));
                    ui.set_max_size(egui::vec2(width, height));
                    ui.interact(
                        egui::Rect::from_min_size(ui.min_rect().min, egui::vec2(width, height)),
                        egui::Id::unique("gallery-background"),
                        egui::Sense::CLICK,
                    );
                    if full {
                        let cards_right = grid_cards_right(
                            ui.max_rect().left(),
                            ui.available_width(),
                            self.grid_scale,
                            ui.spacing().scroll.allocated_width(),
                        );
                        self.grid_header(ui, cards_right, header_folder);
                        drawer_top = ui.cursor().top();
                        self.sync_folder_search(ctx);
                        if let Some(message) = empty_message {
                            let empty_bounds = egui::Rect::from_min_max(egui::pos2(bounds.left(), drawer_top), bounds.max);
                            if self.context == Context::Favorites && message == tr("no-favorite-photos") {
                                self.show_empty_favorites(ui, empty_bounds);
                            } else {
                                crate::widgets::paint_empty_message(ui, empty_bounds, message);
                            }
                            return;
                        }
                    }
                    if let Some(error) = &self.error {
                        ui.colored_label(CANVAS_TEXT, error);
                        let retry = if self.playback_grid {
                            tr("close-and-reload-playback-order")
                        } else {
                            tr("try-again")
                        };
                        if ui.button(retry).clicked() {
                            if self.playback_grid {
                                self.expanded = false;
                            }
                            self.requested = None;
                            self.error = None;
                        }
                        if self.page.is_none() {
                            return;
                        }
                    }
                    let Some(page) = &self.page else {
                        if !full && self.removal_motion.active() {
                            self.removal_motion.paint_fallback(ui, current.as_deref());
                        } else if full && (prepared || self.playback_grid || self.favorite_database.is_some()) {
                            let content = egui::Rect::from_min_max(egui::pos2(bounds.left(), drawer_top), bounds.max);
                            let elapsed = self.grid_opened.map_or(std::time::Duration::ZERO, |start| start.elapsed());
                            crate::loading_indicator::paint(ui, content.center(), elapsed, crate::loading_indicator::Style::Wave);
                            self.removal_motion.paint_ghosts(ui);
                        } else {
                            ui.colored_label(CANVAS_TEXT, tr("loading"));
                            if full { self.removal_motion.paint_ghosts(ui); }
                        }
                        return;
                    };
                    if !full { self.removal_motion.page_ready(); }
                    self.removal_motion.begin_frame();
                    let total = page.total;
                    let padding = if full { GRID_PADDING } else { 8.0 };
                    let gutter = if full {
                        ui.spacing().scroll.allocated_width()
                    } else {
                        0.0
                    };
                    let (columns, mut cell, mut step) = if full {
                        self.grid_reference_width = original_bounds.width();
                        grid_geometry_with_columns(
                            ui.available_width(),
                            grid_columns(self.grid_reference_width, self.grid_scale, gutter),
                            gutter,
                        )
                    } else {
                        (
                            total.max(1),
                            egui::vec2(112.0, 96.0),
                            egui::vec2(122.0, 96.0),
                        )
                    };
                    let name_height = if full && self.show_names {
                        ui.fonts_mut(|fonts| {
                            fonts.row_height(&egui::FontId::proportional(self.filename_font_size))
                        }) + 10.0
                    } else {
                        0.0
                    };
                    cell.y += name_height;
                    step.y += name_height;
                    let strip_cards_width = total.saturating_sub(1) as f32 * step.x
                        + if total > 0 { cell.x } else { 0.0 };
                    let strip_fits =
                        !full && strip_cards_width + 2.0 * padding <= ui.available_width();
                    let strip_center = if strip_fits {
                        ((ui.available_width() - strip_cards_width) * 0.5 - padding).max(0.0)
                    } else {
                        0.0
                    };
                    let padding_x = if full { GRID_HORIZONTAL_PADDING } else { padding } + gutter + strip_center;
                    // The drawer already animates the grid's layout. Follow the
                    // resulting card rect directly while its cell size changes.
                    let layout_changed = full && (self.grid_step != step || self.columns != columns);
                    let follow_card = reduce_motion
                        || layout_changed
                        || (!full && self.removal_motion.active());
                    if full {
                        let header_height = ui.text_style_height(&egui::TextStyle::Body) + 14.0;
                        if self.grid_anchor.is_none()
                            && !self.center
                            && self.grid_rect.is_some()
                            && (self.columns != columns
                                || (self.grid_step.y - step.y).abs() > 0.01
                                || (self.group_header_height - header_height).abs() > 0.01)
                        {
                            let index =
                                self.grid_index_at(self.grid_offset - GRID_PADDING, 0, total);
                            let top = GRID_PADDING + self.grid_position(index).1 - self.grid_offset;
                            self.grid_anchor = Some((index, top));
                        }
                        self.group_header_height = header_height;
                        self.grid_step = step;
                        self.grid_gutter = gutter;
                    }
                    self.columns = columns;
                    if full {
                        let groups = page.groups.as_ref();
                        let stale = match (&self.group_layout, groups) {
                            (Some(layout), Some(groups)) => {
                                layout.columns != columns || !Arc::ptr_eq(&layout.index, groups)
                            }
                            (None, None) => false,
                            _ => true,
                        };
                        if stale {
                            self.group_layout = groups.map(|groups| {
                                Arc::new(group_layout::GroupLayout::new(groups.clone(), columns))
                            });
                        }
                    }
                    let rows = if full { total.div_ceil(columns) } else { 1 };
                    let mut scroll = if full {
                        // Keep the floating bar inside the right padding and
                        // visible even when the pointer is outside the grid.
                        let style = &mut ui.spacing_mut().scroll;
                        style.bar_outer_margin = 2.0;
                        style.floating_width = 6.0;
                        style.dormant_handle_opacity = 0.85;
                        style.active_handle_opacity = 0.85;
                        style.dormant_background_opacity = 0.60;
                        style.active_background_opacity = 0.60;
                        egui::ScrollArea::vertical()
                            .animated(!reduce_motion)
                            .scroll_bar_visibility(
                                egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                            )
                            .auto_shrink([false, false])
                    } else {
                        // Keep the scrollbar handle opaque, but let the photo
                        // show through its track (80% transparent).
                        ui.visuals_mut().extreme_bg_color = if glass_panels {
                            egui::Color32::from_black_alpha(51)
                        } else {
                            egui::Color32::BLACK
                        };
                        ui.spacing_mut().scroll.floating = false;
                        ui.spacing_mut().scroll.bar_width = 10.0;
                        ui.spacing_mut().scroll.bar_inner_margin = 5.0;
                        ui.spacing_mut().scroll.bar_outer_margin = 0.0;
                        egui::ScrollArea::horizontal()
                            // Our strip spring resets native motion while navigating.
                            // Derive visibility from the actual extent so those resets
                            // cannot restart the scrollbar's entrance animation.
                            .scroll_bar_visibility(if !strip_fits {
                                egui::scroll_area::ScrollBarVisibility::AlwaysVisible
                            } else {
                                egui::scroll_area::ScrollBarVisibility::AlwaysHidden
                            })
                    };
                    let reveal_grid_focus =
                        full && self.grid_anchor.is_none() && !self.center && self.focus_selection;
                    if full {
                        if let Some((index, y)) = self.grid_anchor.take() {
                            reset_strip_motion(ctx, self.grid_scroll_id);
                            scroll = scroll.vertical_scroll_offset(
                                (self.grid_position(index).1 + padding - y).max(0.0),
                            );
                            self.center = false;
                        } else if self.center
                            && let Some(index) = self.selection
                        {
                            reset_strip_motion(ctx, self.grid_scroll_id);
                            scroll = scroll.vertical_scroll_offset(
                                (self.grid_position(index).1 + padding
                                    - if prepared || self.playback_grid {
                                        padding
                                    } else {
                                        height / 2.0
                                    })
                                .max(0.0),
                            );
                            self.center = false;
                        }
                    } else {
                        let hovered = self.strip_rect.is_some_and(|rect| {
                            ctx.input(|i| i.pointer.hover_pos().is_some_and(|p| rect.contains(p)))
                        });
                        let now = std::time::Instant::now();
                        let (left_strip, remaining) = strip_leave_recenter(
                            &mut self.strip_hovered,
                            &mut self.strip_leave_deadline,
                            hovered,
                            now,
                        );
                        if let Some(remaining) = remaining {
                            ctx.request_repaint_after(remaining);
                        }
                        if hovered
                            && ctx.input(|i| {
                                i.smooth_scroll_delta != egui::Vec2::ZERO || i.pointer.any_down()
                            })
                        {
                            self.strip_target_offset = None;
                            self.strip_velocity = 0.0;
                        }
                        let view_width = ui.available_width().max(0.0);
                        if self.strip_snap {
                            self.strip_offset = strip_target(
                                0.0,
                                self.selection,
                                total,
                                step.x,
                                cell.x,
                                view_width,
                                false,
                                true,
                            );
                            self.strip_target_offset = None;
                            self.strip_velocity = 0.0;
                            self.strip_shift = 0;
                            self.strip_snap = false;
                            self.center = false;
                            reset_strip_motion(ctx, self.strip_id);
                            scroll = scroll.horizontal_scroll_offset(self.strip_offset);
                        }
                        // Index changes are a change of coordinates, not movement. Rebase
                        // both spring endpoints before asking the spring to move the strip.
                        let rebase = self.strip_shift as f32 * step.x;
                        self.strip_offset += rebase;
                        if let Some(target) = &mut self.strip_target_offset {
                            *target += rebase;
                        }
                        if let Some((false, origin)) = &mut self.selection_content_origin {
                            origin.x -= rebase;
                        }
                        let shifted = self.strip_target_offset.unwrap_or(self.strip_offset);
                        let reposition = self.center || left_strip;
                        self.strip_shift = 0;
                        if reposition {
                            self.strip_target_offset = Some(strip_target(
                                shifted,
                                self.selection,
                                total,
                                step.x,
                                cell.x,
                                view_width,
                                hovered || remaining.is_some(),
                                true,
                            ));
                        }
                        if let Some(target) = self.strip_target_offset {
                            let dt = ctx.input(|i| i.stable_dt).clamp(0.0, 0.05);
                            // At large offsets, f32 cannot represent the spring's small
                            // final steps. Feeding the rounded position back each frame
                            // otherwise keeps velocity alive indefinitely.
                            let precision = target.next_up() - target;
                            let (offset, velocity) = if precision > 0.1
                                && (target - self.strip_offset).abs() <= precision
                            {
                                (target, 0.0)
                            } else {
                                spring_step(
                                    self.strip_offset,
                                    self.strip_velocity,
                                    target,
                                    dt,
                                    reduce_motion,
                                )
                            };
                            self.strip_velocity = velocity;
                            let done = offset == target && velocity == 0.0;
                            reset_strip_motion(ctx, self.strip_id);
                            scroll =
                                scroll.horizontal_scroll_offset(if done { target } else { offset });
                            if done {
                                self.strip_target_offset = None;
                                self.strip_velocity = 0.0;
                            } else {
                                ctx.request_repaint_after(std::time::Duration::from_millis(16));
                            }
                        } else if rebase != 0.0 {
                            reset_strip_motion(ctx, self.strip_id);
                            scroll = scroll.horizontal_scroll_offset(self.strip_offset);
                        }
                        self.center = false;
                    }
                    self.item_focused = false;
                    let group_layout = self.group_layout.clone();
                    let header_height = self.group_header_height;
                    let grid_position = |index: u64| {
                        group_layout.as_ref().map_or_else(
                            || {
                                (
                                    index % columns.max(1),
                                    (index / columns.max(1)) as f32 * step.y,
                                )
                            },
                            |layout| layout.position(index, step.y, header_height),
                        )
                    };
                    let grid_index_at = |y: f32, column: u64| {
                        group_layout.as_ref().map_or_else(
                            || {
                                (((y.max(0.0) / step.y.max(1.0)).floor() as u64) * columns.max(1)
                                    + column.min(columns.saturating_sub(1)))
                                .min(total.saturating_sub(1))
                            },
                            |layout| layout.at_y(y.max(0.0), column, step.y, header_height),
                        )
                    };
                    let output = scroll
                        .id_salt(if full {
                            "gallery-grid"
                        } else {
                            "gallery-strip"
                        })
                        .show_viewport(ui, |ui, vis| {
                            let content = if full {
                                egui::vec2(
                                    ui.available_width(),
                                    group_layout
                                        .as_ref()
                                        .map_or(rows as f32 * step.y, |layout| {
                                            layout.height(step.y, header_height)
                                        })
                                        + 2.0 * padding,
                                )
                            } else {
                                egui::vec2(
                                    if strip_fits {
                                        ui.available_width()
                                    } else {
                                        total as f32 * step.x + 2.0 * padding
                                    },
                                    step.y + padding,
                                )
                            };
                            let (all, _) = ui.allocate_exact_size(content, egui::Sense::hover());
                            if reveal_grid_focus && let Some(index) = self.selection {
                                let mut target = egui::Rect::from_min_size(
                                    all.min
                                        + egui::vec2(
                                            padding_x + grid_position(index).0 as f32 * step.x,
                                            padding + grid_position(index).1,
                                        ),
                                    cell,
                                );
                                if index == 0 {
                                    target.min.y -= padding;
                                }
                                if index == total.saturating_sub(1) {
                                    target.max.y += padding;
                                }
                                ui.scroll_to_rect_animation(
                                    target,
                                    None,
                                    egui::style::ScrollAnimation::new(
                                        5000.0,
                                        egui::emath::Rangef::new(0.10, 0.20),
                                    ),
                                );
                            }
                            let (first, last) = if full && group_layout.is_some() {
                                let first = grid_index_at(vis.min.y - padding - step.y, 0);
                                let last = grid_index_at(vis.max.y - padding + step.y, columns - 1)
                                    .saturating_add(1);
                                (first, last)
                            } else if full {
                                (
                                    (((vis.min.y - padding).max(0.0) / step.y).floor() as u64)
                                        .saturating_sub(1)
                                        * columns,
                                    ((((vis.max.y - padding).max(0.0) / step.y).ceil() as u64 + 1)
                                        * columns)
                                        .min(total),
                                )
                            } else {
                                (
                                    ((vis.min.x / step.x).floor().max(0.0) as u64)
                                        .saturating_sub(1),
                                    (vis.max.x / step.x).ceil() as u64 + 1,
                                )
                            };
                            let first = first.min(total);
                            let last = last.min(total);
                            let start = first / PAGE_SIZE * PAGE_SIZE;
                            if self.playback_grid {
                                self.playback_viewport = first..last;
                                let after = self.virtual_origin + self.grid_known_end;
                                let before = self.grid_backward_limit.map_or(0, |limit| self.virtual_origin.saturating_sub(limit));
                                let missing = (first.max(before)..last.min(after)).find(|index| {
                                    !self.hidden_grid_indices.contains(index)
                                        && page.items.binary_search_by_key(index, |item| item.index).is_err()
                                });
                                self.grid_demand = missing
                                    .map(|index| index / PAGE_SIZE * PAGE_SIZE)
                                    .or_else(|| {
                                        (!self.grid_complete
                                            && !self.grid_truncated
                                            && last.saturating_add(PAGE_SIZE) >= after)
                                            .then_some(after)
                                    });
                            }
                            viewport = (
                                start,
                                last.saturating_sub(start)
                                    .div_ceil(PAGE_SIZE)
                                    .clamp(1, MAX_PAGES),
                            );
                            #[cfg(test)]
                            ctx.data_mut(|data| data.insert_temp(egui::Id::unique("test-group-heading-positions"), Vec::<(String, f32, f32)>::new()));
                            if full && let Some(layout) = &group_layout {
                                let first_group =
                                    layout.group_for_index(first.min(total.saturating_sub(1)));
                                let last_group = layout.group_for_index(
                                    last.saturating_sub(1).min(total.saturating_sub(1)),
                                );
                                for n in first_group..=last_group {
                                    let group = &layout.index.groups[n];
                                    if let Some(parent) = &group.header
                                        && page
                                            .items
                                            .get(
                                                page.items.partition_point(|item| {
                                                    item.index < group.start
                                                }),
                                            )
                                            .is_some_and(|item| {
                                                item.index < group.end
                                                    && !self.tombstones.contains(&item.path)
                                            })
                                    {
                                        let y = all.top()
                                            + padding
                                            + layout.top(n, step.y, header_height);
                                        let rect = egui::Rect::from_min_size(
                                            egui::pos2(all.left() + padding_x, y),
                                            egui::vec2(
                                                (all.width() - padding_x - GRID_HORIZONTAL_PADDING - gutter).max(0.0),
                                                header_height,
                                            ),
                                        );
                                        if ui.clip_rect().intersects(rect) {
                                            let text = crate::path_display::display_path(parent);
                                            let mut heading = ui.new_child(
                                                egui::UiBuilder::new()
                                                    .max_rect(rect)
                                                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                                            );
                                            heading.set_clip_rect(heading.clip_rect().intersect(rect));
                                            heading.set_max_width(rect.width());
                                            heading.add(
                                                egui::Label::new(
                                                    egui::RichText::new(&text)
                                                        .color(CANVAS_TEXT),
                                                )
                                                .truncate()
                                                .halign(egui::Align::LEFT)
                                                .selectable(false),
                                            )
                                            .on_hover_text(text.clone());
                                            #[cfg(test)]
                                            {
                                                let mut text_x = None;
                                                ui.painter().for_each_shape(|shape| {
                                                    if let egui::Shape::Text(shape) = &shape.shape
                                                        && shape.galley.job.text == text {
                                                        text_x = Some(shape.pos.x);
                                                    }
                                                });
                                                if let Some(text_x) = text_x {
                                                    ctx.data_mut(|data| data.get_temp_mut_or_default::<Vec<(String, f32, f32)>>(egui::Id::unique("test-group-heading-positions")).push((text, rect.left(), text_x)));
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            let mut selected_rect = None;
                            let glow_slot = ui.painter().add(egui::Shape::Noop);
                            let pointer = ctx.input(|i| i.pointer.hover_pos());
                            let pointer_inside =
                                pointer.is_some_and(|p| ui.clip_rect().contains(p));
                            if ctx.input(|i| {
                                i.pointer.delta() != egui::Vec2::ZERO || i.pointer.any_pressed()
                            }) {
                                self.glow.keyboard = false;
                            }
                            let mut hover_candidate = None;
                            let mut focus_candidate = None;
                            let mut visible_glow = Vec::new();
                            let mut removal_occurrences = std::collections::HashMap::<&std::path::Path, usize>::new();
                            if !full && self.removal_motion.active() {
                                for item in &page.items { *removal_occurrences.entry(&item.path).or_default() += 1; }
                            }
                            for item in page
                                .items
                                .iter()
                                .filter(|v| {
                                    v.index >= first
                                        && v.index < last
                                        && !self.tombstones.contains(&v.path)
                                })
                            {
                                let (x, y) = if full {
                                    grid_position(item.index)
                                } else {
                                    (item.index, 0.0)
                                };
                                let rect = egui::Rect::from_min_size(
                                    all.min
                                        + egui::vec2(padding_x + x as f32 * step.x, padding + y),
                                    cell,
                                );
                                let rect = if full { rect } else { self.removal_motion.rect(&item.path, rect, removal_occurrences.get(item.path.as_path()).is_some_and(|count| *count > 1)) };
                                if rect.intersects(ui.clip_rect()) {
                                    let texture = self.textures.get(&item.path).cloned();
                                    self.removal_motion.record(removal::Card { path: item.path.clone(), rect, texture, fill: thumbnail_fill });
                                }
                                #[cfg(test)]
                                if full && x == 0 {
                                    ctx.data_mut(|d| {
                                        d.insert_temp(
                                            egui::Id::unique("gallery-first-column-test-rect"),
                                            rect,
                                        )
                                    });
                                }
                                #[cfg(test)]
                                if full && x + 1 == columns.min(total.max(1)) {
                                    ctx.data_mut(|d| {
                                        d.insert_temp(
                                            egui::Id::unique("gallery-last-column-test-rect"),
                                            rect,
                                        )
                                    });
                                }
                                let star_hit = egui::Rect::from_center_size(
                                    rect.right_top() + egui::vec2(-18.0, 18.0), egui::vec2(28.0, 28.0));
                                let star_press = ctx.input(|input| input.pointer.primary_down()
                                    && input.pointer.interact_pos().is_some_and(|pos| star_hit.contains(pos)));
                                let previous_focus = ctx.memory(|memory| memory.focused());
                                let mut card_ui = ui.new_child(
                                    egui::UiBuilder::new()
                                        .scope_id(egui::Id::unique((
                                            "gallery-card",
                                            self.generation,
                                            full,
                                            item.index,
                                            &item.path,
                                        )))
                                        .max_rect(rect),
                                );
                                let response = card_ui.put(
                                    rect,
                                    egui::Button::new(trf("photos", &[("a", (crate::number_format::integer(item.index + 1)).to_string())]))
                                    .frame(false),
                                );
                                if !full { crate::keyboard_navigation::register(ctx, crate::keyboard_navigation::PHOTO, 2, true, &response); }
                                let name =
                                    item.path.file_name().unwrap_or_default().to_string_lossy();
                                let image_card = egui::Rect::from_min_max(
                                    rect.min,
                                    rect.max - egui::vec2(0.0, name_height),
                                );
                                let name_band = egui::Rect::from_min_max(
                                    egui::pos2(rect.left(), image_card.bottom()),
                                    rect.max,
                                );
                                let reacquire_visible = full
                                    && self.grid_focus_intent
                                    && !self.focus_selection
                                    && ctx.memory(|memory| memory.focused()).is_none()
                                    && rect.intersects(ui.clip_rect());
                                if full
                                    && (self.focus_selection || reacquire_visible)
                                    && !self.recenter_current
                                    && response.enabled()
                                    && self.selection == Some(item.index)
                                    && (self.item_focused || self.grid_focus_intent)
                                    && grid_focus_matches(
                                        ctx.memory(|memory| memory.focused()),
                                        self.grid_focus_id,
                                        self.pending_focus_origin,
                                        self.focus_selection,
                                    )
                                {
                                    response.request_focus();
                                    ctx.memory_mut(|memory| {
                                        memory.move_focus(egui::FocusDirection::None)
                                    });
                                    if response.has_focus() {
                                        self.focus_selection = false;
                                        self.grid_focus_intent = true;
                                        self.grid_focus_id = Some(response.id);
                                        self.pending_focus_origin = None;
                                        if !reacquire_visible {
                                            self.glow.keyboard = true;
                                        }
                                    }
                                }
                                if response.gained_focus() && !star_press {
                                    self.selection = Some(item.index);
                                }
                                if star_press && response.has_focus()
                                    && let Some(previous) = previous_focus.filter(|id| *id != response.id)
                                {
                                    ctx.memory_mut(|memory| memory.request_focus(previous));
                                }
                                if response.has_focus() {
                                    self.grid_focus_id = Some(response.id);
                                    self.grid_focus_intent = true;
                                    ctx.memory_mut(|m| {
                                        m.set_focus_lock_filter(
                                            response.id,
                                            egui::EventFilter {
                                                vertical_arrows: true,
                                                horizontal_arrows: true,
                                                tab: true,
                                                ..Default::default()
                                            },
                                        )
                                    });
                                }
                                self.item_focused |= response.has_focus();
                                if !pointer.is_some_and(|pos| star_hit.contains(pos)) {
                                    card_tooltip(&response, &name, self.glow.keyboard);
                                }

                                ui.painter()
                                    .rect_filled(rect, 10.0, egui::Color32::from_gray(35));
                                if let Some(tex) = self.textures.get(&item.path) {
                                    let (image_rect, uv) = thumbnail_geometry(
                                        image_card,
                                        tex.size_vec2(),
                                        thumbnail_fill,
                                    );
                                    if full {
                                        self.visible_card_rects.push((
                                            item.index,
                                            image_rect,
                                            ui.clip_rect(),
                                        ));
                                    }
                                    let alpha = self
                                        .texture_arrivals
                                        .get(&item.path)
                                        .map_or(1.0, |started| {
                                            thumbnail_alpha(started.elapsed(), reduce_motion)
                                        });
                                    if alpha < 1.0 {
                                        ctx.request_repaint_after(
                                            std::time::Duration::from_millis(16),
                                        );
                                    }
                                    egui::Image::new((tex.id(), image_rect.size()))
                                        .uv(uv)
                                        .corner_radius(10)
                                        .tint(egui::Color32::from_white_alpha(
                                            (alpha * 255.0) as u8,
                                        ))
                                        .paint_at(ui, image_rect);
                                } else if self.failed_thumbnails.contains(&item.path) {
                                    paint_failed_thumbnail(ui, image_card, &item.path);
                                } else {
                                    let started = *self
                                        .loading_since
                                        .entry(item.path.clone())
                                        .or_insert_with(std::time::Instant::now);
                                    crate::loading_indicator::paint(
                                        ui,
                                        image_card.center(),
                                        started.elapsed(),
                                        crate::loading_indicator::Style::Compact,
                                    );
                                }
                                if name_height > 0.0 {
                                    let query = if self.context == Context::Folder {
                                        self.search_query.as_str()
                                    } else {
                                        ""
                                    };
                                    let job = filename_layout(
                                        ui,
                                        &name,
                                        query,
                                        (name_band.width() - 12.0).max(0.0),
                                        self.filename_font_size,
                                    );
                                    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
                                    ui.painter()
                                        .with_clip_rect(name_band.intersect(ui.clip_rect()))
                                        .galley(
                                            egui::pos2(
                                                name_band.left() + 6.0,
                                                name_band.center().y - galley.size().y * 0.5,
                                            ),
                                            galley,
                                            CANVAS_TEXT,
                                        );
                                }
                                if item
                                    .playback
                                    .as_ref()
                                    .is_some_and(|pick| pick.target.offset == 0)
                                    || prepared && item.index == self.virtual_origin
                                {
                                    let label = match full {
                                        _ if full => tr("on-start").to_owned(),
                                        _ => tr("now").to_owned(),
                                    };
                                    let badge_font = egui::FontId::proportional(
                                        crate::theme::font_size(ctx, 13.0),
                                    );
                                    let label_size = ui
                                        .painter()
                                        .layout_no_wrap(
                                            label.clone(),
                                            badge_font.clone(),
                                            egui::Color32::WHITE,
                                        )
                                        .size();
                                    let badge = egui::Rect::from_min_size(
                                        rect.left_top() + egui::vec2(4.0, 4.0),
                                        label_size + egui::vec2(12.0, 8.0),
                                    );
                                    ui.painter().rect_filled(
                                        badge,
                                        4.0,
                                        egui::Color32::from_black_alpha(220),
                                    );
                                    ui.painter().text(
                                        badge.center(),
                                        egui::Align2::CENTER_CENTER,
                                        label,
                                        badge_font,
                                        egui::Color32::WHITE,
                                    );
                                }
                                let favorite = self.favorites.contains(&item.path);
                                let star_rect = egui::Rect::from_center_size(
                                    image_card.right_top() + egui::vec2(-18.0, 18.0),
                                    egui::vec2(28.0, 28.0),
                                );
                                #[cfg(test)]
                                ctx.data_mut(|data| data.insert_temp(egui::Id::unique(("gallery-star-test-rect", item.index, full)), star_rect));
                                let star_hover = pointer_inside && pointer.is_some_and(|p| image_card.contains(p));
                                photo_actions::paint_favorite(
                                    ui, response.id.with("favorite-visual"), star_rect,
                                    favorite, star_hover, reduce_motion,
                                );
                                let star_response = card_ui.interact(star_rect, response.id.with("favorite"), egui::Sense::CLICK);
                                if !full { crate::keyboard_navigation::register(ctx, crate::keyboard_navigation::PHOTO, 2, true, &star_response); }
                                if star_response.hovered() {
                                    let label = if favorite { tr("remove-from-favorites") } else { tr("add-to-favorites") };
                                    let hint = crate::shortcuts::bindings(&crate::shortcuts::current(ctx), &crate::shortcuts::Action::Favorite)
                                        .iter().map(crate::shortcuts::Binding::display).collect::<Vec<_>>().join(" / ");
                                    let tooltip = if hint.is_empty() { label.to_owned() } else { format!("{label} · {hint}") };
                                    star_response.clone().on_hover_text(tooltip);
                                }
                                let star_clicked = star_hover && (star_response.clicked()
                                    || response.clicked() && pointer.is_some_and(|p| star_rect.contains(p)));
                                if star_clicked {
                                    photo_actions::enqueue(&mut self.photo_actions, photo_actions::PhotoAction {
                                        item: item.clone(), kind: photo_actions::ActionKind::Favorite,
                                        context: self.context, generation: self.generation, origin: if full { photo_actions::Origin::Grid } else { photo_actions::Origin::Strip },
                                    });
                                }
                                if response.secondary_clicked() {
                                    if full { self.selection = Some(item.index); }
                                    self.photo_capability = None;
                                    photo_actions::enqueue(&mut self.photo_actions, photo_actions::PhotoAction {
                                        item: item.clone(), kind: photo_actions::ActionKind::Probe,
                                        context: self.context, generation: self.generation, origin: if full { photo_actions::Origin::Grid } else { photo_actions::Origin::Strip },
                                    });
                                }
                                let capabilities = self.photo_capability.as_ref().filter(|(generation, index, path, _, _)|
                                    *generation == self.generation && *index == item.index && *path == item.path)
                                    .map_or((false, false), |(_, _, _, crop, rotate)| (*crop, *rotate));
                                photo_actions::context_menu(&response, item, self.context, self.generation, full, favorite, capabilities, &mut self.photo_actions);
                                let key = GlowKey {
                                    path: item.path.clone(),
                                    occurrence: if self.playback_grid || prepared {
                                        item.index as i64 - self.virtual_origin as i64
                                    } else {
                                        item.index as i64
                                    },
                                    full,
                                };
                                if response.hovered() && ui.clip_rect().intersects(rect) {
                                    hover_candidate = Some((key.clone(), rect));
                                }
                                if self.selection == Some(item.index) {
                                    selected_rect = Some(rect);
                                    if !full || response.has_focus() {
                                        focus_candidate = Some((key.clone(), rect));
                                    }
                                }
                                visible_glow.push((key, rect));
                                if response.clicked() && !star_clicked && !self.playback_pending {
                                    if full {
                                        self.selection = Some(item.index);
                                    }
                                    chosen = Some(item.clone());
                                }
                                let pixels =
                                    (cell.max_elem() * ctx.pixels_per_point()).ceil() as u32;
                                batch.push((item.path.clone(), pixels.clamp(1, 512)));
                            }
                            self.removal_motion.paint_ghosts(ui);
                            // Keep a small neighborhood warm after the visible strip. The
                            // page is already in memory; this never scans the filesystem.
                            if !full {
                                let pixels =
                                    (cell.max_elem() * ctx.pixels_per_point()).ceil() as u32;
                                let mut nearby: Vec<_> = page
                                    .items
                                    .iter()
                                    .filter(|item| {
                                        !self.tombstones.contains(&item.path)
                                            && (item.index < first || item.index >= last)
                                            && item.index >= first.saturating_sub(16)
                                            && item.index < last.saturating_add(16)
                                    })
                                    .collect();
                                nearby.sort_by_key(|item| {
                                    if item.index >= last {
                                        (item.index - last, 0)
                                    } else {
                                        (first - item.index - 1, 1)
                                    }
                                });
                                for item in nearby {
                                    if batch.len() >= MAX_VISIBLE_THUMBNAILS {
                                        break;
                                    }
                                    if !batch.iter().any(|(path, _)| path == &item.path) {
                                        batch.push((item.path.clone(), pixels.clamp(1, 512)));
                                    }
                                }
                            }
                            for slot in &mut self.glow.slots {
                                if let Some((_, rect)) =
                                    visible_glow.iter().find(|(key, _)| *key == slot.key)
                                {
                                    slot.rect = *rect;
                                }
                            }
                            self.glow.slots.retain(|slot| {
                                visible_glow.iter().any(|(key, _)| *key == slot.key)
                            });
                            let candidate = if full {
                                glow_candidate(self.glow.keyboard, hover_candidate, focus_candidate)
                            } else {
                                focus_candidate
                            };
                            let selected_glow_key = candidate.as_ref().map(|(key, _)| key.clone());
                            let moving_pointer = if !full || self.glow.keyboard {
                                None
                            } else if pointer_inside {
                                pointer
                            } else {
                                None
                            };
                            let now = ctx.input(|i| i.time);
                            let dt = ctx.input(|i| i.stable_dt).clamp(0.0, 0.05);
                            #[cfg(test)]
                            if full {
                                ctx.data_mut(|d| {
                                    d.insert_temp(egui::Id::unique("gallery-selected-test-rect"), selected_rect);
                                });
                            }
                            let frame_settled = selected_rect.is_some_and(|target| {
                                follow_card || self.selection_frame.is_none_or(|frame| {
                                    let frame = self
                                        .selection_content_origin
                                        .filter(|(was_full, _)| *was_full == full)
                                        .map_or(frame, |(_, origin)| {
                                            frame_in_content_position(frame, origin, all.min)
                                        });
                                    frame.min.distance_sq(target.min) < 0.25
                                        && frame.max.distance_sq(target.max) < 0.25
                                })
                            });
                            if self.glow.advance_when_settled(
                                candidate,
                                moving_pointer,
                                now,
                                dt,
                                reduce_motion,
                                frame_settled,
                            ) {
                                ctx.request_repaint_after(std::time::Duration::from_millis(16));
                            }
                            if let Some(target) = selected_rect
                                && (!full
                                    || (self.item_focused || self.grid_focus_intent)
                                        && grid_focus_matches(
                                            ctx.memory(|memory| memory.focused()),
                                            self.grid_focus_id,
                                            self.pending_focus_origin,
                                            self.focus_selection,
                                        ))
                            {
                                let dt = ctx.input(|i| i.stable_dt).clamp(0.0, 0.05);
                                let old =
                                    match (self.selection_frame, self.selection_content_origin) {
                                        (Some(frame), Some((was_full, origin)))
                                            if was_full == full =>
                                        {
                                            frame_in_content_position(frame, origin, all.min)
                                        }
                                        _ => target,
                                    };
                                self.selection_content_origin = Some((full, all.min));
                                let (min_x, vx1) = spring_step(
                                    old.min.x,
                                    self.selection_velocity[0].x,
                                    target.min.x,
                                    dt,
                                    follow_card,
                                );
                                let (min_y, vy1) = spring_step(
                                    old.min.y,
                                    self.selection_velocity[0].y,
                                    target.min.y,
                                    dt,
                                    follow_card,
                                );
                                let (max_x, vx2) = spring_step(
                                    old.max.x,
                                    self.selection_velocity[1].x,
                                    target.max.x,
                                    dt,
                                    follow_card,
                                );
                                let (max_y, vy2) = spring_step(
                                    old.max.y,
                                    self.selection_velocity[1].y,
                                    target.max.y,
                                    dt,
                                    follow_card,
                                );
                                self.selection_velocity =
                                    [egui::vec2(vx1, vy1), egui::vec2(vx2, vy2)];
                                let frame = egui::Rect::from_min_max(
                                    egui::pos2(min_x, min_y),
                                    egui::pos2(max_x, max_y),
                                );
                                if frame != target
                                    || self.selection_velocity != [egui::Vec2::ZERO; 2]
                                {
                                    ctx.request_repaint_after(std::time::Duration::from_millis(16));
                                }
                                self.selection_frame = Some(frame);
                                if !full
                                    && let Some(key) = &selected_glow_key
                                    && let Some(slot) =
                                        self.glow.slots.iter_mut().find(|slot| &slot.key == key)
                                {
                                    slot.rect = frame;
                                }
                                ui.painter().rect_stroke(
                                    frame,
                                    10.0,
                                    egui::Stroke::new(1.5, egui::Color32::WHITE),
                                    egui::StrokeKind::Inside,
                                );
                            } else {
                                self.selection_frame = None;
                                self.selection_content_origin = None;
                                self.selection_velocity = [egui::Vec2::ZERO; 2];
                            }
                            let shapes = self
                                .glow
                                .slots
                                .iter()
                                .map(|slot| card_glow(slot.rect, slot.alpha, !full))
                                .collect();
                            ui.painter().set(glow_slot, egui::Shape::Vec(shapes));
                        });
                    if full {
                        // Anchor to the scroll viewport, not padding inside its
                        // content: that padding scrolls out of view with the cards.
                        drawer_top = output.inner_rect.top();
                        let dragging = ctx.input(|input| {
                            input.pointer.any_down()
                                && input.pointer.delta() != egui::Vec2::ZERO
                                && input.pointer.interact_pos().is_some_and(|point| {
                                    egui::Rect::from_min_max(
                                        output.inner_rect.min,
                                        egui::pos2(
                                            original_bounds.right(),
                                            output.inner_rect.bottom(),
                                        ),
                                    )
                                    .contains(point)
                                })
                        });
                        if dragging
                            && (self.grid_offset - output.state.clamped_offset().y).abs() > 0.5
                        {
                            self.manual_grid_scroll = true;
                            self.focus_selection = false;
                            self.pending_focus_origin = None;
                            self.glow.keyboard = false;
                        }
                        self.grid_rect = Some(output.inner_rect);
                        self.grid_offset = output.state.clamped_offset().y;
                        self.grid_scroll_id = Some(output.id);
                    } else {
                        self.strip_offset = output.state.clamped_offset().x;
                        self.strip_id = Some(output.id);
                        let mut hover_rect = output.inner_rect;
                        hover_rect.max.y = hover_rect.max.y.max(ui.min_rect().bottom());
                        self.strip_rect = Some(hover_rect);
                    }
                });
        });
        if !full && let Some(item) = &chosen {
            self.select_current_index(item.index);
        }
        if full
            && folder_mode
            && let Some(tree) = &mut self.folder_tree
        {
            tree.show(
                ctx,
                policy,
                header_folder,
                egui::Rect::from_min_max(
                    egui::pos2(original_bounds.left(), drawer_top),
                    original_bounds.max,
                ),
                reduce_motion,
            );
            if self.tree_focus_pending {
                if tree.visible_width(ctx, original_bounds, reduce_motion) > 0.0
                    && ctx
                        .read_response(crate::folder_tree::FolderTree::keyboard_id())
                        .is_some_and(|response| response.enabled() && response.has_focus())
                {
                    self.tree_focus_pending = false;
                    self.pending_tree_origin = None;
                } else {
                    ctx.request_repaint();
                }
            }
        }
        if folder_mode {
            ctx.move_to_top(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique("folder-edge"),
            ));
        }
        self.fetch(ctx, policy, viewport.0, viewport.1, current);
        let changed = self.set_thumb_batch(batch);
        self.poll_thumbnails(ctx);
        if self.retry_deferred_thumbnails() || changed {
            let missing = self.missing_thumbnails();
            self.thumbnails
                .get_or_insert_with(|| crate::thumbnails::Worker::new(ctx.clone(), policy.clone()))
                .request(self.generation, missing);
        }
        (chosen, context_change)
    }
}

fn paint_failed_thumbnail(ui: &egui::Ui, card: egui::Rect, path: &std::path::Path) {
    let painter = ui.painter().with_clip_rect(card);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let color = egui::Color32::from_gray(215);
    let max_width = (card.width() - 12.0).max(1.0);
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    if let Some(plugin) = crate::codec_plugins::missing_for(path) {
        let single_line = |text, color| {
            let mut job = egui::text::LayoutJob::simple(text, font.clone(), color, max_width);
            job.wrap.max_rows = 1;
            painter.layout_job(job)
        };
        let label = single_line(tr("codec-grid-missing").to_owned(), color);
        let name = single_line(plugin.name.to_owned(), egui::Color32::WHITE);
        let gap = 2.0;
        let y = card.center().y - (label.size().y + name.size().y + gap) * 0.5;
        let label_pos = egui::pos2(card.center().x - label.size().x * 0.5, y);
        let name_pos = egui::pos2(
            card.center().x - name.size().x * 0.5,
            y + label.size().y + gap,
        );
        painter.galley(label_pos, label, color);
        // The default proportional font has no bold face. Thicken only this
        // short title while keeping the same font and matching the theme scale.
        let offset = egui::vec2(0.35, 0.0);
        painter.galley(name_pos - offset, name.clone(), egui::Color32::WHITE);
        painter.galley(name_pos + offset, name, egui::Color32::WHITE);
        return;
    }
    let label = painter.layout(
        tr("thumbnail-unavailable").to_owned(),
        font,
        color,
        max_width,
    );
    painter.galley(card.center() - label.size() * 0.5, label, color);
}

fn frame_in_content_position(
    frame: egui::Rect,
    previous_origin: egui::Pos2,
    origin: egui::Pos2,
) -> egui::Rect {
    frame.translate(origin - previous_origin)
}

// Crop in texture coordinates so cached pixels and source files remain unchanged.
pub(crate) fn thumbnail_geometry(
    rect: egui::Rect,
    size: egui::Vec2,
    fill: bool,
) -> (egui::Rect, egui::Rect) {
    let full_uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
    if !fill {
        let scale = (rect.width() / size.x).min(rect.height() / size.y);
        return (
            egui::Rect::from_center_size(rect.center(), size * scale),
            full_uv,
        );
    }
    let scale = (rect.width() / size.x).max(rect.height() / size.y);
    let visible = rect.size() / (size * scale);
    let left = (1.0 - visible.x) / 2.0;
    let top = if size.y > size.x {
        0.0
    } else {
        (1.0 - visible.y) / 2.0
    };
    (
        rect,
        egui::Rect::from_min_size(egui::pos2(left, top), visible),
    )
}

fn grid_open_alpha(elapsed: std::time::Duration, reduce_motion: bool) -> f32 {
    if reduce_motion {
        1.0
    } else {
        (elapsed.as_secs_f32() / 0.22).clamp(0.0, 1.0)
    }
}

fn spring_step(
    position: f32,
    velocity: f32,
    target: f32,
    dt: f32,
    reduce_motion: bool,
) -> (f32, f32) {
    if reduce_motion {
        return (target, 0.0);
    }
    let dt = dt.clamp(0.0, 0.05);
    let displacement = position - target;
    let term = velocity + 24.0 * displacement;
    let decay = (-24.0 * dt).exp();
    let next = target + (displacement + term * dt) * decay;
    let velocity = (velocity - 24.0 * term * dt) * decay;
    if (next - target).abs() < 0.1 && velocity.abs() < 1.0 {
        (target, 0.0)
    } else {
        (next, velocity)
    }
}

fn thumbnail_alpha(elapsed: std::time::Duration, reduce_motion: bool) -> f32 {
    if reduce_motion {
        1.0
    } else {
        (elapsed.as_secs_f32() / 0.20).clamp(0.0, 1.0)
    }
}

fn playback_preview_shift(
    page: &Page,
    snapshot: &crate::slideshow::PlaybackPreview,
    selection: Option<u64>,
) -> Option<i64> {
    let current = snapshot.current_index;
    let selected = &snapshot.photos[current];
    let same_photo = |a: &crate::slideshow::PreviewPhoto, b: &crate::slideshow::PreviewPhoto| {
        a.path == b.path && a.root == b.root && a.position == b.position
    };
    let reference = selection.or(page.current).unwrap_or(0);
    page.items
        .iter()
        .filter(|item| {
            item.playback
                .as_ref()
                .is_some_and(|pick| same_photo(&pick.target, selected))
        })
        .min_by_key(|item| item.index.abs_diff(reference))
        .map(|item| (item.index, current))
        .or_else(|| {
            // A new plan may not contain the old selection at the same
            // occurrence. Align it to another photo shared by both windows.
            page.items
                .iter()
                .filter_map(|item| {
                    let old = &item.playback.as_ref()?.target;
                    let expected = current as i64 + item.index as i64 - reference as i64;
                    let (index, _) = snapshot
                        .photos
                        .iter()
                        .enumerate()
                        .filter(|(_, photo)| same_photo(old, photo))
                        .min_by_key(|(index, _)| (*index as i64).abs_diff(expected))?;
                    Some((item.index, index))
                })
                .min_by_key(|(old, _)| old.abs_diff(reference))
        })
        .map(|(old, new)| new as i64 - old as i64)
}

// Recenter two seconds after leaving, unless the pointer returns first.
fn strip_leave_recenter(
    was_hovered: &mut bool,
    deadline: &mut Option<std::time::Instant>,
    hovered: bool,
    now: std::time::Instant,
) -> (bool, Option<std::time::Duration>) {
    if hovered {
        *deadline = None;
    } else if *was_hovered {
        *deadline = Some(now + std::time::Duration::from_secs(2));
    }
    *was_hovered = hovered;
    match *deadline {
        Some(end) if now >= end => {
            *deadline = None;
            (true, None)
        }
        Some(end) => (false, Some(end.duration_since(now))),
        None => (false, None),
    }
}

// Discard stale kinetic and animated targets only when applying our own offset.
fn reset_strip_motion(ctx: &egui::Context, id: Option<egui::Id>) {
    if let Some(id) = id {
        egui::scroll_area::State::default().store(ctx, id);
    }
}

// Keep the target inside the actual content extent before passing it to egui.
#[allow(clippy::too_many_arguments)] // Explicit geometry keeps this policy independent of GUI state.
fn strip_target(
    offset: f32,
    selected: Option<u64>,
    total: u64,
    step: f32,
    cell: f32,
    viewport: f32,
    hovered: bool,
    reposition: bool,
) -> f32 {
    let max = (total as f32 * step - viewport).max(0.0);
    let offset = offset.clamp(0.0, max);
    let Some(index) = selected.filter(|_| total > 0) else {
        return offset;
    };
    let left = index.min(total - 1) as f32 * step;
    if hovered && reposition {
        // A narrow strip still needs room to click the cards around the
        // center without either edge starting to scroll the list.
        let margin = (3.0 * step).min(((viewport - 3.0 * step) * 0.5).max(0.0));
        let desired = if left < offset + margin {
            left - margin
        } else if left + cell > offset + viewport - margin {
            left + cell + margin - viewport
        } else {
            offset
        };
        desired.clamp(0.0, max)
    } else if reposition {
        (left + cell / 2.0 - viewport / 2.0).clamp(0.0, max)
    } else {
        offset
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepared_grid_requests_the_planned_photo_first_and_retries_partial_pages() {
        let ctx = egui::Context::default();
        let policy = Arc::new(unlocked());
        let (tx, requests) = mpsc::channel();
        let (replies, rx) = mpsc::channel();
        let mut state = State {
            context: Context::Slideshow,
            expanded: true,
            worker: Some(Worker {
                tx,
                rx,
                cancel: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            }),
            ..Default::default()
        };
        state.set_source(Source::Prepared(vec![], true));
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0));
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(bounds),
                ..Default::default()
            },
            |ui| {
                state.show(ui.ctx(), &policy, None, true, false, bounds, false);
            },
        );
        output.textures_delta.clear();
        let Work::Page(request) = requests.try_recv().unwrap() else {
            panic!("expected first page request")
        };
        assert_eq!(request.start, 0);
        assert_eq!(request.origin, 0);
        assert!(
            requests.try_recv().is_err(),
            "initial request was replaced before a reply"
        );
        replies
            .send(Reply {
                generation: request.generation,
                revision: request.revision,
                prepared_pending: true,
                result: Ok(Page {
                    groups: None,
                    generation: request.generation,
                    start: request.start,
                    total: PAGE_SIZE * 2,
                    current: Some(0),
                    items: vec![],
                    unavailable: 0,
                }),
            })
            .unwrap();
        state.poll(&ctx, &policy);
        assert!(
            state.requested.is_none(),
            "a partial page must not block another request"
        );
    }

    #[test]
    fn loading_grid_keeps_header_and_shows_recursive_progress() {
        let ctx = egui::Context::default();
        let policy = Arc::new(unlocked());
        let mut state = State {
            expanded: true,
            context: Context::Folder,
            folder_recursive: true,
            folder_root: Some(PathBuf::from("demo")),
            ..Default::default()
        };
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique("gallery-scan-progress"), 1234_u64));
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique("gallery-reading-exif"), true));
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0));
        for _ in 0..2 {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                |ui| {
                    state.show(ui.ctx(), &policy, None, true, false, bounds, false);
                },
            );
            out.textures_delta.clear();
        }
        let (header, search, message) = ctx.data(|d| {
            (
                d.get_temp::<egui::Rect>(egui::Id::unique("gallery-header-test-rect")),
                d.get_temp::<egui::Rect>(egui::Id::unique("gallery-search-test-rect"))
                    .or_else(|| {
                        d.get_temp::<egui::Rect>(egui::Id::unique("gallery-search-icon-test-rect"))
                    }),
                d.get_temp::<String>(egui::Id::unique("gallery-loading-test")),
            )
        });
        assert!(
            header.is_some() && search.is_some(),
            "loading view keeps the gallery header available"
        );
        let message = message.unwrap();
        assert!(
            message.contains("Načítání podsložek (čtení EXIF)")
                && message.contains(&crate::number_format::integer(1234))
        );
        assert!(state.source.is_none() && state.page.is_none());
    }

    #[test]
    fn grouped_page_keys_move_at_least_one_row_in_short_viewport() {
        let paths: Vec<_> = [
            "root/a/1.png",
            "root/a/2.png",
            "root/b/3.png",
            "root/b/4.png",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect();
        let groups = Arc::new(
            group_layout::GroupIndex::build(
                paths.iter(),
                std::path::Path::new("root"),
                |_| true,
                || false,
            )
            .unwrap(),
        );
        let ctx = egui::Context::default();
        let mut state = State {
            expanded: true,
            columns: 2,
            grid_step: egui::vec2(100.0, 100.0),
            grid_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(200.0, 5.0),
            )),
            selection: Some(0),
            item_focused: true,
            grid_focus_intent: true,
            group_layout: Some(Arc::new(group_layout::GroupLayout::new(groups, 2))),
            page: Some(Page {
                groups: None,
                generation: 0,
                start: 0,
                total: 4,
                current: None,
                items: vec![],
                unavailable: 0,
            }),
            ..Default::default()
        };
        let run = |state: &mut State, key| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |ui| {
                    state.key_with_shortcuts(ui.ctx(), &crate::shortcuts::Overrides::default());
                },
            );
            output.textures_delta.clear();
        };
        run(&mut state, egui::Key::PageDown);
        assert_eq!(state.selection, Some(2));
        state.manual_grid_scroll = false;
        run(&mut state, egui::Key::PageUp);
        assert_eq!(state.selection, Some(0));
    }

    #[test]
    fn grouped_worker_pages_keep_real_indices_for_paths_and_filtered_matches() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let sub = root.join("sub");
        let hidden = root.join("protected");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&hidden).unwrap();
        let paths = Arc::new(vec![
            root.join("a.png"),
            sub.join("b.png"),
            sub.join("c.png"),
            hidden.join("d.png"),
        ]);
        for path in paths.iter() {
            image::RgbaImage::from_pixel(2, 2, image::Rgba([20, 40, 60, 255]))
                .save(path)
                .unwrap();
        }
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 1,
            folders: vec![hidden.clone()],
            unlocked: false,
        }));
        let worker = Worker::new(egui::Context::default(), policy.clone());
        let run = |source, generation| {
            worker
                .tx
                .send(Work::Page(Request {
                    group_root: Some(root.clone()),
                    revision: generation,
                    generation,
                    start: 0,
                    pages: 1,
                    origin: 0,
                    source,
                    current: None,
                }))
                .unwrap();
            worker
                .rx
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap()
                .result
                .unwrap()
        };
        let page = run(Source::Paths(paths.clone()), 1);
        assert_eq!(
            page.items.iter().map(|item| item.index).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        let groups = page.groups.as_ref().unwrap();
        assert_eq!(
            groups
                .groups
                .iter()
                .map(|g| (g.start, g.end))
                .collect::<Vec<_>>(),
            vec![(0, 1), (1, 3), (3, 4)]
        );
        assert!(groups.groups[0].header.is_none());
        assert_eq!(groups.groups[1].header.as_ref(), Some(&sub));
        assert!(groups.groups[2].header.is_none());
        let filtered = run(
            Source::FolderMatches {
                paths,
                positions: Arc::new(vec![1, 3]),
            },
            2,
        );
        assert_eq!(
            filtered
                .items
                .iter()
                .map(|item| item.index)
                .collect::<Vec<_>>(),
            vec![0]
        );
        let groups = filtered.groups.as_ref().unwrap();
        assert_eq!(groups.groups.len(), 2);
        assert_eq!(groups.groups[0].header.as_ref(), Some(&sub));
        assert!(groups.groups[1].header.is_none());
        let mut state = State {
            context: Context::Folder,
            folder_recursive: false,
            folder_root: Some(root),
            sort_options: (crate::library::Sort::Path, false),
            ..Default::default()
        };
        let (tx, rx) = mpsc::channel();
        let (_reply, replies) = mpsc::channel();
        state.worker = Some(Worker {
            tx,
            rx: replies,
            cancel: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        });
        state.source = Some(Source::Paths(Arc::new(vec![])));
        state.fetch(&egui::Context::default(), &policy, 0, 1, None);
        let Work::Page(request) = rx.try_recv().unwrap() else {
            panic!("page request")
        };
        assert!(request.group_root.is_none());
        state.folder_recursive = true;
        state.sort_options.0 = crate::library::Sort::Name;
        state.requested = None;
        state.fetch(&egui::Context::default(), &policy, 0, 1, None);
        let Work::Page(request) = rx.try_recv().unwrap() else {
            panic!("page request")
        };
        assert!(request.group_root.is_none());
    }

    #[test]
    fn gallery_up_from_each_first_row_item_focuses_header() {
        let paths: Vec<_> = (0..6)
            .map(|i| PathBuf::from(format!("root/sub/{i}.jpg")))
            .collect();
        for grouped in [false, true] {
            for index in 0..3 {
                let index_data = Arc::new(
                    group_layout::GroupIndex::build(
                        paths.iter(),
                        std::path::Path::new("root"),
                        |_| true,
                        || false,
                    )
                    .unwrap(),
                );
                let ctx = egui::Context::default();
                let mut state = State {
                    expanded: true,
                    columns: 3,
                    selection: Some(index),
                    item_focused: true,
                    grid_focus_intent: true,
                    group_layout: grouped
                        .then(|| Arc::new(group_layout::GroupLayout::new(index_data, 3))),
                    page: Some(Page {
                        groups: None,
                        generation: 0,
                        start: 0,
                        total: 6,
                        current: None,
                        items: vec![],
                        unavailable: 0,
                    }),
                    ..Default::default()
                };
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        events: vec![egui::Event::Key {
                            key: egui::Key::ArrowUp,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        }],
                        ..Default::default()
                    },
                    |ui| {
                        state.key_with_shortcuts(ui.ctx(), &crate::shortcuts::Overrides::default());
                    },
                );
                output.textures_delta.clear();
                assert!(
                    state.toolbar_focus,
                    "first-row index {index} should leave grid (grouped={grouped})"
                );
                assert_eq!(state.selection, Some(index));
                assert!(!state.grid_focus_intent);
            }
        }
    }

    #[test]
    fn opening_focus_survives_disabled_fade_frames_after_async_page() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Arc::new(
            (0..4)
                .map(|n| dir.path().join(format!("{n}.jpg")))
                .collect::<Vec<_>>(),
        );
        let ctx = egui::Context::default();
        let policy = Arc::new(unlocked());
        let mut state = State {
            expanded: true,
            ..Default::default()
        };
        state.set_source(Source::Paths(paths.clone()));
        state.reopen_current(Some(&paths[1]));
        state.fetch(&ctx, &policy, 0, 1, Some(paths[1].clone()));
        let reply = state
            .worker
            .as_ref()
            .unwrap()
            .rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("real page worker reply");
        let (tx, rx) = mpsc::channel();
        state.worker.as_mut().unwrap().rx = rx;
        tx.send(reply).unwrap();
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let time = std::cell::Cell::new(0.0);
        let frame = |state: &mut State| {
            time.set(time.get() + 0.1);
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    time: Some(time.get()),
                    ..Default::default()
                },
                |ui| {
                    state.show(
                        ui.ctx(),
                        &policy,
                        Some(paths[1].clone()),
                        false,
                        false,
                        bounds,
                        false,
                    );
                },
            );
            output.textures_delta.clear();
        };
        state.was_expanded = true;
        state.grid_opened = Some(std::time::Instant::now() + std::time::Duration::from_secs(60));
        frame(&mut state);
        assert!(state.focus_selection && !state.has_item_focus());
        frame(&mut state);
        assert!(state.focus_selection && !state.has_item_focus());
        state.grid_opened = Some(std::time::Instant::now() - std::time::Duration::from_secs(1));
        for _ in 0..6 {
            frame(&mut state);
        }
        assert_eq!(state.selection, Some(1));
        assert!(
            state.has_item_focus(),
            "selected thumbnail must acquire focus after fade"
        );
        assert!(
            state
                .glow
                .slots
                .iter()
                .any(|slot| slot.key.path == paths[1] && slot.alpha > 0.0)
        );
    }

    #[test]
    fn pending_grid_entry_yields_to_tab_tree_and_closing_before_delayed_page() {
        for destination in ["header", "tree", "closed"] {
            let dir = tempfile::tempdir().unwrap();
            let paths = Arc::new(
                (0..4)
                    .map(|n| dir.path().join(format!("{n}.jpg")))
                    .collect::<Vec<_>>(),
            );
            let ctx = egui::Context::default();
            let policy = Arc::new(unlocked());
            let mut state = State {
                expanded: true,
                ..Default::default()
            };
            state.set_source(Source::Paths(paths.clone()));
            state.set_folder_options(Some(dir.path().to_path_buf()), false);
            state.reopen_current(Some(&paths[1]));
            state.fetch(&ctx, &policy, 0, 1, Some(paths[1].clone()));
            let reply = state
                .worker
                .as_ref()
                .unwrap()
                .rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            let (tx, rx) = mpsc::channel();
            state.worker.as_mut().unwrap().rx = rx;
            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
            let mut header = None;
            let tree_request = std::cell::Cell::new(false);
            let clock = std::cell::Cell::new(0.0);
            let frame = |state: &mut State, event: bool, header: &mut Option<egui::Id>| {
                let events = if event {
                    vec![egui::Event::Key {
                        key: egui::Key::Tab,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }]
                } else {
                    vec![]
                };
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        time: Some(clock.get()),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        if tree_request.replace(false) {
                            state.toggle_folder_tree(ui.ctx(), &policy);
                            state.request_tree_focus(ui.ctx());
                        }
                        let toolbar_focused =
                            header.is_some_and(|id| ui.ctx().memory(|m| m.has_focus(id)));
                        state.route_region_tab(ui.ctx(), toolbar_focused);
                        let button = ui.button("Header");
                        *header = Some(button.id);
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(
                                egui::Id::unique("header-keyboard-buttons"),
                                vec![button.id],
                            )
                        });
                        if state.take_toolbar_focus() {
                            button.request_focus();
                        }
                        state.show(
                            ui.ctx(),
                            &policy,
                            Some(paths[1].clone()),
                            destination != "tree",
                            false,
                            bounds,
                            false,
                        );
                    },
                );
                out.textures_delta.clear();
            };
            frame(&mut state, false, &mut header);
            match destination {
                "header" => frame(&mut state, true, &mut header),
                "tree" => {
                    tree_request.set(true);
                    frame(&mut state, false, &mut header);
                    assert!(
                        state.tree_focus_pending,
                        "unrendered tree focus must remain pending"
                    );
                    clock.set(0.5);
                }
                _ => {
                    state.expanded = false;
                    ctx.memory_mut(|memory| memory.request_focus(header.unwrap()));
                }
            }
            tx.send(reply).unwrap();
            for _ in 0..3 {
                frame(&mut state, false, &mut header);
            }
            match destination {
                "header" | "closed" => assert!(
                    ctx.memory(|m| m.has_focus(header.unwrap())),
                    "{destination} lost focus"
                ),
                _ => assert!(
                    state.has_tree_focus(&ctx),
                    "tree lost focus: focused={:?} intent={} pending={} open={}",
                    ctx.memory(|m| m.focused()),
                    state.grid_focus_intent,
                    state.focus_selection,
                    state.has_open_folder_tree()
                ),
            }
            assert!(
                !state.has_item_focus(),
                "delayed page stole focus for {destination}"
            );
        }
    }

    #[test]
    fn unfavorite_removes_source_item_and_preserves_other_selection_and_viewport() {
        let paths: Vec<_> = ["a.jpg", "b.jpg", "c.jpg"]
            .into_iter()
            .map(PathBuf::from)
            .collect();
        let mut state = State {
            context: Context::Favorites,
            expanded: true,
            item_focused: true,
            selection: Some(2),
            grid_offset: 123.0,
            source: Some(Source::Favorites(Arc::new(paths.clone()))),
            page: Some(Page {
                groups: None,
                generation: 0,
                start: 0,
                total: 3,
                current: Some(2),
                unavailable: 0,
                items: paths
                    .iter()
                    .enumerate()
                    .map(|(i, path)| Item {
                        index: i as u64,
                        path: path.clone(),
                        root: None,
                        source_position: i as u64,
                        playback: None,
                    })
                    .collect(),
            }),
            ..Default::default()
        };
        assert!(state.remove_favorite_from_source(&paths[0]));
        assert_eq!(state.favorites_snapshot().unwrap(), paths[1..]);
        assert_eq!(state.selection, Some(1));
        assert_eq!(state.selected_path(), Some(paths[2].as_path()));
        assert_eq!(state.grid_offset, 123.0);
        assert!(state.item_focused);
        assert!(!state.tombstones.contains(&paths[0]));
    }

    #[test]
    fn clicking_hover_star_emits_favorite_without_opening_or_changing_selection() {
        let ctx = egui::Context::default();
        let policy = Arc::new(unlocked());
        let paths = Arc::new(vec![PathBuf::from("0.jpg"), PathBuf::from("1.jpg")]);
        let (tx, _commands) = mpsc::channel();
        let (_send, rx) = mpsc::channel();
        let mut state = State {
            expanded: true,
            source: Some(Source::Paths(paths.clone())),
            selection: Some(0),
            worker: Some(Worker {
                tx,
                rx,
                cancel: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            }),
            page: Some(Page {
                groups: None,
                generation: 0,
                start: 0,
                total: 2,
                current: Some(0),
                unavailable: 0,
                items: paths
                    .iter()
                    .enumerate()
                    .map(|(index, path)| Item {
                        index: index as u64,
                        path: path.clone(),
                        root: None,
                        source_position: index as u64,
                        playback: None,
                    })
                    .collect(),
            }),
            ..Default::default()
        };
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let opaque_disk = std::cell::Cell::new(false);
        let yellow_star = std::cell::Cell::new(false);
        let frame = |state: &mut State, events| {
            let mut chosen = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events,
                    ..Default::default()
                },
                |ui| {
                    chosen = state
                        .show(ui.ctx(), &policy, None, true, false, bounds, false)
                        .0;
                },
            );
            opaque_disk.set(output.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Circle(circle) if circle.radius == 13.0 && circle.fill == egui::Color32::BLACK)));
            yellow_star.set(output.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Mesh(mesh) if mesh.vertices.iter().any(|v| v.color == egui::Color32::from_rgb(255, 211, 45)))));
            output.textures_delta.clear();
            chosen
        };
        state.request_grid_focus();
        frame(&mut state, vec![]);
        frame(&mut state, vec![]);
        let original_focus = ctx
            .memory(|memory| memory.focused())
            .expect("original card must have keyboard focus");
        assert_eq!(state.selection, Some(0));
        let star = ctx
            .data(|d| {
                d.get_temp::<egui::Rect>(egui::Id::unique(("gallery-star-test-rect", 1u64, true)))
            })
            .unwrap();
        let pos = star.center();
        frame(&mut state, vec![egui::Event::PointerMoved(pos)]);
        assert!(
            !opaque_disk.get(),
            "favorite uses an outlined star, never a surrounding disk"
        );
        let event = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut state, vec![event(true)]);
        let chosen = frame(&mut state, vec![event(false)]);
        assert!(chosen.is_none());
        assert_eq!(state.selection, Some(0));
        let action = state.take_photo_action().unwrap();
        assert_eq!(action.item.path, PathBuf::from("1.jpg"));
        assert_eq!(action.kind, photo_actions::ActionKind::Favorite);
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(original_focus));
        assert!(state.owns_grid_input(&ctx));
        // Keep the pointer exactly where it was while applying both toggle states.
        state.set_favorites(Arc::new([PathBuf::from("1.jpg")].into_iter().collect()));
        frame(&mut state, vec![]);
        assert!(
            yellow_star.get(),
            "favorite must turn yellow without moving the pointer"
        );
        state.set_favorites(Arc::new(Default::default()));
        frame(&mut state, vec![]);
        assert!(
            !yellow_star.get(),
            "unfavorite must turn white while still hovered"
        );

        let press_key = |state: &mut State, key| {
            let events = [true, false]
                .into_iter()
                .map(|pressed| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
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
                    state.key_with_shortcuts(ui.ctx(), &Default::default());
                    state.show(ui.ctx(), &policy, None, true, false, bounds, false);
                },
            );
            output.textures_delta.clear();
        };
        press_key(&mut state, egui::Key::F);
        let action = state
            .take_photo_action()
            .expect("F must target the focused card");
        assert_eq!(action.kind, photo_actions::ActionKind::Favorite);
        assert_eq!(action.item.path, PathBuf::from("0.jpg"));
        press_key(&mut state, egui::Key::ArrowRight);
        assert_eq!(
            state.selection,
            Some(1),
            "Right must still navigate from the original card"
        );
    }

    #[test]
    fn photo_shortcuts_target_grid_selection_and_do_not_use_detail_selection() {
        let ctx = egui::Context::default();
        let mut state = State {
            expanded: true,
            item_focused: true,
            selection: Some(1),
            detail_selection: Some(0),
            generation: 42,
            page: Some(Page {
                groups: None,
                generation: 42,
                start: 0,
                total: 2,
                current: Some(0),
                unavailable: 0,
                items: (0..2)
                    .map(|index| Item {
                        index,
                        path: PathBuf::from(format!("{index}.jpg")),
                        root: None,
                        source_position: index,
                        playback: None,
                    })
                    .collect(),
            }),
            ..Default::default()
        };
        use photo_actions::ActionKind as Kind;
        for (key, modifiers, kind) in [
            (egui::Key::F, egui::Modifiers::NONE, Kind::Favorite),
            (egui::Key::Delete, egui::Modifiers::NONE, Kind::Delete),
            (egui::Key::F2, egui::Modifiers::NONE, Kind::Rename),
            (egui::Key::M, egui::Modifiers::NONE, Kind::Move),
            (egui::Key::R, egui::Modifiers::NONE, Kind::RotateClockwise),
            (
                egui::Key::R,
                egui::Modifiers::SHIFT,
                Kind::RotateCounterclockwise,
            ),
            (egui::Key::C, egui::Modifiers::NONE, Kind::Crop),
            (egui::Key::C, egui::Modifiers::CTRL, Kind::Copy),
            (egui::Key::I, egui::Modifiers::NONE, Kind::Info),
        ] {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events: vec![
                        egui::Event::ModifiersChanged(modifiers),
                        if kind == Kind::Copy {
                            egui::Event::Copy
                        } else {
                            egui::Event::Key {
                                key,
                                physical_key: None,
                                pressed: true,
                                repeat: false,
                                modifiers,
                            }
                        },
                        egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed: false,
                            repeat: false,
                            modifiers,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    state.key_with_shortcuts(ui.ctx(), &Default::default());
                },
            );
            output.textures_delta.clear();
            let action = state
                .take_photo_action()
                .expect("shortcut should emit a target");
            assert_eq!(action.item.path, PathBuf::from("1.jpg"));
            assert_eq!(action.kind, kind);
            assert_eq!(action.generation, 42);
            assert_eq!(state.selection, Some(1));
        }
    }

    #[test]
    fn focused_text_edit_does_not_dispatch_grid_shortcuts() {
        let ctx = egui::Context::default();
        let mut state = State {
            expanded: true,
            item_focused: true,
            selection: Some(0),
            page: Some(Page {
                groups: None,
                generation: 0,
                start: 0,
                total: 1,
                current: None,
                unavailable: 0,
                items: vec![Item {
                    index: 0,
                    path: PathBuf::from("photo.jpg"),
                    root: None,
                    source_position: 0,
                    playback: None,
                }],
            }),
            ..Default::default()
        };
        let mut value = String::new();
        let id = egui::Id::unique("gallery-action-search-test");
        let mut out = ctx.run_ui(Default::default(), |ui| {
            ui.add(crate::widgets::text_input(
                egui::TextEdit::singleline(&mut value).id(id),
            ))
            .request_focus();
        });
        out.textures_delta.clear();
        let mut out = ctx.run_ui(
            egui::RawInput {
                events: vec![
                    egui::Event::Copy,
                    egui::Event::Key {
                        key: egui::Key::F,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ui| {
                ui.add(crate::widgets::text_input(
                    egui::TextEdit::singleline(&mut value).id(id),
                ));
                state.key_with_shortcuts(ui.ctx(), &Default::default());
            },
        );
        out.textures_delta.clear();
        assert!(state.take_photo_action().is_none());
    }

    #[test]
    fn gallery_navigation_and_activation_use_configured_shortcuts() {
        use crate::shortcuts::{Action, Binding, Overrides};
        let ctx = egui::Context::default();
        let mut map = Overrides::new();
        map.insert(
            Action::Next,
            vec![Binding {
                key: "N".into(),
                ctrl: true,
                ..Binding::default()
            }],
        );
        map.insert(
            Action::Activate,
            vec![Binding {
                key: "F8".into(),
                ..Binding::default()
            }],
        );
        let mut state = State {
            expanded: true,
            item_focused: true,
            selection: Some(0),
            columns: 3,
            page: Some(Page {
                groups: None,
                generation: 0,
                start: 0,
                total: 3,
                current: Some(0),
                unavailable: 0,
                items: (0..3)
                    .map(|index| Item {
                        index,
                        path: PathBuf::from(format!("{index}.jpg")),
                        root: None,
                        source_position: index,
                        playback: None,
                    })
                    .collect(),
            }),
            ..State::default()
        };
        let mut press = |key, modifiers| {
            let mut chosen = None;
            let mut out = ctx.run_ui(
                egui::RawInput {
                    events: vec![
                        egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers,
                        },
                        egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed: false,
                            repeat: false,
                            modifiers,
                        },
                    ],
                    ..Default::default()
                },
                |ui| chosen = state.key_with_shortcuts(ui.ctx(), &map),
            );
            out.textures_delta.clear();
            (state.selection, chosen.map(|p| p.index))
        };
        assert_eq!(
            press(egui::Key::ArrowRight, egui::Modifiers::NONE),
            (Some(0), None)
        );
        assert_eq!(press(egui::Key::N, egui::Modifiers::CTRL), (Some(1), None));
        assert_eq!(
            press(egui::Key::F8, egui::Modifiers::NONE),
            (Some(1), Some(1))
        );
    }

    #[test]
    fn hidden_folder_drawer_does_not_intercept_other_modes() {
        let ctx = egui::Context::default();
        let mut tree = crate::folder_tree::FolderTree::new(ctx, Arc::new(unlocked()));
        tree.open = true;
        let mut state = State {
            folder_tree: Some(tree),
            expanded: true,
            ..State::default()
        };
        state.context = Context::Folder;
        assert!(state.has_open_folder_tree());
        for context in [Context::Favorites, Context::Slideshow, Context::Playback] {
            state.context = context;
            assert!(!state.has_open_folder_tree());
        }
        state.context = Context::Folder;
        state.expanded = false;
        assert!(!state.has_open_folder_tree());
    }

    #[test]
    fn folder_edge_is_grid_only_and_opens_tree() {
        let ctx = egui::Context::default();
        let policy = Arc::new(unlocked());
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut state = State::default();
        let frame = |state: &mut State, events: Vec<egui::Event>| {
            let mut painted = false;
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events,
                    ..Default::default()
                },
                |ui| {
                    state.show(ui.ctx(), &policy, None, true, false, bounds, false);
                    painted = ui.ctx().graphics_mut(|g| {
                        g.get(egui::LayerId::new(
                            egui::Order::Foreground,
                            egui::Id::unique("folder-edge"),
                        ))
                        .is_some_and(|p| !p.is_empty())
                    });
                },
            );
            out.textures_delta.clear();
            painted
        };
        assert!(!frame(&mut state, vec![]));
        assert!(!state.expanded);
        state.expanded = true;
        assert!(frame(&mut state, vec![]));
        frame(&mut state, vec![]);
        let pos = egui::pos2(5.0, 350.0);
        frame(
            &mut state,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        frame(
            &mut state,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(state.expanded);
        assert!(state.has_open_folder_tree());
        let at = egui::pos2(305.0, 350.0);
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut state, vec![egui::Event::PointerMoved(at)]);
        frame(&mut state, vec![press(at, true)]);
        frame(&mut state, vec![press(at, false)]);
        assert!(
            state.has_open_folder_tree(),
            "clicking an open handle must not close it"
        );
        frame(&mut state, vec![press(at, true)]);
        let end = egui::pos2(385.0, 350.0);
        frame(&mut state, vec![egui::Event::PointerMoved(end)]);
        frame(&mut state, vec![]);
        frame(&mut state, vec![]);
        assert!(
            (state.folder_tree.as_ref().unwrap().width(bounds) - 380.0).abs() < 1.0,
            "the width must not snap back while holding a stationary pointer"
        );
        let end = egui::pos2(425.0, 350.0);
        frame(&mut state, vec![egui::Event::PointerMoved(end)]);
        frame(&mut state, vec![]);
        frame(&mut state, vec![press(end, false)]);
        assert!((state.folder_tree.as_ref().unwrap().width(bounds) - 420.0).abs() < 1.0);
        frame(&mut state, vec![]);
        assert!((state.folder_tree.as_ref().unwrap().width(bounds) - 420.0).abs() < 1.0);
        let at = egui::pos2(425.0, 350.0);
        frame(
            &mut state,
            vec![egui::Event::PointerMoved(at), press(at, true)],
        );
        let end = egui::pos2(5.0, 350.0);
        frame(&mut state, vec![egui::Event::PointerMoved(end)]);
        frame(&mut state, vec![press(end, false)]);
        assert!(
            !state.has_open_folder_tree(),
            "dragging to the edge closes the drawer"
        );
        state.toggle_folder_tree(&ctx, &policy);
        assert!((state.folder_tree.as_ref().unwrap().width(bounds) - 300.0).abs() < 0.1);
        state.context = Context::Favorites;
        assert!(!frame(&mut state, vec![]));
    }
    use rusqlite::{Connection, params};

    #[test]
    fn prepared_signed_pages_extend_both_ways_without_cursor_writes() {
        let dir = tempfile::tempdir().unwrap();
        let mut specs = Vec::new();
        for name in ["a", "b"] {
            let root = dir.path().join(name);
            std::fs::create_dir(&root).unwrap();
            for n in 0..20 {
                std::fs::write(root.join(format!("{n:03}.jpg")), b"fixture").unwrap();
            }
            Catalog::build(
                &root,
                false,
                |_| {},
                &std::sync::atomic::AtomicBool::new(false),
            )
            .unwrap();
            specs.push(crate::settings::SlideshowSource {
                root: root.canonicalize().unwrap(),
                weight: 50,
                ..Default::default()
            });
        }
        let policy = unlocked();
        let mut req = request(Source::Prepared(specs.clone(), true), None, 0, 4);
        req.origin = 128;
        let mut opened = OpenGallery::open(&req, &policy, &|| false).unwrap();
        // A single worker request is deliberately bounded by the planner's
        // foreground budget. Under load it may return a partial page; complete
        // it through the same follow-up requests the virtual gallery uses.
        // This verifies ordering/cursor persistence, not a wall-clock deadline.
        let completed_page = |opened: &mut OpenGallery, req: &Request| {
            let mut page = opened.page(req, &policy).unwrap();
            for _ in 0..512 {
                if page.items.len() == 512 {
                    break;
                }
                let next = opened.page(req, &policy).unwrap();
                assert!(next.items.len() >= page.items.len());
                for old in &page.items {
                    let retained = next
                        .items
                        .iter()
                        .find(|item| item.index == old.index)
                        .expect("partial page must retain known items");
                    assert_eq!(
                        (&retained.path, retained.source_position),
                        (&old.path, old.source_position)
                    );
                }
                page = next;
            }
            assert_eq!(
                page.items.len(),
                512,
                "bounded follow-up requests must complete the page"
            );
            page
        };
        let before = completed_page(&mut opened, &req);
        assert_eq!(before.current, Some(128));
        assert_eq!(before.items.len(), 512);
        let identities: Vec<_> = before
            .items
            .iter()
            .map(|i| (i.index, i.path.clone(), i.source_position))
            .collect();
        req.start = 512;
        let future = completed_page(&mut opened, &req);
        assert_eq!(future.items.len(), 512);
        assert_eq!(future.items.first().unwrap().index, 512);
        req.start = 0;
        let again = completed_page(&mut opened, &req);
        assert_eq!(
            again
                .items
                .iter()
                .map(|i| (i.index, i.path.clone(), i.source_position))
                .collect::<Vec<_>>(),
            identities
        );
        for spec in specs {
            assert_eq!(crate::slideshow::load_cursor(&spec.root), None);
        }
    }

    #[test]
    fn up_reaches_first_row_before_leaving_for_grid_header() {
        let ctx = egui::Context::default();
        let paths: Arc<Vec<PathBuf>> =
            Arc::new((0..50).map(|n| PathBuf::from(format!("{n}.jpg"))).collect());
        let (tx, _rx) = mpsc::channel();
        let (_tx, rx) = mpsc::channel();
        let mut state = State {
            expanded: true,
            source: Some(Source::Paths(paths.clone())),
            selection: Some(1),
            focus_selection: true,
            grid_focus_intent: true,
            worker: Some(Worker {
                tx,
                rx,
                cancel: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            }),
            page: Some(Page {
                groups: None,
                generation: 0,
                start: 0,
                total: 50,
                current: Some(1),
                unavailable: 0,
                items: paths
                    .iter()
                    .enumerate()
                    .map(|(n, p)| Item {
                        index: n as u64,
                        path: p.clone(),
                        root: None,
                        source_position: n as u64,
                        playback: None,
                    })
                    .collect(),
            }),
            ..Default::default()
        };
        let policy = Arc::new(unlocked());
        let mut header_id = egui::Id::NULL;
        let mut frame = |state: &mut State, key: Option<egui::Key>| {
            let events = key
                .map(|key| {
                    vec![egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }]
                })
                .unwrap_or_default();
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1024.0, 768.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    state.key(ui.ctx());
                    let header = ui.put(
                        egui::Rect::from_min_size(egui::pos2(10.0, 0.0), egui::vec2(180.0, 32.0)),
                        egui::Button::new("Toolbar"),
                    );
                    header_id = header.id;
                    if state.take_toolbar_focus() {
                        header.request_focus();
                    }
                    state.show(
                        ui.ctx(),
                        &policy,
                        Some(paths[1].clone()),
                        true,
                        false,
                        egui::Rect::from_min_max(egui::pos2(0.0, 48.0), egui::pos2(1024.0, 768.0)),
                        false,
                    );
                },
            );
            out.textures_delta.clear();
        };
        for _ in 0..4 {
            frame(&mut state, None);
        }
        state.selection = Some(state.columns + 1);
        state.focus_selection = true;
        frame(&mut state, None);
        frame(&mut state, None);
        frame(&mut state, Some(egui::Key::ArrowUp));
        frame(&mut state, None);
        assert_eq!(state.selection, Some(1));
        assert!(state.item_focused, "first Up must retain thumbnail focus");
        frame(&mut state, Some(egui::Key::ArrowUp));
        frame(&mut state, None);
        assert!(state.header_navigation.has_focus(&ctx));
        assert!(!state.item_focused);
        assert!(state.selection_frame.is_none());
        assert_ne!(ctx.memory(|m| m.focused()), Some(header_id));
    }

    #[test]
    fn staged_path_is_removed_from_all_visible_duplicates_and_survives_invalidation() {
        let path = PathBuf::from("deleted.jpg");
        let other = PathBuf::from("next.jpg");
        let mut state = State::default();
        let item = |index, path: PathBuf| Item {
            index,
            path,
            root: None,
            source_position: 0,
            playback: None,
        };
        state.page = Some(Page {
            groups: None,
            generation: 0,
            start: 0,
            total: 3,
            current: Some(0),
            items: vec![
                item(0, path.clone()),
                item(1, other.clone()),
                item(2, path.clone()),
            ],
            unavailable: 0,
        });
        state.stage_deleted(&path);
        assert_eq!(state.page.as_ref().unwrap().items.len(), 1);
        assert_eq!(state.page.as_ref().unwrap().items[0].path, other);
        state.invalidate();
        assert!(state.tombstones.contains(&path));
        state.restore_deleted(&path);
        assert!(!state.tombstones.contains(&path));
    }
    #[test]
    fn grid_zoom_is_bounded_persistent_and_consumes_only_inside_ctrl_wheel() {
        let ctx = egui::Context::default();
        let mut state = State {
            expanded: true,
            grid_rect: Some(egui::Rect::from_min_max(
                egui::pos2(0.0, 100.0),
                egui::pos2(800.0, 600.0),
            )),
            ..Default::default()
        };
        let initial = grid_columns(800.0, state.grid_scale, 0.0);
        state.zoom_grid(100.0);
        assert_eq!(grid_columns(800.0, state.grid_scale, 0.0), initial - 1);
        state.zoom_grid(0.001);
        assert_eq!(grid_columns(800.0, state.grid_scale, 0.0), initial);
        let scale = state.grid_scale;
        state.invalidate();
        assert_eq!(state.grid_scale, scale);
        let wheel = || egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 1.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::CTRL,
        };
        let input = |point| egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            events: vec![egui::Event::PointerMoved(point), wheel()],
            ..Default::default()
        };
        let mut remaining = 0;
        let mut out = ctx.run_ui(input(egui::pos2(50.0, 50.0)), |ui| {
            state.grid_wheel(ui.ctx());
            remaining = ui.input(|i| {
                i.events
                    .iter()
                    .filter(|e| matches!(e, egui::Event::MouseWheel { .. }))
                    .count()
            });
        });
        out.textures_delta.clear();
        assert_eq!(state.grid_scale, scale);
        assert_eq!(remaining, 1);
        let mut out = ctx.run_ui(input(egui::pos2(50.0, 150.0)), |ui| {
            state.grid_wheel(ui.ctx());
            remaining = ui.input(|i| {
                i.events
                    .iter()
                    .filter(|e| matches!(e, egui::Event::MouseWheel { .. }))
                    .count()
            });
            assert_eq!(ui.input(|i| i.smooth_scroll_delta), egui::Vec2::ZERO);
        });
        out.textures_delta.clear();
        assert_eq!(grid_columns(800.0, state.grid_scale, 0.0), initial - 1);
        assert_eq!(remaining, 0);
        assert_eq!(ctx.zoom_factor(), 1.0, "grid wheel must not zoom the UI");
    }

    #[test]
    fn trackpad_zoom_accumulates_small_movements_and_cancels_reverse() {
        let ctx = egui::Context::default();
        let mut state = State {
            expanded: true,
            grid_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 500.0),
            )),
            ..Default::default()
        };
        let initial = grid_columns(800.0, state.grid_scale, 0.0);
        let wheel = |state: &mut State, delta: f32| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    events: vec![
                        egui::Event::PointerMoved(egui::pos2(100.0, 100.0)),
                        egui::Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: egui::vec2(0.0, delta),
                            modifiers: egui::Modifiers::CTRL,
                            phase: egui::TouchPhase::Move,
                            source: egui::MouseWheelSource::Unknown,
                        },
                    ],
                    ..Default::default()
                },
                |ui| state.grid_wheel(ui.ctx()),
            );
            out.textures_delta.clear();
        };
        wheel(&mut state, 40.0);
        wheel(&mut state, -20.0);
        wheel(&mut state, 40.0);
        assert_eq!(grid_columns(800.0, state.grid_scale, 0.0), initial);
        wheel(&mut state, 31.0);
        assert_eq!(grid_columns(800.0, state.grid_scale, 0.0), initial - 1);
        assert!(state.grid_wheel_remainder.abs() < 0.01);
    }

    #[test]
    fn reaching_zoom_limit_keeps_pending_anchor() {
        let mut state = State {
            expanded: true,
            columns: 2,
            grid_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(350.0, 500.0),
            )),
            grid_anchor: Some((3, 72.0)),
            ..Default::default()
        };
        state.zoom_grid(1.2);
        assert_eq!(grid_columns(350.0, state.grid_scale, 0.0), 1);
        state.zoom_grid(1.2);
        assert_eq!(state.grid_anchor, Some((3, 72.0)));
    }

    #[test]
    fn grid_geometry_fills_width_and_zoom_changes_one_column_across_dpi() {
        for dpi in [1.0, 1.25, 1.75, 2.0] {
            for physical_width in [400.0, 1200.0, 3840.0] {
                let width = physical_width / dpi;
                let gutter = 15.0;
                let (columns, cell, step) = grid_geometry(width, 1.0, gutter);
                let left = GRID_HORIZONTAL_PADDING + gutter;
                let right = left + (columns - 1) as f32 * step.x + cell.x;
                assert!((left - (14.0 + gutter)).abs() < 0.01);
                assert!((left - (width - right)).abs() < 0.01);
                assert!((cell.y / cell.x - 140.0 / 155.0).abs() < 0.0001);
                let mut state = State {
                    expanded: true,
                    grid_scale: 1.0,
                    columns,
                    grid_gutter: gutter,
                    grid_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width - gutter, 600.0),
                    )),
                    ..Default::default()
                };
                if columns > 1 {
                    state.zoom_grid(1.2);
                    assert_eq!(grid_columns(width, state.grid_scale, gutter), columns - 1);
                    state.zoom_grid(1.0 / 1.2);
                    assert_eq!(grid_columns(width, state.grid_scale, gutter), columns);
                }
            }
        }
    }

    #[test]
    fn wheel_zoom_keeps_pointed_card_at_same_vertical_position() {
        let ctx = egui::Context::default();
        let policy = Arc::new(unlocked());
        let mut state = State::visual_fixture(&ctx, policy.clone(), PathBuf::from("fixture"));
        state.folder_tree.as_mut().unwrap().open = false;
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 400.0));
        let run = |state: &mut State, events| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events,
                    ..Default::default()
                },
                |ui| {
                    state.show(ui.ctx(), &policy, None, true, false, bounds, false);
                },
            );
            out.textures_delta.clear();
        };
        for _ in 0..3 {
            run(&mut state, vec![]);
        }
        state.grid_anchor = Some((8, 30.0));
        state.center = false;
        run(&mut state, vec![]);
        let viewport = state.grid_rect.unwrap();
        let pointer = viewport.min
            + egui::vec2(
                state.grid_gutter + GRID_HORIZONTAL_PADDING + state.grid_step.x * 1.2,
                80.0,
            );
        let row = ((pointer.y - viewport.top() + state.grid_offset - GRID_PADDING).max(0.0)
            / state.grid_step.y)
            .floor() as u64;
        let col = ((pointer.x - viewport.left() - GRID_HORIZONTAL_PADDING - state.grid_gutter)
            .max(0.0)
            / state.grid_step.x)
            .floor() as u64;
        let index = row * state.columns + col;
        let before = GRID_PADDING + row as f32 * state.grid_step.y - state.grid_offset;
        let previous_columns = state.columns;
        run(
            &mut state,
            vec![
                egui::Event::PointerMoved(pointer),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: egui::vec2(0.0, 1.0),
                    modifiers: egui::Modifiers::CTRL,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                },
            ],
        );
        assert_eq!(state.columns, previous_columns - 1);
        let after =
            GRID_PADDING + (index / state.columns) as f32 * state.grid_step.y - state.grid_offset;
        assert!(
            (before - after).abs() < 1.0,
            "card moved {before} -> {after}"
        );
    }

    #[test]
    fn thumbnail_fill_crops_without_distortion_and_preserves_portrait_top() {
        let rect = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(150.0, 100.0));
        for size in [
            egui::vec2(100.0, 200.0),
            egui::vec2(300.0, 100.0),
            egui::vec2(100.0, 100.0),
        ] {
            let (draw, uv) = thumbnail_geometry(rect, size, true);
            assert_eq!(draw, rect);
            let visible = size * uv.size();
            assert!((visible.x / visible.y - rect.width() / rect.height()).abs() < 0.0001);
            assert!((uv.min.x - (1.0 - uv.max.x)).abs() < 0.0001);
            if size.y > size.x {
                assert_eq!(uv.min.y, 0.0);
            } else {
                assert!((uv.min.y - (1.0 - uv.max.y)).abs() < 0.0001);
            }
        }
        let (draw, uv) = thumbnail_geometry(rect, egui::vec2(100.0, 200.0), false);
        assert_eq!(draw.size(), egui::vec2(50.0, 100.0));
        assert_eq!(
            uv,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0))
        );
    }

    #[test]
    fn thumbnail_fade_is_bounded_and_skipped_for_reduced_motion() {
        assert_eq!(thumbnail_alpha(std::time::Duration::ZERO, false), 0.0);
        assert_eq!(
            thumbnail_alpha(std::time::Duration::from_millis(100), false),
            0.5
        );
        assert_eq!(
            thumbnail_alpha(std::time::Duration::from_secs(1), false),
            1.0
        );
        assert_eq!(thumbnail_alpha(std::time::Duration::ZERO, true), 1.0);
    }

    #[test]
    fn collapsing_grid_restores_current_photo_selection() {
        let current = PathBuf::from("01.jpg");
        let other = PathBuf::from("02.jpg");
        let mut state = State {
            page: Some(Page {
                groups: None,
                generation: 0,
                start: 0,
                total: 2,
                current: Some(0),
                items: vec![
                    Item {
                        index: 0,
                        path: current.clone(),
                        root: None,
                        source_position: 0,
                        playback: None,
                    },
                    Item {
                        index: 1,
                        path: other,
                        root: None,
                        source_position: 1,
                        playback: None,
                    },
                ],
                unavailable: 0,
            }),
            selection: Some(1),
            source: Some(Source::Paths(Arc::new(vec![
                current.clone(),
                PathBuf::from("02.jpg"),
            ]))),
            was_expanded: true,
            expanded: false,
            ..State::default()
        };
        let ctx = egui::Context::default();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            unlocked: true,
            folders: vec![],
        }));
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            state.show(
                ui.ctx(),
                &policy,
                Some(current.clone()),
                true,
                false,
                egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(760.0, 600.0)),
                false,
            );
        });
        output.textures_delta.clear();
        assert_eq!(state.selection, Some(0));
        // If the current item is outside the cached page, its stored absolute index is retained.
        state.page.as_mut().unwrap().items.clear();
        state.page.as_mut().unwrap().current = Some(192);
        state.selection = Some(300);
        state.restore_collapsed_selection(Some(&current));
        assert_eq!(state.selection, Some(192));
    }
    #[test]
    fn selection_spring_accelerates_decelerates_and_keeps_velocity_on_retarget() {
        let (mut position, mut velocity) = (0.0, 0.0);
        let mut speeds = Vec::new();
        for _ in 0..40 {
            (position, velocity) = spring_step(position, velocity, 100.0, 0.01, false);
            assert!((0.0..=100.0).contains(&position));
            speeds.push(velocity.abs());
        }
        assert!(speeds[1] > speeds[0]);
        assert!(speeds[20] < speeds[5]);
        assert!((position - 100.0).abs() < 0.1);
        let (moving, speed) = spring_step(0.0, 0.0, 100.0, 0.01, false);
        let (repositioned, continued) = spring_step(moving, speed, 150.0, 0.0, false);
        assert_eq!((repositioned, continued), (moving, speed));
        let (next, next_speed) = spring_step(moving, speed, 150.0, 0.01, false);
        assert!(next > moving && next_speed > 0.0);
        assert_eq!(spring_step(moving, speed, 150.0, 0.01, true), (150.0, 0.0));
    }

    fn encoded(name: &str) -> Vec<u8> {
        #[cfg(windows)]
        {
            name.encode_utf16().flat_map(u16::to_le_bytes).collect()
        }
        #[cfg(unix)]
        {
            name.as_bytes().to_vec()
        }
    }
    fn synthetic_catalog(root: &std::path::Path, count: u64) {
        std::fs::create_dir_all(root).unwrap();
        let mut conn = Connection::open(crate::catalog::existing_index_path(root)).unwrap();
        conn.execute_batch("PRAGMA application_id=1280721729; PRAGMA user_version=1; CREATE TABLE entries(id INTEGER PRIMARY KEY,path BLOB NOT NULL UNIQUE); CREATE TABLE ordering(position INTEGER PRIMARY KEY,entry_id INTEGER NOT NULL); CREATE INDEX ordering_entry ON ordering(entry_id);").unwrap();
        let tx = conn.transaction().unwrap();
        {
            let mut entry = tx
                .prepare("INSERT INTO entries(id,path) VALUES(?1,?2)")
                .unwrap();
            let mut order = tx
                .prepare("INSERT INTO ordering(position,entry_id) VALUES(?1,?2)")
                .unwrap();
            for i in 0..count {
                entry
                    .execute(params![i as i64, encoded(&format!("{i:06}.jpg"))])
                    .unwrap();
                order.execute(params![i as i64, i as i64]).unwrap();
            }
        }
        tx.commit().unwrap();
    }
    fn request(source: Source, current: Option<PathBuf>, start: u64, pages: u64) -> Request {
        Request {
            group_root: None,
            origin: 0,
            revision: 1,
            generation: 1,
            start,
            pages,
            source,
            current,
        }
    }
    fn unlocked() -> RwLock<PrivacySnapshot> {
        RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        })
    }
    #[test]
    fn release_barrier_closes_catalog_before_windows_rebuild() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        std::fs::create_dir(&root).unwrap();
        for name in ["a.jpg", "b.jpg", "c.jpg"] {
            std::fs::write(root.join(name), b"fixture").unwrap();
        }
        Catalog::build(
            &root,
            false,
            |_| {},
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        let policy = Arc::new(unlocked());
        let worker = Worker::new(egui::Context::default(), policy);
        worker
            .tx
            .send(Work::Page(request(
                Source::Catalogs(vec![root.clone()]),
                None,
                0,
                1,
            )))
            .unwrap();
        assert_eq!(
            worker
                .rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
                .result
                .unwrap()
                .total,
            3
        );
        let result = Catalog::build(
            &root,
            false,
            |_| {},
            &std::sync::atomic::AtomicBool::new(false),
        );
        #[cfg(windows)]
        assert!(
            result.is_err(),
            "Windows should reject replacing an open index"
        );
        #[cfg(not(windows))]
        assert!(result.is_ok(), "{result:?}");
        let (tx, rx) = mpsc::channel();
        worker.tx.send(Work::Release(tx)).unwrap();
        rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        Catalog::build(
            &root,
            false,
            |_| {},
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
    }
    #[test]
    fn large_catalog_pages_are_bounded_centered_and_reuse_connection() {
        let temp = tempfile::tempdir().unwrap();
        let first = temp.path().join("first");
        let second = temp.path().join("second");
        synthetic_catalog(&first, 262_200);
        synthetic_catalog(&second, 200);
        let current = second.join("000121.jpg");
        let mut req = request(
            Source::Catalogs(vec![first.clone(), second.clone()]),
            Some(current.clone()),
            262_144,
            99,
        );
        let policy = unlocked();
        let mut opened = OpenGallery::open(&req, &policy, &|| false).unwrap();
        assert_eq!(opened.total, 262_400);
        assert_eq!(opened.current, Some(262_321));
        let page = opened.page(&req, &policy).unwrap();
        assert_eq!(page.start, 262_144);
        assert!(page.items.len() <= PAGE_SIZE as usize * MAX_PAGES as usize);
        let item = page.items.iter().find(|v| v.path == current).unwrap();
        assert_eq!(
            (item.index, item.source_position, item.root.as_deref()),
            (262_321, 121, Some(second.as_path()))
        );
        // Unlink the database filename: a subsequent page succeeds via the already-open handle.
        // Windows does not allow unlinking open SQLite databases; compare the open source identity
        // and its updated current position instead, without reopening or materializing the index.
        let before = match &opened.source {
            OpenSource::Catalogs(c) => &c[0].1 as *const Catalog,
            _ => unreachable!(),
        };
        let next = first.join("130000.jpg");
        opened.update_current(Some(&next)).unwrap();
        req.start = 130_000;
        let next_page = opened.page(&req, &policy).unwrap();
        let after = match &opened.source {
            OpenSource::Catalogs(c) => &c[0].1 as *const Catalog,
            _ => unreachable!(),
        };
        assert_eq!(before, after);
        assert_eq!(next_page.current, Some(130_000));
        assert!(next_page.items.len() <= PAGE_SIZE as usize * MAX_PAGES as usize);
    }
    #[test]
    fn missing_and_locked_roots_are_filtered_and_page_paths_rechecked() {
        let temp = tempfile::tempdir().unwrap();
        let public = temp.path().join("public");
        let private = temp.path().join("private");
        let missing = temp.path().join("missing");
        synthetic_catalog(&public, 3);
        synthetic_catalog(&private, 3);
        std::fs::create_dir(&missing).unwrap();
        let policy = RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![private.clone()],
            unlocked: false,
        });
        let req = request(
            Source::Catalogs(vec![public.clone(), private.clone(), missing]),
            None,
            0,
            1,
        );
        let mut opened = OpenGallery::open(&req, &policy, &|| false).unwrap();
        let page = opened.page(&req, &policy).unwrap();
        assert_eq!((page.total, page.unavailable, page.items.len()), (3, 1, 3));
        *policy.write().unwrap() = PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![public],
            unlocked: false,
        };
        assert!(opened.page(&req, &policy).unwrap().items.is_empty());
    }
    #[test]
    fn locked_favorites_distinguish_empty_private_and_mixed_collections() {
        use std::time::{Duration, Instant};
        let dir = tempfile::tempdir().unwrap();
        let protected = dir.path().join("private");
        std::fs::create_dir(&protected).unwrap();
        let private = protected.join("private.png");
        let public = dir.path().join("public.png");
        for path in [&private, &public] {
            std::fs::write(path, []).unwrap();
        }
        let ctx = egui::Context::default();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            unlocked: false,
            folders: vec![protected],
        }));
        for (paths, expected) in [
            (vec![], Some("Žádné oblíbené fotografie")),
            (vec![private.clone()], Some("Soukromý obsah")),
            (vec![private.clone(), public.clone()], None),
        ] {
            let mut state = State {
                context: Context::Favorites,
                ..Default::default()
            };
            state.set_source(Source::Favorites(Arc::new(paths)));
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                state.advance_favorites_verification(&ctx, &policy);
                if state
                    .favorite_pending
                    .as_ref()
                    .is_some_and(|p| p.remaining == 0)
                {
                    break;
                }
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(state.empty_favorites_message(), expected);
            let Some(Source::VerifiedFavorites(paths)) = &state.source else {
                panic!("favorite privacy verification did not publish a source");
            };
            assert!(!paths.contains(&private));
            assert_eq!(paths.contains(&public), expected.is_none());
        }
    }

    #[test]
    fn locked_favorites_publish_local_page_while_network_verification_is_blocked() {
        use std::time::Duration;
        let ctx = egui::Context::default();
        let (started_tx, started_rx) = mpsc::channel();
        let (wake_tx, wake_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let release_rx = std::sync::Mutex::new(release_rx);
        let verifier = crate::favorite_verify::Verifier::with_check(
            Arc::new(move |_, path| {
                if path.to_string_lossy().contains("blocked.jpg") {
                    started_tx.send(()).unwrap();
                    release_rx.lock().unwrap().recv().unwrap();
                }
                Some(true)
            }),
            Arc::new(move || {
                let _ = wake_tx.send(());
            }),
        );
        let local = PathBuf::from(r"C:\local.jpg");
        let remote = PathBuf::from(r"\\fake-server\share\blocked.jpg");
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![PathBuf::from("protected")],
            unlocked: false,
        }));
        let mut state = State {
            source: Some(Source::Favorites(Arc::new(vec![
                remote.clone(),
                local.clone(),
            ]))),
            favorite_verifier: Some(verifier),
            ..Default::default()
        };
        state.advance_favorites_verification(&ctx, &policy);
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        wake_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        state.advance_favorites_verification(&ctx, &policy);
        // A previous gallery worker can be stuck in an unrelated NAS request.
        // No consumer exists for this channel, so a page must be served locally.
        let (tx, _blocked_worker) = mpsc::channel();
        let (_unused_reply, rx) = mpsc::channel();
        state.worker = Some(Worker {
            tx,
            rx,
            cancel: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        });
        state.fetch(&ctx, &policy, 0, 1, Some(local.clone()));
        let page = state
            .page
            .take()
            .expect("local page while worker is blocked");
        assert_eq!(
            page.items.iter().map(|i| &i.path).collect::<Vec<_>>(),
            vec![&local]
        );
        assert_eq!((page.total, page.current), (1, Some(0)));
        assert_eq!(state.favorite_pending.as_ref().unwrap().remaining, 1);
        state.selection = Some(0);
        state.page = Some(page);
        release_tx.send(()).unwrap();
        wake_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        state.advance_favorites_verification(&ctx, &policy);
        assert_eq!(state.selection, Some(1));
        assert_eq!(
            state.favorites_snapshot().unwrap(),
            vec![remote.clone(), local.clone()]
        );
        state.stage_deleted(&local);
        assert_eq!(state.favorites_snapshot().unwrap(), vec![remote]);
    }

    #[test]
    fn unlocked_favorites_page_preserves_offline_paths_and_order_without_io() {
        let network = PathBuf::from(r"\\fake-server\share\asleep.jpg");
        let local = PathBuf::from("local.jpg");
        let paths = Arc::new(vec![network.clone(), local.clone()]);
        let policy = RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        });
        let req = request(Source::Favorites(paths), Some(local.clone()), 0, 1);
        let mut opened = OpenGallery::open(&req, &policy, &|| false).unwrap();
        let page = opened.page(&req, &policy).unwrap();
        assert_eq!(page.current, Some(1));
        assert_eq!(
            page.items.iter().map(|i| &i.path).collect::<Vec<_>>(),
            vec![&network, &local]
        );
    }
    #[test]
    fn gallery_header_moves_both_options_to_menu_when_space_is_limited() {
        for (width, overflow) in [(1400.0, false), (950.0, true), (650.0, true)] {
            let ctx = egui::Context::default();
            let mut state = State {
                context: Context::Folder,
                ..Default::default()
            };
            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 300.0));
            let folder =
                std::path::Path::new(r"C:\Photos\Holiday travel 2025\Landscape collection");
            let mut measured_path = 0.0;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                |ui| {
                    measured_path = ui
                        .painter()
                        .layout_no_wrap(
                            crate::path_display::display_path(folder),
                            egui::TextStyle::Body.resolve(ui.style()),
                            ui.visuals().weak_text_color(),
                        )
                        .size()
                        .x;
                    state.grid_header(ui, width, Some(folder));
                },
            );
            output.textures_delta.clear();
            let (more, names, recursive, header) = ctx.data(|d| {
                (
                    d.get_temp::<egui::Rect>(egui::Id::unique("gallery-more-test-rect")),
                    d.get_temp::<egui::Rect>(egui::Id::unique("gallery-names-test-rect")),
                    d.get_temp::<egui::Rect>(egui::Id::unique("gallery-checkbox-test-rect")),
                    d.get_temp::<egui::Rect>(egui::Id::unique("gallery-header-test-rect"))
                        .unwrap(),
                )
            });
            assert_eq!(more.is_some(), overflow);
            assert_eq!(names.is_some(), !overflow);
            assert_eq!(recursive.is_some(), !overflow);
            assert!(
                header.left() >= 0.0 && header.right() <= width + 0.1,
                "{width}: {header:?}"
            );
            if width >= 950.0 {
                assert!(
                    header.height() < 55.0,
                    "header wrapped at {width}: {header:?}"
                );
            }
            if width == 950.0 {
                let path = ctx.data(|d| {
                    d.get_temp::<egui::Rect>(egui::Id::unique("gallery-path-test-rect"))
                        .unwrap()
                });
                assert!(
                    path.width() >= measured_path,
                    "path should remain visible: {path:?}, measured {measured_path}"
                );
            }
        }
    }

    #[test]
    fn header_widget_centers_match_the_content_row() {
        for font_size in [14.0, 24.0] {
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(2.0);
            ctx.global_style_mut(|style| {
                style.spacing.button_padding = egui::vec2(12.0, 8.0);
                for text_style in [egui::TextStyle::Body, egui::TextStyle::Button] {
                    style
                        .text_styles
                        .insert(text_style, egui::FontId::proportional(font_size));
                }
            });
            let mut state = State {
                context: Context::Folder,
                ..Default::default()
            };
            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 400.0));
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                |ui| {
                    state.grid_header(ui, 1900.0, Some(std::path::Path::new(r"C:\Photos")));
                },
            );
            output.textures_delta.clear();
            let get = |name| {
                ctx.data(|data| data.get_temp::<egui::Rect>(egui::Id::unique(name)).unwrap())
            };
            let header = get("gallery-header-test-rect");
            for name in [
                "gallery-path-label-test-rect",
                "gallery-search-test-rect",
                "gallery-checkbox-test-rect",
                "gallery-names-test-rect",
                "gallery-sort-response-rect",
                "gallery-sort-direction-test-rect",
                "gallery-count-test-rect",
            ] {
                let rect = get(name);
                assert!(
                    (rect.center().y - header.center().y).abs() <= 1.0,
                    "font={font_size}, {name}={rect:?}, row={header:?}"
                );
            }
            for name in [
                "gallery-search-test-rect",
                "gallery-checkbox-test-rect",
                "gallery-names-test-rect",
                "gallery-sort-response-rect",
                "gallery-sort-direction-test-rect",
            ] {
                let actual = get(name);
                assert!(
                    (actual.height() - header.height()).abs() <= 1.0,
                    "font={font_size}, {name}={actual:?}, row={header:?}"
                );
            }

            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                |ui| {
                    state.grid_header(
                        ui,
                        650.0,
                        Some(std::path::Path::new(
                            r"C:\Photos\Gallery with a long folder name",
                        )),
                    )
                },
            );
            output.textures_delta.clear();
            let header = get("gallery-header-test-rect");
            for name in [
                "gallery-search-icon-test-rect",
                "gallery-more-test-rect",
                "gallery-sort-response-rect",
                "gallery-sort-direction-test-rect",
            ] {
                let actual = get(name);
                assert!(
                    (actual.height() - header.height()).abs() <= 1.0
                        && (actual.center().y - header.center().y).abs() <= 1.0,
                    "compact font={font_size}, {name}={actual:?}, row={header:?}"
                );
            }
            let more = get("gallery-more-test-rect");
            assert!(
                (more.width() - header.height().max(GRID_OPTIONS_MIN_WIDTH)).abs() <= 1.0,
                "compact overflow button exceeds its slot at font={font_size}: {more:?}"
            );
        }
    }

    #[test]
    fn scaled_4k_header_focus_rings_fit_their_clips() {
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(2.0);
        let mut state = State {
            context: Context::Folder,
            ..Default::default()
        };
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
        let frame = |state: &mut State| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                |ui| {
                    ui.add_space(10.0);
                    state.grid_header(ui, 1900.0, Some(std::path::Path::new(r"C:\Photos")));
                },
            )
        };
        let mut out = frame(&mut state);
        out.textures_delta.clear();
        let (checkbox, sort, sort_rect, sort_clip) = ctx.data(|d| {
            (
                d.get_temp::<egui::Id>(egui::Id::unique("gallery-recursive-focus-id"))
                    .unwrap(),
                d.get_temp::<egui::Id>(egui::Id::unique("gallery-sort-focus-id"))
                    .unwrap(),
                d.get_temp::<egui::Rect>(egui::Id::unique("gallery-sort-response-rect"))
                    .unwrap(),
                d.get_temp::<egui::Rect>(egui::Id::unique("gallery-sort-clip-rect"))
                    .unwrap(),
            )
        });
        assert!(
            sort_clip.contains_rect(sort_rect.expand(2.0)),
            "sort={sort_rect:?} clip={sort_clip:?}"
        );
        ctx.memory_mut(|m| m.request_focus(checkbox));
        let mut out = frame(&mut state);
        let rings: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect)
                    if rect.stroke.color == egui::Color32::WHITE && rect.stroke.width == 1.5 =>
                {
                    Some((shape.clip_rect, rect.rect))
                }
                _ => None,
            })
            .collect();
        assert!(
            rings
                .iter()
                .any(|(clip, rect)| clip.contains_rect(rect.expand(1.5))),
            "checkbox ring clipped: {rings:?}"
        );
        out.textures_delta.clear();
        ctx.memory_mut(|m| m.request_focus(sort));
        let mut out = frame(&mut state);
        assert!(ctx.memory(|m| m.has_focus(sort)));
        out.textures_delta.clear();
    }

    #[test]
    fn long_folder_path_and_search_stay_on_one_row() {
        for width in [200.0, 320.0, 650.0, 917.0, 950.0] {
            for font_size in [14.0, 24.0] {
                let ctx = egui::Context::default();
                ctx.global_style_mut(|s| {
                    s.text_styles
                        .insert(egui::TextStyle::Body, egui::FontId::proportional(font_size));
                });
                let mut state = State {
                    context: Context::Folder,
                    ..Default::default()
                };
                let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 300.0));
                let mut expected_row = 0.0;
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        ..Default::default()
                    },
                    |ui| {
                        expected_row = (ui.text_style_height(&egui::TextStyle::Body) + 12.0)
                            .max(GRID_HEADER_HEIGHT.max(32.0));
                        state.grid_header(
                            ui,
                            width,
                            Some(std::path::Path::new(
                                r"C:\Photos\Holiday travel 2025\Landscape collection",
                            )),
                        );
                    },
                );
                output.textures_delta.clear();
                let (path, search, sort, header) = ctx.data(|d| {
                    (
                        d.get_temp::<egui::Rect>(egui::Id::unique("gallery-path-test-rect"))
                            .unwrap(),
                        d.get_temp::<egui::Rect>(egui::Id::unique("gallery-search-test-rect"))
                            .or_else(|| {
                                d.get_temp::<egui::Rect>(egui::Id::unique(
                                    "gallery-search-icon-test-rect",
                                ))
                            })
                            .unwrap(),
                        d.get_temp::<egui::Rect>(egui::Id::unique("gallery-sort-test-rect"))
                            .unwrap(),
                        d.get_temp::<egui::Rect>(egui::Id::unique("gallery-header-test-rect"))
                            .unwrap(),
                    )
                });
                assert!((header.height() - expected_row).abs() < 0.1);
                for rect in [path, search, sort] {
                    assert!(
                        (rect.center().y - header.center().y).abs() < 0.1,
                        "{width}/{font_size}: {rect:?}, header {header:?}"
                    );
                    assert!(rect.left() >= -0.1 && rect.right() <= width + 0.1);
                }
                assert!(!path.shrink(0.1).intersects(search.shrink(0.1)));
                assert!(path.right() <= width + 0.1 && search.right() <= width + 0.1);
            }
        }
    }

    #[test]
    fn compact_search_popup_accepts_input_clears_and_returns_focus_on_escape() {
        let ctx = egui::Context::default();
        let mut state = State {
            context: Context::Folder,
            ..Default::default()
        };
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 300.0));
        let frame = |state: &mut State, events: Vec<egui::Event>| -> egui::CursorIcon {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events,
                    ..Default::default()
                },
                |ui| {
                    state.grid_header(
                        ui,
                        320.0,
                        Some(std::path::Path::new(
                            "a very long folder name that cannot fit beside controls",
                        )),
                    );
                },
            );
            let cursor_icon = output.platform_output.cursor_icon;
            output.textures_delta.clear();
            cursor_icon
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
                .collect()
        };
        frame(&mut state, vec![]);
        let icon = ctx.data(|d| {
            d.get_temp::<egui::Id>(egui::Id::unique("gallery-search-icon-test-id"))
                .unwrap()
        });
        ctx.memory_mut(|m| m.request_focus(icon));
        frame(&mut state, key(egui::Key::Enter));
        frame(&mut state, vec![]);
        assert!(egui::Popup::is_id_open(
            &ctx,
            egui::Id::unique("gallery-search-popup")
        ));
        assert_eq!(
            ctx.memory(|m| m.focused()),
            Some(egui::Id::unique("gallery-filename-query"))
        );
        frame(&mut state, vec![egui::Event::Text("photo".into())]);
        assert_eq!(state.search_query, "photo");
        frame(&mut state, vec![]);
        let search_rect = ctx.data(|d| {
            d.get_temp::<egui::Rect>(egui::Id::unique("gallery-search-test-rect"))
                .unwrap()
        });
        let clear_rect = ctx.data(|d| {
            d.get_temp::<egui::Rect>(egui::Id::unique("gallery-search-clear-test-rect"))
                .unwrap()
        });
        assert_eq!(
            frame(
                &mut state,
                vec![egui::Event::PointerMoved(search_rect.center())]
            ),
            egui::CursorIcon::Text,
            "search input retains its I-beam cursor"
        );
        assert_eq!(
            frame(
                &mut state,
                vec![egui::Event::PointerMoved(clear_rect.center())]
            ),
            egui::CursorIcon::Default,
            "clear button uses the default arrow cursor"
        );
        let clear = ctx.data(|d| {
            d.get_temp::<egui::Id>(egui::Id::unique("gallery-search-clear-test-id"))
                .unwrap()
        });
        ctx.memory_mut(|m| m.request_focus(clear));
        frame(&mut state, key(egui::Key::Space));
        assert!(state.search_query.is_empty());
        frame(&mut state, key(egui::Key::Escape));
        assert!(!egui::Popup::is_id_open(
            &ctx,
            egui::Id::unique("gallery-search-popup")
        ));
        assert_eq!(ctx.memory(|m| m.focused()), Some(icon));
    }

    #[test]
    fn gallery_header_overflow_popup_toggles_and_migrates_keyboard_focus() {
        fn frame(state: &mut State, ctx: &egui::Context, width: f32, key: Option<egui::Key>) {
            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 300.0));
            let events = key.map_or_else(Vec::new, |key| {
                [true, false]
                    .into_iter()
                    .map(|pressed| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    })
                    .collect()
            });
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events,
                    ..Default::default()
                },
                |ui| state.grid_header(ui, width, Some(std::path::Path::new("folder"))),
            );
            output.textures_delta.clear();
        }

        let ctx = egui::Context::default();
        let mut state = State {
            context: Context::Folder,
            folder_recursive: true,
            show_names: false,
            ..Default::default()
        };
        frame(&mut state, &ctx, 650.0, None);
        let more = ctx.data(|d| {
            d.get_temp::<egui::Id>(egui::Id::unique("gallery-more-focus-id"))
                .unwrap()
        });
        ctx.memory_mut(|memory| memory.request_focus(more));
        frame(&mut state, &ctx, 650.0, Some(egui::Key::Enter));
        frame(&mut state, &ctx, 650.0, None);
        assert!(egui::Popup::is_any_open(&ctx));

        frame(&mut state, &ctx, 650.0, Some(egui::Key::Space));
        frame(&mut state, &ctx, 650.0, None);
        assert!(!state.folder_recursive, "Space toggles recursive folders");
        assert_eq!(state.take_recursive_change(), Some(false));

        frame(&mut state, &ctx, 650.0, Some(egui::Key::ArrowDown));
        frame(&mut state, &ctx, 650.0, None);
        frame(&mut state, &ctx, 650.0, Some(egui::Key::Space));
        frame(&mut state, &ctx, 650.0, None);
        assert!(state.show_names(), "Space toggles filename labels");
        assert!(egui::Popup::is_any_open(&ctx));
        frame(&mut state, &ctx, 650.0, Some(egui::Key::Escape));
        frame(&mut state, &ctx, 650.0, None);
        assert!(!egui::Popup::is_any_open(&ctx));

        // When the window widens, focus moves from the overflow menu button to
        // the newly visible inline checkbox without activating it.
        frame(&mut state, &ctx, 1400.0, None);
        let names = ctx.data(|d| {
            d.get_temp::<egui::Id>(egui::Id::unique("gallery-names-focus-id"))
                .unwrap()
        });
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(names));
        assert!(
            state.show_names(),
            "layout migration must not toggle labels"
        );
        frame(&mut state, &ctx, 650.0, None);
        let more = ctx.data(|d| {
            d.get_temp::<egui::Id>(egui::Id::unique("gallery-more-focus-id"))
                .unwrap()
        });
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(more));
        assert!(
            state.show_names(),
            "reverse migration must preserve setting"
        );
    }

    #[test]
    fn grid_header_stays_above_scroll_clip_in_folder_and_favorites() {
        for context in [Context::Folder, Context::Favorites] {
            let ctx = egui::Context::default();
            let paths = Arc::new(vec![PathBuf::from("synthetic.jpg")]);
            let (tx, _commands) = mpsc::channel();
            let (_send, rx) = mpsc::channel();
            let mut state = State {
                expanded: true,
                context,
                source: Some(Source::Paths(paths)),
                worker: Some(Worker {
                    tx,
                    rx,
                    cancel: Arc::new(std::sync::atomic::AtomicU64::new(0)),
                }),
                page: Some(Page {
                    groups: None,
                    generation: 0,
                    start: 0,
                    total: 500,
                    current: None,
                    unavailable: 0,
                    items: vec![],
                }),
                ..Default::default()
            };
            let policy = Arc::new(unlocked());
            for offset in [0.0, 300.0] {
                state.grid_anchor = Some((offset as u64, 0.0));
                for _ in 0..2 {
                    let mut output = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(800.0, 600.0),
                            )),
                            ..Default::default()
                        },
                        |ui| {
                            state.show(
                                ui.ctx(),
                                &policy,
                                None,
                                true,
                                false,
                                ui.ctx().content_rect(),
                                false,
                            );
                        },
                    );
                    output.textures_delta.clear();
                }
                let header = ctx
                    .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("gallery-count-test-rect")))
                    .unwrap();
                let viewport = state.grid_rect.unwrap();
                assert!(
                    header.bottom() <= viewport.top(),
                    "header {header:?}, viewport {viewport:?}"
                );
            }
        }
    }
    #[test]
    fn four_k_grid_keeps_all_visible_cells_in_the_bounded_thumbnail_batch() {
        let ctx = egui::Context::default();
        let paths: Arc<Vec<PathBuf>> = Arc::new(
            (0..1600)
                .map(|n| PathBuf::from(format!("{n}.jpg")))
                .collect(),
        );
        let (tx, _commands) = mpsc::channel();
        let (_send, rx) = mpsc::channel();
        let mut state = State {
            expanded: true,
            source: Some(Source::Paths(paths.clone())),
            selection: Some(0),
            focus_selection: true,
            grid_focus_intent: true,
            worker: Some(Worker {
                tx,
                rx,
                cancel: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            }),
            page: Some(Page {
                groups: None,
                generation: 0,
                start: 0,
                total: paths.len() as u64,
                current: Some(0),
                unavailable: 0,
                items: paths
                    .iter()
                    .enumerate()
                    .map(|(n, p)| Item {
                        index: n as u64,
                        path: p.clone(),
                        root: None,
                        source_position: n as u64,
                        playback: None,
                    })
                    .collect(),
            }),
            ..Default::default()
        };
        for path in paths.iter() {
            state.insert_texture(
                path.clone(),
                ctx.load_texture(
                    "fixture",
                    egui::ColorImage::filled([1, 1], egui::Color32::WHITE),
                    egui::TextureOptions::LINEAR,
                ),
            );
            state.texture_sizes.insert(path.clone(), 512);
        }
        let policy = Arc::new(unlocked());
        for _ in 0..3 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(3840.0, 2160.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    state.show(
                        ui.ctx(),
                        &policy,
                        Some(paths[0].clone()),
                        false,
                        false,
                        ui.ctx().content_rect(),
                        false,
                    );
                },
            );
            output.textures_delta.clear();
        }
        assert!(
            state.thumb_batch.len() > 128,
            "4K viewport was truncated: {}",
            state.thumb_batch.len()
        );
        assert!(state.thumb_batch.len() <= MAX_VISIBLE_THUMBNAILS);
        assert_eq!(state.columns, 23);
        state.zoom_grid(0.01);
        for _ in 0..3 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(3840.0, 2160.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    state.show(
                        ui.ctx(),
                        &policy,
                        Some(paths[0].clone()),
                        false,
                        false,
                        ui.ctx().content_rect(),
                        false,
                    );
                },
            );
            output.textures_delta.clear();
        }
        let visible_rows =
            (state.grid_rect.unwrap().height() / (150.0 * state.grid_scale)).ceil() as u64;
        let last_visible = (visible_rows * state.columns).min(paths.len() as u64);
        assert!(state.columns > 23);
        assert!(state.thumb_batch.len() <= MAX_VISIBLE_THUMBNAILS);
        for path in paths.iter().take(last_visible as usize) {
            assert!(state.thumb_batch.iter().any(|(p, _)| p == path));
        }

        // A 4K monitor at minimum UI zoom has more than 512 visible controls.
        state.restore_grid_thumbnail_scale(0.9);
        state.restore_show_names(false);
        for _ in 0..3 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(3840.0, 2160.0) / 0.65,
                    )),
                    ..Default::default()
                },
                |ui| {
                    state.show(
                        ui.ctx(),
                        &policy,
                        Some(paths[0].clone()),
                        true,
                        false,
                        ui.ctx().content_rect(),
                        false,
                    );
                },
            );
            output.textures_delta.clear();
        }
        let rows = (state.grid_rect.unwrap().height() / state.grid_step.y).floor() as usize;
        let expected = (rows - 1) * state.columns as usize;
        assert!(expected > 700);
        assert!(
            state
                .visible_card_rects
                .iter()
                .any(
                    |(index, rect, clip)| *index as usize == expected - 1 && rect.intersects(*clip)
                )
        );
        assert!(
            paths
                .iter()
                .take(expected)
                .all(|path| state.active_thumbnails.contains(path))
        );
        assert!(state.thumb_batch.len() <= MAX_VISIBLE_THUMBNAILS);
    }
    #[test]
    fn grid_keyboard_navigation_keeps_viewport_stable_and_scrolls_only_when_needed() {
        for scale in [0.9, 1.0, 1.7, 3.0] {
            let ctx = egui::Context::default();
            let paths: Arc<Vec<PathBuf>> = Arc::new(
                (0..500)
                    .map(|n| PathBuf::from(format!("{n}.jpg")))
                    .collect(),
            );
            let (tx, _commands) = mpsc::channel();
            let (_send, rx) = mpsc::channel();
            let mut state = State {
                expanded: true,
                source: Some(Source::Paths(paths.clone())),
                selection: Some(0),
                focus_selection: true,
                grid_focus_intent: true,
                grid_scale: scale,
                worker: Some(Worker {
                    tx,
                    rx,
                    cancel: Arc::new(std::sync::atomic::AtomicU64::new(0)),
                }),
                page: Some(Page {
                    groups: None,
                    generation: 0,
                    start: 0,
                    total: 500,
                    current: Some(0),
                    unavailable: 0,
                    items: paths
                        .iter()
                        .enumerate()
                        .map(|(n, p)| Item {
                            index: n as u64,
                            path: p.clone(),
                            root: None,
                            source_position: n as u64,
                            playback: None,
                        })
                        .collect(),
                }),
                ..Default::default()
            };
            let policy = Arc::new(unlocked());
            let clock = std::cell::Cell::new(1.0);
            let frame = |state: &mut State, key: Option<egui::Key>| {
                let time = clock.get();
                clock.set(time + 0.1);
                let events = key
                    .map(|key| {
                        vec![egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        }]
                    })
                    .unwrap_or_default();
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        time: Some(time),
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1024.0, 768.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        state.key(ui.ctx());
                        state.show(
                            ui.ctx(),
                            &policy,
                            Some(paths[0].clone()),
                            true,
                            false,
                            ui.ctx().content_rect(),
                            false,
                        );
                    },
                );
                output.textures_delta.clear();
            };
            for _ in 0..4 {
                frame(&mut state, None);
            }
            let rect = state.grid_rect.unwrap();
            let columns = state.columns;
            let offset = state.grid_offset;
            frame(&mut state, Some(egui::Key::ArrowRight));
            frame(&mut state, None);
            assert_eq!(state.selection, Some(1));
            assert_eq!(
                state.grid_rect.unwrap(),
                rect,
                "viewport moved at scale {scale}"
            );
            assert_eq!(state.columns, columns);
            assert!(
                columns == 1 || (state.grid_offset - offset).abs() < 0.01,
                "visible selection scrolled at scale {scale}"
            );
            for _ in 0..8 {
                frame(&mut state, Some(egui::Key::ArrowDown));
                frame(&mut state, None);
                assert_eq!(
                    state.grid_rect.unwrap(),
                    rect,
                    "viewport moved at scale {scale}"
                );
                assert_eq!(state.columns, columns);
            }
            let index = state.selection.unwrap();
            let top = (index / columns) as f32 * 150.0 * scale;
            let bottom = top + 140.0 * scale;
            assert!(state.grid_offset > offset);
            assert!(
                top >= state.grid_offset - 1.0 && bottom <= state.grid_offset + rect.height() + 1.0,
                "selection outside viewport at scale {scale}: {top}..{bottom}, offset {} height {}",
                state.grid_offset,
                rect.height()
            );
            assert!(
                state.grid_offset <= bottom,
                "unbounded scroll at scale {scale}"
            );
            let page_step = (rect.height() / state.grid_step.y).floor().max(1.0) as u64 * columns;
            frame(&mut state, Some(egui::Key::PageDown));
            assert_eq!(state.selection, Some((index + page_step).min(499)));
            frame(&mut state, Some(egui::Key::End));
            for _ in 0..20 {
                frame(&mut state, None);
            }
            assert_eq!(state.selection, Some(499));
            assert!(state.grid_offset > offset);
            frame(&mut state, Some(egui::Key::Home));
            for _ in 0..20 {
                frame(&mut state, None);
            }
            assert_eq!(state.selection, Some(0));
            assert!(
                state.grid_offset <= 1.0,
                "Home must reveal the beginning: scale={scale}, offset={}",
                state.grid_offset
            );
        }
    }
    #[test]
    fn glow_mouse_is_fast_and_does_not_restart_within_the_same_card() {
        let mut glow = GlowState::default();
        let a = GlowKey {
            path: "a".into(),
            occurrence: 0,
            full: true,
        };
        let b = GlowKey {
            path: "b".into(),
            occurrence: 1,
            full: true,
        };
        let ra = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(80.0, 80.0));
        let rb = ra.translate(egui::vec2(100.0, 0.0));
        let p = Some(egui::pos2(20.0, 20.0));
        assert!(glow.advance(Some((a.clone(), ra)), p, 0.0, 0.016, false));
        glow.advance(
            Some((a.clone(), ra)),
            Some(egui::pos2(21.0, 20.0)),
            0.1,
            0.016,
            false,
        );
        glow.advance(
            Some((a.clone(), ra)),
            Some(egui::pos2(21.0, 20.0)),
            0.19,
            0.05,
            false,
        );
        assert!(
            !glow.slots.is_empty(),
            "mouse movement within a card must not restart the delay"
        );
        glow.advance(
            Some((a.clone(), ra)),
            Some(egui::pos2(21.0, 20.0)),
            0.23,
            0.05,
            false,
        );
        assert_eq!(glow.slots[0].rect, ra);
        glow.advance(
            Some((b.clone(), rb)),
            Some(egui::pos2(120.0, 20.0)),
            0.24,
            0.01,
            false,
        );
        assert_eq!(glow.slots[0].rect, ra);
        glow.advance(
            Some((b, rb)),
            Some(egui::pos2(120.0, 20.0)),
            0.37,
            0.05,
            false,
        );
        assert_eq!(glow.slots.last().unwrap().rect, rb);
        assert!(glow.slots.len() <= 2);
        assert!(glow_ring_alpha(1.0, 1.0) > glow_ring_alpha(1.0, 8.0));
        assert_eq!(glow_ring_alpha(0.0, 1.0), 0);
        assert!(glow_ring_alpha(1.0, 1.0) >= 120);
        assert!(glow_ring_alpha(1.0, 10.0) > 0);
        assert!(
            glow_ring_alpha(1.0, 0.0) - glow_ring_alpha(1.0, 2.0)
                > glow_ring_alpha(1.0, 10.0) - glow_ring_alpha(1.0, 12.0)
        );
        assert_eq!(glow_ring_alpha(1.0, 14.0), 0);
        let mut reduced = GlowState::default();
        reduced.advance(Some((a.clone(), ra)), p, 1.0, 0.01, true);
        reduced.advance(Some((a, ra)), p, 1.13, 0.01, true);
        assert_eq!(reduced.slots[0].alpha, 1.0);
        reduced.advance(None, None, 1.14, 0.01, true);
        assert!(reduced.slots.is_empty());
    }

    #[test]
    fn glow_uses_focus_only_after_keyboard_navigation() {
        let key = GlowKey {
            path: "focus".into(),
            occurrence: 0,
            full: true,
        };
        let hovered = GlowKey {
            path: "hover".into(),
            occurrence: 1,
            full: true,
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(50.0, 50.0));
        assert!(glow_candidate(false, None, Some((key.clone(), rect))).is_none());
        assert_eq!(
            glow_candidate(true, Some((hovered, rect)), Some((key.clone(), rect)))
                .unwrap()
                .0
                .path,
            key.path
        );
        let mut state = GlowState::default();
        let pointer = Some(egui::pos2(1.0, 1.0));
        state.advance(Some((key.clone(), rect)), pointer, 0.0, 0.05, false);
        state.advance(Some((key.clone(), rect)), pointer, 0.13, 0.05, false);
        state.advance(
            glow_candidate(false, None, Some((key, rect))),
            None,
            0.14,
            0.18,
            false,
        );
        assert!(state.slots.is_empty());
    }

    #[test]
    fn selection_frame_tracks_content_scroll_and_still_animates_selection() {
        let old_origin = egui::pos2(-100.0, 10.0);
        let new_origin = egui::pos2(-125.0, 10.0);
        let old_frame = egui::Rect::from_min_size(egui::pos2(144.0, 10.0), egui::vec2(112.0, 96.0));
        let moved = frame_in_content_position(old_frame, old_origin, new_origin);
        let same_item = old_frame.translate(new_origin - old_origin);
        assert_eq!(moved, same_item);
        let (x, velocity) = spring_step(moved.min.x, 0.0, same_item.min.x, 0.016, false);
        assert_eq!((x, velocity), (same_item.min.x, 0.0));
        let next_item = same_item.translate(egui::vec2(122.0, 0.0));
        let (x, velocity) = spring_step(moved.min.x, 0.0, next_item.min.x, 0.016, false);
        assert!(x > moved.min.x && x < next_item.min.x && velocity > 0.0);
    }
    #[test]
    fn opening_fade_is_bounded_and_respects_reduced_motion() {
        use std::time::Duration;
        assert_eq!(grid_open_alpha(Duration::ZERO, false), 0.0);
        assert!(grid_open_alpha(Duration::from_millis(110), false) > 0.0);
        assert_eq!(grid_open_alpha(Duration::from_secs(1), false), 1.0);
        assert_eq!(grid_open_alpha(Duration::ZERO, true), 1.0);
    }
    #[test]
    fn resetting_strip_cancels_existing_egui_scroll_animation() {
        let ctx = egui::Context::default();
        let mut id = None;
        let mut offsets = Vec::new();
        for (frame, time) in [0.0, 0.05, 0.10, 0.15, 0.30, 0.60].into_iter().enumerate() {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400.0, 200.0),
                    )),
                    time: Some(time),
                    ..Default::default()
                },
                |ui| {
                    if frame == 2 {
                        reset_strip_motion(ui.ctx(), id);
                    }
                    let mut scroll = egui::ScrollArea::horizontal().id_salt("animated-test");
                    if frame == 2 {
                        scroll = scroll.horizontal_scroll_offset(120.0);
                    }
                    let result = scroll.show_viewport(ui, |ui, _| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(2000.0, 80.0), egui::Sense::hover());
                        if frame == 0 {
                            ui.scroll_to_rect(
                                egui::Rect::from_min_size(
                                    rect.min + egui::vec2(1500.0, 0.0),
                                    egui::vec2(50.0, 50.0),
                                ),
                                Some(egui::Align::Center),
                            );
                        }
                    });
                    id = Some(result.id);
                    offsets.push(result.state.clamped_offset().x);
                },
            );
            output.textures_delta.clear();
        }
        assert!(
            offsets[1] > 0.0,
            "test must first start a real animation: {offsets:?}"
        );
        for offset in &offsets[2..] {
            assert!(
                (*offset - 120.0).abs() < 0.1,
                "stale motion after reset: {offsets:?}"
            );
        }
    }
    #[test]
    fn grid_focus_survives_visible_range_changes_and_reopening() {
        let ctx = egui::Context::default();
        let paths: Arc<Vec<PathBuf>> =
            Arc::new((0..100).map(|n| format!("{n}.jpg").into()).collect());
        let (tx, _commands) = mpsc::channel();
        let (_send, rx) = mpsc::channel();
        let mut state = State {
            expanded: true,
            source: Some(Source::Paths(paths.clone())),
            selection: Some(20),
            focus_selection: true,
            grid_focus_intent: true,
            worker: Some(Worker {
                tx,
                rx,
                cancel: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            }),
            page: Some(Page {
                groups: None,
                generation: 0,
                start: 0,
                total: 100,
                current: Some(20),
                unavailable: 0,
                items: paths
                    .iter()
                    .enumerate()
                    .map(|(n, p)| Item {
                        index: n as u64,
                        path: p.clone(),
                        root: None,
                        source_position: n as u64,
                        playback: None,
                    })
                    .collect(),
            }),
            ..Default::default()
        };
        let policy = Arc::new(unlocked());
        let frame = |state: &mut State, key: Option<egui::Key>| {
            let events = key
                .map(|key| {
                    vec![egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }]
                })
                .unwrap_or_default();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1024.0, 768.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    state.key(ui.ctx());
                    state.show(
                        ui.ctx(),
                        &policy,
                        Some(paths[20].clone()),
                        false,
                        false,
                        ui.ctx().content_rect(),
                        false,
                    );
                },
            );
            output.textures_delta.clear();
        };
        frame(&mut state, None);
        state.grid_opened = Some(std::time::Instant::now() - std::time::Duration::from_secs(1));
        for _ in 0..3 {
            frame(&mut state, None);
        }
        assert!(state.item_focused);
        let focused = ctx.memory(|m| m.focused());
        state.grid_anchor = Some((state.columns * 2, 0.0));
        frame(&mut state, None);
        assert_eq!(ctx.memory(|m| m.focused()), focused);
        assert_eq!(state.selection, Some(20));
        assert!(state.item_focused);
        state.expanded = false;
        frame(&mut state, None);
        state.expanded = true;
        state.reopen_current(Some(&paths[20]));
        frame(&mut state, None);
        state.grid_opened = Some(std::time::Instant::now() - std::time::Duration::from_secs(1));
        for _ in 0..3 {
            frame(&mut state, None);
        }
        assert!(state.item_focused);
        frame(&mut state, Some(egui::Key::ArrowRight));
        assert_eq!(state.selection, Some(21));
    }
    #[test]
    fn strip_leave_recenters_after_two_seconds_and_return_cancels() {
        use std::time::{Duration, Instant};
        let start = Instant::now();
        let mut hovered = true;
        let mut deadline = None;
        assert_eq!(
            strip_leave_recenter(&mut hovered, &mut deadline, false, start),
            (false, Some(Duration::from_secs(2)))
        );
        assert_eq!(
            strip_leave_recenter(
                &mut hovered,
                &mut deadline,
                false,
                start + Duration::from_millis(1999)
            ),
            (false, Some(Duration::from_millis(1)))
        );
        let (recenter, remaining) = strip_leave_recenter(
            &mut hovered,
            &mut deadline,
            false,
            start + Duration::from_secs(2),
        );
        assert!(recenter);
        assert_eq!(remaining, None);
        assert_eq!(
            strip_target(2440.0, Some(25), 50, 122.0, 112.0, 1220.0, false, recenter),
            25.0 * 122.0 + 112.0 / 2.0 - 1220.0 / 2.0
        );
        assert_eq!(
            strip_leave_recenter(
                &mut hovered,
                &mut deadline,
                true,
                start + Duration::from_secs(3)
            ),
            (false, None)
        );
        strip_leave_recenter(
            &mut hovered,
            &mut deadline,
            false,
            start + Duration::from_secs(4),
        );
        assert_eq!(
            strip_leave_recenter(
                &mut hovered,
                &mut deadline,
                true,
                start + Duration::from_secs(5)
            ),
            (false, None)
        );
        assert_eq!(
            strip_leave_recenter(
                &mut hovered,
                &mut deadline,
                true,
                start + Duration::from_secs(7)
            ),
            (false, None)
        );
    }

    #[test]
    fn strip_offsets_stay_clamped_and_hover_keeps_middle_stationary() {
        let (step, cell, width, total) = (122.0, 112.0, 1220.0, 50);
        let max = total as f32 * step - width;
        assert_eq!(
            strip_target(100.0, Some(25), total, step, cell, width, true, false),
            100.0
        );
        assert_eq!(
            strip_target(20.0 * step, Some(25), total, step, cell, width, true, true),
            20.0 * step
        );
        assert!(
            strip_target(20.0 * step, Some(21), total, step, cell, width, true, true) < 20.0 * step
        );
        assert!(
            strip_target(20.0 * step, Some(29), total, step, cell, width, true, true) > 20.0 * step
        );
        assert_eq!(
            strip_target(max, Some(49), total, step, cell, width, true, true),
            max
        );
        assert_eq!(
            strip_target(max, Some(48), total, step, cell, width, true, true),
            max
        );
        assert_eq!(
            strip_target(max, Some(49), total, step, cell, width, false, true),
            max
        );
        assert_eq!(
            strip_target(0.0, Some(0), total, step, cell, width, false, true),
            0.0
        );
        assert_eq!(
            strip_target(20.0 * step, Some(25), total, step, cell, width, false, true),
            25.0 * step + cell / 2.0 - width / 2.0
        );
        assert_eq!(
            strip_target(
                max + 1000.0,
                Some(49),
                total,
                step,
                cell,
                width,
                true,
                false
            ),
            max
        );
    }
    #[test]
    fn playback_refresh_anchors_selected_occurrence_and_keeps_pending_page() {
        use crate::slideshow::{PlaybackPreview, PreviewPhoto};
        let photo = |name: &str, offset: i32| PreviewPhoto {
            root: PathBuf::from("root"),
            path: PathBuf::from(name),
            position: if name == "dup" { 3 } else { 7 },
            offset,
        };
        let old = Arc::new(PlaybackPreview {
            photos: vec![
                photo("dup", -3),
                photo("other", -2),
                photo("dup", -1),
                photo("other", 0),
                photo("dup", 1),
            ],
            current_index: 3,
            truncated: false,
        });
        let mut state = State::default();
        state.replace_playback(old, 1);
        state.selection = Some(4);
        state.strip_offset = 244.0;
        state.begin_playback();
        assert_eq!(state.page.as_ref().unwrap().total, 5);
        assert_eq!(state.strip_offset, 244.0);
        let new = Arc::new(PlaybackPreview {
            photos: vec![photo("other", -1), photo("dup", 0), photo("other", 1)],
            current_index: 1,
            truncated: false,
        });
        state.replace_playback(new, 2);
        assert_eq!(state.strip_shift, -3);
        assert_eq!(state.selection, Some(1));
    }
    #[test]
    fn strip_clicks_on_either_side_of_center_stay_in_place_during_a_preview_refresh() {
        use crate::slideshow::{PlaybackPreview, PreviewPhoto};

        const STEP: f32 = 122.0;
        let path = |position| PathBuf::from(format!("photo-{position}.jpg"));
        let preview = |first: u64, current: u64| {
            Arc::new(PlaybackPreview {
                photos: (first..first + 50)
                    .map(|position| PreviewPhoto {
                        root: PathBuf::from("root"),
                        path: path(position),
                        position,
                        offset: position as i32 - current as i32,
                    })
                    .collect(),
                current_index: (current - first) as usize,
                truncated: false,
            })
        };

        for width in [640.0, 1100.0] {
            for context in [Context::Folder, Context::Favorites, Context::Playback] {
                let playback = context == Context::Playback;
                let ctx = egui::Context::default();
                let policy = Arc::new(unlocked());
                let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 550.0));
                let mut state = State::default();
                state.replace_playback(preview(0, 20), 1);
                state.context = context;
                if !playback {
                    let page = state.page.as_mut().unwrap();
                    for item in &mut page.items {
                        item.playback = None;
                    }
                    let paths = Arc::new((0..50).map(path).collect());
                    state.source = Some(if context == Context::Favorites {
                        Source::Favorites(paths)
                    } else {
                        Source::Paths(paths)
                    });
                }
                let render = |state: &mut State, events| {
                    let mut chosen = None;
                    let mut output = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(bounds),
                            events,
                            ..Default::default()
                        },
                        |ui| {
                            chosen = state
                                .show(ui.ctx(), &policy, None, false, false, bounds, false)
                                .0;
                        },
                    );
                    output.textures_delta.clear();
                    chosen
                };
                for _ in 0..3 {
                    render(&mut state, vec![]);
                }
                let start_offset = state.strip_offset;
                for (round, position) in [21_u64, 19, 20].into_iter().enumerate() {
                    let old_index = state
                        .page
                        .as_ref()
                        .unwrap()
                        .items
                        .iter()
                        .find(|item| item.path == path(position))
                        .unwrap()
                        .index;
                    let star = ctx
                        .data(|d| {
                            d.get_temp::<egui::Rect>(egui::Id::unique((
                                "gallery-star-test-rect",
                                old_index,
                                false,
                            )))
                        })
                        .unwrap();
                    let point = star.center() + egui::vec2(-36.0, 35.0);
                    let previous_screen_x = old_index as f32 * STEP - state.strip_offset;
                    let mut chosen = None;
                    for pressed in [true, false] {
                        chosen = render(
                            &mut state,
                            vec![
                                egui::Event::PointerMoved(point),
                                egui::Event::PointerButton {
                                    pos: point,
                                    button: egui::PointerButton::Primary,
                                    pressed,
                                    modifiers: egui::Modifiers::NONE,
                                },
                            ],
                        );
                    }
                    assert_eq!(chosen.unwrap().path, path(position));
                    render(&mut state, vec![]);
                    if playback {
                        let first = round as u64 + 1;
                        state.begin_playback();
                        state.replace_playback(preview(first, position), round as u64 + 2);
                    } else {
                        state.set_current(Some(&path(position)));
                    }
                    for _ in 0..4 {
                        render(&mut state, vec![]);
                    }
                    let new_index = state.selection.unwrap();
                    let new_screen_x = new_index as f32 * STEP - state.strip_offset;
                    assert!(
                        (new_screen_x - previous_screen_x).abs() < 1.0,
                        "center click moved {position}: {width}px, playback={playback}, {previous_screen_x} -> {new_screen_x}",
                    );
                    assert!(state.strip_target_offset.is_none());
                }
                let expected_delta = if playback { -3.0 * STEP } else { 0.0 };
                assert!((state.strip_offset - start_offset - expected_delta).abs() < 1.0);
            }
        }
    }

    #[test]
    fn playback_strip_rebases_to_shared_cards_when_the_new_photo_was_not_in_the_old_preview() {
        use crate::slideshow::{PlaybackPreview, PreviewPhoto};
        let preview = |start: u64, current_index| {
            Arc::new(PlaybackPreview {
                photos: (0..5)
                    .map(|index| {
                        let position = start + index;
                        let root = PathBuf::from(format!("source-{}", position % 3));
                        PreviewPhoto {
                            path: root.join(format!("{position}.jpg")),
                            root,
                            position,
                            offset: index as i32 - current_index as i32,
                        }
                    })
                    .collect(),
                current_index,
                truncated: false,
            })
        };
        let mut state = State::default();
        state.replace_playback(preview(0, 3), 1);
        state.strip_snap = false;
        state.strip_offset = 200.0;
        state.strip_target_offset = Some(210.0);
        state.strip_velocity = 40.0;

        state.replace_playback(preview(1, 4), 2);

        assert!(!state.strip_snap);
        assert_eq!(state.strip_shift, -1);
        assert_eq!(state.strip_offset, 200.0);
        assert_eq!(state.strip_target_offset, Some(210.0));
        assert_eq!(state.strip_velocity, 40.0);
    }

    #[test]
    fn playback_grid_discards_unrendered_strip_rebase() {
        use crate::slideshow::{PlaybackPreview, PreviewPhoto};
        let photo = PreviewPhoto {
            root: PathBuf::from("root"),
            path: PathBuf::from("photo.jpg"),
            position: 0,
            offset: 0,
        };
        let mut state = State::default();
        state.replace_playback(
            Arc::new(PlaybackPreview {
                photos: vec![photo],
                current_index: 0,
                truncated: false,
            }),
            1,
        );
        state.strip_shift = -30;
        state.start_playback_grid();
        assert_eq!(state.strip_shift, 0);
    }
    #[test]
    fn playback_grid_cannot_scroll_above_the_first_photo() {
        use crate::slideshow::{PlaybackPreview, PreviewPhoto};
        let make_photo = |offset: i32| PreviewPhoto {
            root: PathBuf::from(format!("source-{}", offset % 3)),
            path: PathBuf::from(format!("{offset}.jpg")),
            position: offset.unsigned_abs() as u64,
            offset,
        };
        let ctx = egui::Context::default();
        let policy = Arc::new(unlocked());
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        for history in [0_u64, 5] {
            let mut state = State {
                expanded: true,
                ..Default::default()
            };
            state.replace_playback(
                Arc::new(PlaybackPreview {
                    photos: (-(history as i32)..16).map(make_photo).collect(),
                    current_index: history as usize,
                    truncated: false,
                }),
                1,
            );
            state.start_playback_grid();
            let origin = state.virtual_origin();
            assert_eq!(origin, history);
            assert_eq!(state.take_grid_demand(), Some(0));
            state.accept_grid_page(crate::library::PlaybackGridReply {
                id: 1,
                version: 1,
                start: 0,
                origin,
                known_end: 8_000,
                backward_limit: Some(history),
                items: (-(history as i32)..128).map(make_photo).collect(),
                pending: false,
                truncated: false,
                complete: true,
                error: None,
            });
            for _ in 0..4 {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        events: vec![
                            egui::Event::PointerMoved(egui::pos2(200.0, 220.0)),
                            egui::Event::MouseWheel {
                                unit: egui::MouseWheelUnit::Point,
                                delta: egui::vec2(0.0, 250.0),
                                modifiers: egui::Modifiers::NONE,
                                phase: egui::TouchPhase::Move,
                                source: egui::MouseWheelSource::Unknown,
                            },
                        ],
                        ..Default::default()
                    },
                    |ui| {
                        state.show(ui.ctx(), &policy, None, true, false, bounds, false);
                    },
                );
                output.textures_delta.clear();
            }
            let page = state.page.as_ref().unwrap();
            assert_eq!(state.virtual_origin(), history);
            assert_eq!(page.items.first().unwrap().index, 0);
            assert!(state.grid_offset <= 1.0, "offset was {}", state.grid_offset);
        }
    }

    #[test]
    fn empty_favorites_action_participates_in_keyboard_navigation() {
        let ctx = egui::Context::default();
        let policy = Arc::new(unlocked());
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0));
        let toolbar_id = std::cell::Cell::new(None);
        let mut state = State {
            context: Context::Favorites,
            source: Some(Source::Favorites(Arc::new(Vec::new()))),
            expanded: true,
            ..Default::default()
        };
        let frame = |state: &mut State, input: Option<(egui::Key, egui::Modifiers)>| {
            let events = input
                .map(|(key, modifiers)| {
                    let mut events = vec![egui::Event::ModifiersChanged(modifiers)];
                    events.extend([true, false].map(|pressed| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers,
                    }));
                    events
                })
                .unwrap_or_default();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let toolbar_focused = toolbar_id
                        .get()
                        .is_some_and(|id| ctx.memory(|memory| memory.has_focus(id)));
                    state.route_region_cycle(&ctx, toolbar_focused);
                    state.route_region_tab(&ctx, toolbar_focused);
                    let toolbar = ui.button("Toolbar");
                    toolbar_id.set(Some(toolbar.id));
                    ctx.data_mut(|d| {
                        d.insert_temp(
                            egui::Id::unique("header-keyboard-buttons"),
                            vec![toolbar.id],
                        )
                    });
                    if toolbar.has_focus() {
                        ctx.memory_mut(|memory| {
                            memory.set_focus_lock_filter(
                                toolbar.id,
                                egui::EventFilter {
                                    tab: true,
                                    ..Default::default()
                                },
                            );
                        });
                    }
                    state.show(&ctx, &policy, None, true, false, bounds, false);
                },
            );
            output.textures_delta.clear();
        };
        for _ in 0..3 {
            frame(&mut state, None);
        }
        let toolbar = toolbar_id.get().unwrap();
        let (button, _) = state.empty_favorites_action().unwrap();
        ctx.memory_mut(|m| m.request_focus(toolbar));
        frame(&mut state, None);
        for key in [egui::Key::Tab, egui::Key::F6] {
            for _ in 0..8 {
                frame(&mut state, Some((key, egui::Modifiers::NONE)));
                if ctx.memory(|m| m.has_focus(button)) {
                    break;
                }
            }
            assert!(
                ctx.memory(|m| m.has_focus(button)),
                "{key:?} enters content"
            );
            for _ in 0..8 {
                frame(&mut state, Some((key, egui::Modifiers::SHIFT)));
                if ctx.memory(|m| m.has_focus(toolbar)) {
                    break;
                }
            }
            assert!(
                ctx.memory(|m| m.has_focus(toolbar)),
                "Shift+{key:?} returns to toolbar"
            );
        }
        for _ in 0..8 {
            frame(&mut state, Some((egui::Key::F6, egui::Modifiers::NONE)));
            if ctx.memory(|m| m.has_focus(button)) {
                break;
            }
        }
        frame(&mut state, Some((egui::Key::Enter, egui::Modifiers::NONE)));
        assert!(state.favorites_open_folder_requested);
    }

    #[test]
    fn tab_cycles_regions_without_changing_selected_photo() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().canonicalize().unwrap();
        let ctx = egui::Context::default();
        let policy = Arc::new(unlocked());
        // Region traversal is independent of the asynchronous page worker;
        // keep a populated page so CPU scheduling cannot determine whether
        // the selected thumbnail exists when the focus assertion runs.
        let mut state = State::visual_fixture(&ctx, policy.clone(), folder);
        state.folder_tree.as_mut().unwrap().open = false;
        state.selection = Some(2);
        state.focus_selection = true;
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0));
        let header_id = std::cell::Cell::new(None);
        let frame = |state: &mut State, tab: Option<bool>| {
            let mods = if tab == Some(true) {
                egui::Modifiers::SHIFT
            } else {
                egui::Modifiers::NONE
            };
            let events = tab
                .map(|_| {
                    vec![
                        egui::Event::ModifiersChanged(mods),
                        egui::Event::Key {
                            key: egui::Key::Tab,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: mods,
                        },
                        egui::Event::Key {
                            key: egui::Key::Tab,
                            physical_key: None,
                            pressed: false,
                            repeat: false,
                            modifiers: mods,
                        },
                    ]
                })
                .unwrap_or_default();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let header_focused = header_id
                        .get()
                        .is_some_and(|id| ui.ctx().memory(|memory| memory.has_focus(id)));
                    state.route_region_tab(ui.ctx(), header_focused);
                    let header = ui.button("Toolbar");
                    header_id.set(Some(header.id));
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(egui::Id::unique("header-keyboard-buttons"), vec![header.id])
                    });
                    if state.take_toolbar_focus() {
                        header.request_focus();
                        ui.ctx()
                            .memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
                    }
                    if header.has_focus() {
                        ui.ctx().memory_mut(|memory| {
                            memory.set_focus_lock_filter(
                                header.id,
                                egui::EventFilter {
                                    tab: true,
                                    ..Default::default()
                                },
                            )
                        });
                    }
                    state.show(ui.ctx(), &policy, None, true, false, bounds, false);
                },
            );
            output.textures_delta.clear();
        };
        for _ in 0..4 {
            frame(&mut state, None);
        }
        assert!(state.has_item_focus());
        frame(&mut state, Some(false));
        assert!(
            ctx.memory(|m| m.has_focus(header_id.get().unwrap())),
            "grid Tab enters toolbar"
        );
        frame(&mut state, Some(false));
        assert!(
            state.header_navigation.has_focus(&ctx),
            "toolbar Tab enters gallery header"
        );
        for _ in 0..20 {
            if state.has_item_focus() {
                break;
            }
            frame(&mut state, Some(false));
        }
        assert!(
            state.has_item_focus(),
            "header Tab skips the closed sidebar and reaches grid"
        );
        assert_eq!(state.selection, Some(2));
        frame(&mut state, Some(true));
        assert!(
            state.header_navigation.has_focus(&ctx),
            "reverse Tab enters the last header control"
        );
        for _ in 0..20 {
            if ctx.memory(|m| m.has_focus(header_id.get().unwrap())) {
                break;
            }
            frame(&mut state, Some(true));
        }
        assert!(ctx.memory(|m| m.has_focus(header_id.get().unwrap())));
        frame(&mut state, Some(true));
        assert!(state.has_item_focus());
        assert_eq!(state.selection, Some(2));
    }

    #[test]
    fn filmstrip_glow_keeps_contrast_at_both_brightness_extremes() {
        let edge = filmstrip_glow_color(1.0, 1.0);
        // A black background sees the original white premultiplied component.
        assert_eq!(edge.r(), glow_ring_alpha(1.0, 1.0));
        // A white background sees the dark underlay attenuate the light.
        assert!(255 - edge.a() + edge.r() < 210);
        let faded = filmstrip_glow_color(0.5, 1.0);
        assert!((i16::from(faded.a()) * 2 - i16::from(edge.a())).abs() <= 1);
        assert_eq!(filmstrip_glow_color(0.0, 1.0), egui::Color32::TRANSPARENT);
        assert_eq!(filmstrip_glow_color(1.0, 14.0), egui::Color32::TRANSPARENT);
    }

    #[test]
    fn filmstrip_selected_glow_fades_and_tracks_frame_through_rebase() {
        use crate::slideshow::{PlaybackPreview, PreviewPhoto};
        for width in [500.0, 1024.0] {
            let ctx = egui::Context::default();
            let policy = Arc::new(unlocked());
            let mut state = State::default();
            let snapshot = |current: u64| {
                Arc::new(PlaybackPreview {
                    photos: (0..81)
                        .map(|index| PreviewPhoto {
                            root: PathBuf::from("root"),
                            path: PathBuf::from(format!("{}.jpg", current + index - 40)),
                            position: current + index - 40,
                            offset: index as i32 - 40,
                        })
                        .collect(),
                    current_index: 40,
                    truncated: false,
                })
            };
            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 768.0));
            let mut time = 0.0;
            let mut frame = |state: &mut State| {
                time += 0.05;
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        time: Some(time),
                        ..Default::default()
                    },
                    |ui| {
                        state.show(ui.ctx(), &policy, None, false, false, bounds, false);
                    },
                );
                output.textures_delta.clear();
            };
            state.replace_playback(snapshot(100), 1);
            for _ in 0..30 {
                frame(&mut state);
            }
            let old = state
                .glow
                .slots
                .iter()
                .find(|slot| slot.key.path == std::path::Path::new("100.jpg"))
                .unwrap();
            assert!(old.alpha > 0.99);
            assert_eq!(Some(old.rect), state.selection_frame);
            state.replace_playback(snapshot(101), 2);
            let mut saw_crossfade = false;
            let mut saw_fade_out = false;
            for _ in 0..30 {
                frame(&mut state);
                if let Some(old) = state
                    .glow
                    .slots
                    .iter()
                    .find(|slot| slot.key.path == std::path::Path::new("100.jpg"))
                {
                    saw_fade_out |= old.alpha > 0.0 && old.alpha < 1.0;
                }
                if let Some(new) = state
                    .glow
                    .slots
                    .iter()
                    .find(|slot| slot.key.path == std::path::Path::new("101.jpg"))
                {
                    assert_eq!(Some(new.rect), state.selection_frame);
                    saw_crossfade |= new.alpha < 1.0;
                }
            }
            let new = state
                .glow
                .slots
                .iter()
                .find(|slot| slot.key.path == std::path::Path::new("101.jpg"))
                .unwrap();
            assert!(saw_crossfade && saw_fade_out && new.alpha > 0.99);
            assert!(
                !state
                    .glow
                    .slots
                    .iter()
                    .any(|slot| slot.key.path == std::path::Path::new("100.jpg"))
            );
            assert_eq!(Some(new.rect), state.selection_frame);
        }
    }

    #[test]
    fn gallery_and_strip_show_scrollbars_without_hover_only_when_needed() {
        for expanded in [false, true] {
            for total in [0, 1, 240] {
                let ctx = egui::Context::default();
                let marker = egui::Color32::from_rgb(31, 172, 219);
                for theme in [egui::Theme::Dark, egui::Theme::Light] {
                    ctx.style_mut_of(theme, |s| {
                        s.visuals.widgets.inactive.bg_fill = marker;
                        s.visuals.widgets.inactive.fg_stroke.color = marker;
                    });
                }
                let policy = Arc::new(unlocked());
                let mut state =
                    State::visual_fixture(&ctx, policy.clone(), PathBuf::from("synthetic"));
                state.expanded = expanded;
                state.was_expanded = expanded;
                state.folder_tree.as_mut().unwrap().open = false;
                let items = state.page.as_ref().unwrap().items.clone();
                state.page.as_mut().unwrap().items = (0..total)
                    .map(|index| {
                        let mut item = items[index as usize % items.len()].clone();
                        item.index = index;
                        item
                    })
                    .collect();
                state.page.as_mut().unwrap().total = total;
                let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
                let mut bars = 0;
                for frame in 0..10 {
                    let mut out = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(bounds),
                            time: Some(1.0 + frame as f64 * 0.1),
                            ..Default::default()
                        },
                        |ui| {
                            state.show(ui.ctx(), &policy, None, true, false, bounds, false);
                        },
                    );
                    let handle = if expanded {
                        marker.gamma_multiply(0.85)
                    } else {
                        marker
                    };
                    bars = out.shapes.iter().filter(|shape| matches!(&shape.shape, egui::Shape::Rect(r)
                        if r.fill == handle && if expanded { r.rect.width() <= 12.0 && r.rect.height() > 1.0 && r.rect.right() > bounds.right() - 20.0 }
                        else { r.rect.height() <= 12.0 && r.rect.width() > 1.0 && r.rect.bottom() > bounds.bottom() - STRIP_HEIGHT })).count();
                    out.textures_delta.clear();
                }
                assert_eq!(
                    bars > 0,
                    total == 240,
                    "expanded={expanded}, total={total}, bars={bars}"
                );
            }
        }
    }

    #[test]
    fn filmstrip_scrollbar_remains_visible_during_navigation_without_hover() {
        use crate::slideshow::{PlaybackPreview, PreviewPhoto};
        let ctx = egui::Context::default();
        let marker = egui::Color32::from_rgb(31, 172, 219);
        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            ctx.style_mut_of(theme, |style| {
                style.visuals.widgets.inactive.bg_fill = marker;
                style.visuals.widgets.inactive.fg_stroke.color = marker;
            });
        }
        let policy = Arc::new(unlocked());
        let (tx, _commands) = mpsc::channel();
        let (_send, rx) = mpsc::channel();
        let mut state = State {
            worker: Some(Worker {
                tx,
                rx,
                cancel: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            }),
            ..Default::default()
        };
        let snapshot = |current: i32| {
            Arc::new(PlaybackPreview {
                photos: (-40..=40)
                    .map(|offset| PreviewPhoto {
                        root: PathBuf::from("root"),
                        path: PathBuf::from(format!("{}.jpg", current + offset)),
                        position: (current + offset) as u64,
                        offset,
                    })
                    .collect(),
                current_index: 40,
                truncated: false,
            })
        };
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0));
        let mut clock = 0.0;
        for current in [100, 101, 100] {
            state.replace_playback(snapshot(current), current as u64);
            for frame in 0..30 {
                clock += 0.1;
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        time: Some(clock),
                        ..Default::default()
                    },
                    |ui| {
                        state.show(ui.ctx(), &policy, None, false, false, bounds, false);
                    },
                );
                output.textures_delta.clear();
                if frame > 0 {
                    let bars: Vec<_> = output
                        .shapes
                        .iter()
                        .filter_map(|shape| match &shape.shape {
                            egui::Shape::Rect(rect)
                                if rect.fill == marker
                                    && rect.rect.bottom() > bounds.bottom() - STRIP_HEIGHT
                                    && rect.rect.height() > 1.0
                                    && rect.rect.height() <= 11.0 =>
                            {
                                Some(rect.rect)
                            }
                            _ => None,
                        })
                        .collect();
                    assert!(
                        !bars.is_empty(),
                        "visible scrollbar handle missing with current={current}, shapes={:?}",
                        output
                            .shapes
                            .iter()
                            .filter_map(|s| match &s.shape {
                                egui::Shape::Rect(r)
                                    if r.rect.bottom() > bounds.bottom() - STRIP_HEIGHT =>
                                    Some((r.rect, r.fill)),
                                _ => None,
                            })
                            .collect::<Vec<_>>()
                    );
                    assert!(bars.iter().all(|bar| bar.bottom() <= bounds.bottom() + 0.1));
                    let thumbnail = state.selection_frame.expect("selected thumbnail");
                    assert!(
                        bars.iter().any(|bar| bar.top() - thumbnail.bottom() >= 4.9),
                        "bar needs clearance below thumbnails: bars={bars:?}, thumbnail={thumbnail:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn large_strip_scroll_settles_without_idle_oscillation() {
        let temp = tempfile::tempdir().unwrap();
        for dpi in [1.0, 1.5] {
            for selected in [0_u64, 65_710, 131_420] {
                let ctx = egui::Context::default();
                ctx.set_pixels_per_point(dpi);
                let policy = Arc::new(unlocked());
                let mut state =
                    State::visual_fixture(&ctx, policy.clone(), temp.path().to_path_buf());
                let total = 131_421;
                let first = selected.saturating_sub(40);
                let items: Vec<Item> = (first..(selected + 41).min(total))
                    .map(|index| Item {
                        index,
                        path: temp.path().join(format!("photo-{index}.jpg")),
                        root: None,
                        source_position: index,
                        playback: None,
                    })
                    .collect();
                let current = temp.path().join(format!("photo-{selected}.jpg"));
                state.expanded = false;
                state.was_expanded = false;
                state.page = Some(Page {
                    groups: None,
                    generation: 0,
                    start: first,
                    total,
                    current: Some(selected),
                    items,
                    unavailable: 0,
                });
                state.selection = Some(selected);
                state.strip_snap = false;
                state.center = false;
                let target = strip_target(
                    0.0,
                    Some(selected),
                    total,
                    122.0,
                    112.0,
                    2560.0,
                    false,
                    true,
                );
                state.strip_offset = (target - 300.0).max(0.0);
                state.strip_target_offset = Some(target);
                let bounds =
                    egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(2560.0, 1440.0));
                let mut offsets = Vec::new();
                let mut frames = Vec::new();
                for frame in 0..300 {
                    let mut out = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(bounds),
                            time: Some(frame as f64 / 60.0),
                            ..Default::default()
                        },
                        |ui| {
                            state.show(
                                ui.ctx(),
                                &policy,
                                Some(current.clone()),
                                false,
                                false,
                                bounds,
                                false,
                            );
                        },
                    );
                    out.textures_delta.clear();
                    if frame >= 200 {
                        offsets.push(state.strip_offset);
                        if let Some(rect) = state.selection_frame {
                            frames.push(rect.center().x);
                        }
                    }
                }
                let spread = |v: &[f32]| {
                    v.iter().copied().fold(f32::NEG_INFINITY, f32::max)
                        - v.iter().copied().fold(f32::INFINITY, f32::min)
                };
                assert!(!frames.is_empty(), "selection frame missing for {selected}");
                assert!(
                    spread(&offsets) < 0.5
                        && spread(&frames) < 0.5
                        && state.strip_target_offset.is_none(),
                    "dpi={dpi} selection={selected} offsets={} frames={} offset={} target={:?} velocity={}",
                    spread(&offsets),
                    spread(&frames),
                    state.strip_offset,
                    state.strip_target_offset,
                    state.strip_velocity
                );
            }
        }
    }

    #[test]
    fn grid_to_strip_places_current_card_immediately_without_old_motion() {
        let temp = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let policy = Arc::new(unlocked());
        let mut state = State::visual_fixture(&ctx, policy.clone(), temp.path().to_path_buf());
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0));
        let render = |state: &mut State, current: Option<PathBuf>| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                |ui| {
                    state.show(
                        ui.ctx(),
                        &policy,
                        current.clone(),
                        false,
                        true,
                        bounds,
                        false,
                    );
                },
            );
            out.textures_delta.clear();
        };
        render(&mut state, None);
        state.expanded = false;
        state.strip_offset = 9000.0;
        state.strip_target_offset = Some(8000.0);
        state.strip_velocity = 500.0;
        let current = temp.path().join("photo-20.jpg");
        render(&mut state, Some(current));
        let expected = strip_target(
            0.0,
            Some(20),
            state.page.as_ref().unwrap().total,
            122.0,
            112.0,
            state.strip_rect.unwrap().width(),
            false,
            true,
        );
        assert!(
            (state.strip_offset - expected).abs() < 1.0,
            "initial placement must be final on first strip frame"
        );
        assert!(state.strip_target_offset.is_none());
        assert_eq!(state.strip_velocity, 0.0);
    }

    #[test]
    fn unrelated_playback_preview_snaps_to_current_without_old_strip_motion() {
        use crate::slideshow::{PlaybackPreview, PreviewPhoto};
        for from_grid in [false, true] {
            let ctx = egui::Context::default();
            let policy = Arc::new(unlocked());
            let snapshot = |base: u64| {
                Arc::new(PlaybackPreview {
                    photos: (0..81)
                        .map(|n| PreviewPhoto {
                            root: PathBuf::from("root"),
                            path: PathBuf::from(format!("{}.jpg", base + n)),
                            position: base + n,
                            offset: n as i32 - 40,
                        })
                        .collect(),
                    current_index: 40,
                    truncated: false,
                })
            };
            let mut state = State::default();
            state.replace_playback(snapshot(0), 1);
            state.strip_offset = 8000.0;
            state.strip_target_offset = Some(8500.0);
            state.strip_velocity = 100.0;
            if from_grid {
                state.start_playback_grid();
            }
            state.replace_playback(snapshot(1000), 2);
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1024.0, 768.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    state.show(
                        ui.ctx(),
                        &policy,
                        None,
                        false,
                        false,
                        ui.ctx().content_rect(),
                        false,
                    );
                },
            );
            output.textures_delta.clear();
            let expected = strip_target(
                0.0,
                Some(40),
                81,
                122.0,
                112.0,
                state.strip_rect.unwrap().width(),
                false,
                true,
            );
            assert!(
                (state.strip_offset - expected).abs() < 1.0,
                "from_grid={from_grid}, actual={}, expected={expected}",
                state.strip_offset
            );
            assert!(state.strip_target_offset.is_none());
            assert_eq!(state.strip_velocity, 0.0);
        }
    }
    #[test]
    fn playback_rebase_preserves_visible_position_and_frame_at_four_k() {
        use crate::slideshow::{PlaybackPreview, PreviewPhoto};
        let ctx = egui::Context::default();
        let policy = Arc::new(unlocked());
        let (tx, _commands) = mpsc::channel();
        let (_send, rx) = mpsc::channel();
        let mut state = State {
            worker: Some(Worker {
                tx,
                rx,
                cancel: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            }),
            ..Default::default()
        };
        let snapshot = |current: i32, before: i32, after: i32| {
            Arc::new(PlaybackPreview {
                photos: (-before..=after)
                    .map(|offset| PreviewPhoto {
                        root: PathBuf::from("root"),
                        path: PathBuf::from(format!("{}.jpg", current + offset)),
                        position: (current + offset) as u64,
                        offset,
                    })
                    .collect(),
                current_index: before as usize,
                truncated: false,
            })
        };
        let render = |state: &mut State| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(3840.0, 2160.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    state.show(
                        ui.ctx(),
                        &policy,
                        None,
                        false,
                        false,
                        ui.ctx().content_rect(),
                        false,
                    );
                },
            );
            output.textures_delta.clear();
        };
        state.replace_playback(snapshot(100, 40, 40), 1);
        for _ in 0..150 {
            render(&mut state);
        }
        assert!(state.strip_offset > 1000.0);
        let old_offset = state.strip_offset;
        let old_frame = state.selection_frame.unwrap();
        state.begin_playback();
        assert!(state.hold_playback_prefixes());
        // The viewer skips these intermediate worker responses during a refresh.
        for radius in [8, 16] {
            let prefix = snapshot(101, radius, radius);
            if !state.hold_playback_prefixes() {
                state.replace_playback(prefix, 2);
            }
            render(&mut state);
            assert!(
                (state.strip_offset - old_offset).abs() < 0.1,
                "prefix clamped the 4K strip"
            );
        }
        state.replace_playback(snapshot(101, 40, 40), 2);
        assert_eq!(state.strip_shift, -1);
        render(&mut state);
        let physical_old_delta = (39.0 * 122.0 - state.strip_offset) - (40.0 * 122.0 - old_offset);
        assert!(
            physical_old_delta.abs() < 15.0,
            "unexpected physical travel: {physical_old_delta}"
        );
        let frame_delta = state.selection_frame.unwrap().center().x - old_frame.center().x;
        assert!(frame_delta.abs() < 122.0, "frame jumped: {frame_delta}");
        assert!(state.strip_velocity.is_finite());
        // Navigate again while the first spring is still moving.
        assert_ne!(state.strip_velocity, 0.0);
        let offset_in_motion = state.strip_offset;
        state.begin_playback();
        state.replace_playback(snapshot(102, 40, 40), 3);
        render(&mut state);
        let second_physical_delta =
            (39.0 * 122.0 - state.strip_offset) - (40.0 * 122.0 - offset_in_motion);
        assert!(
            second_physical_delta.abs() < 40.0,
            "second step jumped: {second_physical_delta}"
        );
        for _ in 0..200 {
            render(&mut state);
        }
        let total_physical_delta =
            (38.0 * 122.0 - state.strip_offset) - (40.0 * 122.0 - old_offset);
        assert!(
            (total_physical_delta + 244.0).abs() < 1.0,
            "settled movement: {total_physical_delta}"
        );
    }
    #[test]
    fn hidden_strip_does_not_start_collection_wide_private_favorites_resolution() {
        let ctx = egui::Context::default();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![PathBuf::from("private")],
            unlocked: false,
        }));
        let mut state = State {
            source: Some(Source::Favorites(Arc::new(vec![PathBuf::from(
                r"\\sleeping\share\photo.jpg",
            )]))),
            ..Default::default()
        };
        state.prewarm_strip(&ctx, &policy, None, 1280.0);
        assert!(state.favorite_verifier.is_none());
        assert!(state.thumbnails.is_none());
        assert!(state.worker.is_none());
    }

    #[test]
    fn hidden_strip_prewarms_a_bounded_neighborhood_in_priority_order() {
        let ctx = egui::Context::default();
        let policy = Arc::new(unlocked());
        let paths: Vec<_> = (0..100)
            .map(|i| PathBuf::from(format!("photo-{i}.jpg")))
            .collect();
        let mut state = State {
            source: Some(Source::Paths(Arc::new(paths.clone()))),
            requested: Some((0, 1)),
            page: Some(Page {
                groups: None,
                generation: 0,
                start: 0,
                total: 100,
                current: Some(50),
                unavailable: 0,
                items: paths
                    .iter()
                    .enumerate()
                    .map(|(i, path)| Item {
                        index: i as u64,
                        path: path.clone(),
                        root: None,
                        source_position: i as u64,
                        playback: None,
                    })
                    .collect(),
            }),
            ..Default::default()
        };
        state.prewarm_strip(&ctx, &policy, Some(paths[50].clone()), 610.0);
        assert_eq!(state.thumb_batch[0].0, paths[50]);
        assert_eq!(state.thumb_batch[1].0, paths[51]);
        assert_eq!(state.thumb_batch[2].0, paths[49]);
        assert!(state.thumb_batch.len() <= 39);
        assert!(
            state
                .thumb_batch
                .iter()
                .all(|(path, size)| paths[32..69].contains(path) && *size == 112)
        );
    }

    #[test]
    fn playback_window_keeps_textures_and_aligns_current_and_offsets() {
        use crate::slideshow::{PlaybackPreview, PreviewPhoto};
        let ctx = egui::Context::default();
        let policy = unlocked();
        let root = PathBuf::from("source");
        let photo = |name: &str, offset| PreviewPhoto {
            path: root.join(name),
            root: root.clone(),
            position: (offset + 2) as u64,
            offset,
        };
        let a = photo("a.jpg", -1);
        let b = photo("b.jpg", 0);
        let c = photo("c.jpg", 1);
        let snapshot = Arc::new(PlaybackPreview {
            photos: vec![a.clone(), b.clone(), c.clone()],
            current_index: 1,
            truncated: false,
        });
        let mut state = State {
            generation: 2,
            ..Default::default()
        };
        state.insert_texture(
            b.path.clone(),
            ctx.load_texture(
                "test-playback",
                egui::ColorImage::filled([1, 1], egui::Color32::WHITE),
                egui::TextureOptions::LINEAR,
            ),
        );
        state.replace_playback(snapshot.clone(), 41);
        assert!(state.textures.contains_key(&b.path));
        assert!(state.is_playback());
        let req = request(state.source.clone().unwrap(), Some(b.path.clone()), 0, 1);
        let mut opened = OpenGallery::open(&req, &policy, &|| false).unwrap();
        let page = opened.page(&req, &policy).unwrap();
        assert_eq!(page.current, Some(1));
        assert_eq!(page.items.len(), 3);
        let pick = page.items[2].playback.as_ref().unwrap();
        assert_eq!(
            (
                pick.version,
                &pick.current.path,
                &pick.target.path,
                pick.target.offset
            ),
            (41, &b.path, &c.path, 1)
        );
        state.begin_playback();
        assert!(state.playback_pending);
        assert!(state.page.is_some());
        assert!(state.textures.contains_key(&b.path));
        assert!(state.key(&ctx).is_none());
        let next = Arc::new(PlaybackPreview {
            photos: vec![
                PreviewPhoto {
                    offset: -1,
                    ..b.clone()
                },
                PreviewPhoto {
                    offset: 0,
                    ..c.clone()
                },
            ],
            current_index: 1,
            truncated: false,
        });
        state.replace_playback(next, 42);
        assert!(!state.playback_pending);
        assert!(state.textures.contains_key(&b.path));
        assert_eq!(state.selection, Some(1));
        assert!(state.center);
    }
    #[test]
    fn thumbnail_lru_preserves_revisited_textures_and_evicts_hidden_oldest() {
        let ctx = egui::Context::default();
        let mut state = State::default();
        let image = egui::ColorImage::filled([2048, 2048], egui::Color32::WHITE);
        let paths: Vec<_> = (0..7).map(|i| PathBuf::from(format!("{i}.jpg"))).collect();
        for path in &paths[..6] {
            assert!(state.admit_texture(&ctx, path.clone(), 512, &image));
        }
        let original = state.textures[&paths[0]].id();
        // Grid -> strip -> grid: a cached texture is still available with the same ID.
        state.set_thumb_batch(vec![(paths[1].clone(), 512)]);
        state.set_thumb_batch(vec![(paths[0].clone(), 512)]);
        assert_eq!(state.textures[&paths[0]].id(), original);
        assert!(state.missing_thumbnails().is_empty());
        assert!(state.admit_texture(&ctx, paths[6].clone(), 512, &image));
        assert!(!state.textures.contains_key(&paths[2]));
        assert!(state.textures.contains_key(&paths[0]));
        assert!(state.textures.contains_key(&paths[1]));
        assert!(!state.texture_sizes.contains_key(&paths[2]));
        assert!(!state.texture_arrivals.contains_key(&paths[2]));
        assert!(!state.texture_recency.contains_key(&paths[2]));
        state.stage_deleted(&paths[0]);
        assert!(!state.textures.contains_key(&paths[0]));
        assert!(!state.texture_recency.contains_key(&paths[0]));
        state.invalidate();
        assert!(state.textures.is_empty());
        assert!(state.texture_sizes.is_empty());
        assert!(state.texture_arrivals.is_empty());
        assert!(state.texture_recency.is_empty());
    }

    #[test]
    fn texture_accounting_survives_replacement_duplicate_cards_and_invalidation() {
        let ctx = egui::Context::default();
        let a = PathBuf::from("a.jpg");
        let b = PathBuf::from("b.jpg");
        let mut state = State {
            cache_budget: 40,
            ..Default::default()
        };
        let small = egui::ColorImage::filled([2, 2], egui::Color32::WHITE);
        let large = egui::ColorImage::filled([3, 3], egui::Color32::WHITE);
        assert!(state.admit_texture(&ctx, a.clone(), 2, &small));
        assert!(state.admit_texture(&ctx, b.clone(), 2, &small));
        let batch = vec![(a.clone(), 3), (a.clone(), 3)];
        assert!(state.set_thumb_batch(batch.clone()));
        assert_eq!((state.texture_bytes, state.active_bytes), (32, 16));
        let clock = state.texture_clock;
        assert!(!state.set_thumb_batch(batch));
        assert_eq!(state.texture_clock, clock);
        assert!(!state.admit_texture(&ctx, b.clone(), 3, &large));
        assert_eq!((state.texture_bytes, state.active_bytes), (32, 16));
        assert!(state.admit_texture(&ctx, a.clone(), 3, &large));
        assert_eq!((state.texture_bytes, state.active_bytes), (36, 36));
        assert_eq!(state.texture_lru.len(), 1);
        assert!(!state.textures.contains_key(&b));
        state.invalidate_photo_thumbnail(&a);
        assert_eq!((state.texture_bytes, state.active_bytes), (0, 0));
        assert!(state.texture_lru.is_empty());
        assert!(state.active_thumbnails.is_empty());
    }

    #[test]
    fn thumbnail_admission_keeps_active_entries_and_does_not_evict_on_failure() {
        let ctx = egui::Context::default();
        let mut state = State::default();
        let image = egui::ColorImage::filled([2048, 2048], egui::Color32::WHITE);
        let paths: Vec<_> = (0..7).map(|i| PathBuf::from(format!("{i}.jpg"))).collect();
        for path in &paths[..6] {
            assert!(state.admit_texture(&ctx, path.clone(), 512, &image));
        }
        state.set_thumb_batch(paths[..6].iter().cloned().map(|p| (p, 512)).collect());
        assert!(!state.admit_texture(&ctx, paths[6].clone(), 512, &image));
        assert_eq!(state.textures.len(), 6);
        state.set_thumb_batch(paths[..5].iter().cloned().map(|p| (p, 512)).collect());
        assert!(state.admit_texture(&ctx, paths[6].clone(), 512, &image));
        assert!(!state.textures.contains_key(&paths[5]));
        assert!(!state.failed_thumbnails.contains(&paths[6]));
    }

    #[test]
    fn deferred_thumbnail_is_retried_only_when_budget_increases() {
        let mut state = State::default();
        let path = PathBuf::from("deferred.jpg");
        state.set_thumb_batch(vec![(path.clone(), 64)]);
        state.cache_budget = 100;
        state.deferred_thumbnails.insert(path.clone(), 100);
        assert!(!state.retry_deferred_thumbnails());
        assert!(state.missing_thumbnails().is_empty());
        state.cache_budget = 200;
        assert!(state.retry_deferred_thumbnails());
        assert_eq!(state.missing_thumbnails(), vec![(path.clone(), 64)]);
        let pixels = egui::ColorImage::filled([5, 5], egui::Color32::WHITE);
        assert!(state.admit_texture(&egui::Context::default(), path.clone(), 64, &pixels));
        assert!(state.textures.contains_key(&path));
        assert!(state.missing_thumbnails().is_empty());
        assert!(!state.retry_deferred_thumbnails());
    }

    #[test]
    fn stale_replies_are_discarded_and_current_change_keeps_textures() {
        let ctx = egui::Context::default();
        let policy = Arc::new(unlocked());
        let (requests, _) = mpsc::channel::<Work>();
        let (send, rx) = mpsc::channel();
        let mut state = State {
            generation: 5,
            revision: 8,
            worker: Some(Worker {
                tx: requests,
                rx,
                cancel: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            }),
            ..Default::default()
        };
        let path = PathBuf::from("retained.jpg");
        let texture = ctx.load_texture(
            "test",
            egui::ColorImage::filled([1, 1], egui::Color32::WHITE),
            egui::TextureOptions::LINEAR,
        );
        state.insert_texture(path.clone(), texture);
        let make = |generation, revision, index| Reply {
            generation,
            revision,
            prepared_pending: false,
            result: Ok(Page {
                groups: None,
                generation,
                start: 0,
                total: 10,
                current: Some(index),
                items: vec![Item {
                    index,
                    path: path.clone(),
                    root: None,
                    source_position: index,
                    playback: None,
                }],
                unavailable: 0,
            }),
        };
        send.send(make(4, 8, 1)).unwrap();
        send.send(make(5, 7, 2)).unwrap();
        send.send(make(5, 8, 3)).unwrap();
        state.poll(&ctx, &policy);
        assert_eq!(state.selection, Some(3));
        state.set_current(Some(&path));
        assert_eq!(state.selection, Some(3));
        assert!(state.textures.contains_key(&path));
        state.invalidate();
        send.send(make(5, 8, 4)).unwrap();
        state.poll(&ctx, &policy);
        assert!(state.page.is_none());
        assert!(state.textures.is_empty());
    }
    #[test]
    fn planned_grid_retains_bounded_pages_and_rejects_stale_versions() {
        use crate::slideshow::{PlaybackPreview, PreviewPhoto};
        let photo = |offset: i32| PreviewPhoto {
            root: PathBuf::from("root"),
            path: PathBuf::from(format!("{offset}.jpg")),
            position: offset as u64,
            offset,
        };
        let seed = Arc::new(PlaybackPreview {
            photos: vec![photo(0)],
            current_index: 0,
            truncated: false,
        });
        let mut state = State::default();
        let reply =
            |version, start, known_end, items, truncated| crate::library::PlaybackGridReply {
                id: 1,
                version,
                start,
                origin: 0,
                known_end,
                backward_limit: None,
                items,
                truncated,
                complete: false,
                pending: false,
                error: None,
            };
        state.replace_playback(seed, 8);
        state.start_playback_grid();
        assert_eq!(state.take_grid_demand(), Some(0));
        state.accept_grid_page(reply(7, 0, 128, (0..128).map(photo).collect(), false));
        assert!(state.page.is_none());
        for start in (0..1152).step_by(128) {
            state.accept_grid_page(reply(
                8,
                start,
                start + 128,
                (start..start + 128).map(|n| photo(n as i32)).collect(),
                false,
            ));
        }
        let page = state.page.as_ref().unwrap();
        assert_eq!(page.items.len(), (PAGE_SIZE * MIN_PLAYBACK_PAGES) as usize);
        assert_eq!(page.total, 1280);
        assert_eq!(page.current, Some(0));
        let last = page.items.last().unwrap();
        assert_eq!(last.index, 1151);
        assert_eq!(last.playback.as_ref().unwrap().version, 8);
        assert_eq!(last.playback.as_ref().unwrap().target.offset, 1151);
        state.accept_grid_page(reply(8, 1152, 1152, vec![], true));
        assert_eq!(state.page.as_ref().unwrap().total, 1152);
    }
    #[test]
    #[ignore = "real read-only thumbnail probe; run alone with explicit output"]
    fn real_recursive_thumbnail_probe() {
        use crate::{library, settings::Settings, thumbnails};
        use std::{
            collections::{HashMap, HashSet},
            sync::atomic::Ordering,
            time::{Duration, Instant},
        };
        let settings_bytes =
            std::fs::read(Settings::path()).expect("settings unavailable; aborting probe");
        let raw: serde_json::Value =
            serde_json::from_slice(&settings_bytes).expect("invalid settings; aborting probe");
        assert!(
            raw.get("privacy")
                .and_then(|v| v.get("protected_folders"))
                .and_then(|v| v.as_array())
                .is_some(),
            "privacy configuration missing; aborting probe"
        );
        let settings: Settings =
            serde_json::from_slice(&settings_bytes).expect("invalid settings; aborting probe");
        let snapshot = crate::privacy::snapshot(&settings.privacy, false);
        let policy = Arc::new(RwLock::new(snapshot));
        let root = PathBuf::from(
            std::env::var_os("ATOM_THUMB_PROBE_ROOT").expect("explicit photo root required"),
        );
        assert!(
            root.is_dir() && policy.read().unwrap().allows(&root),
            "root unavailable or protected"
        );
        let ctx = egui::Context::default();
        let worker = library::Worker::new(ctx.clone(), policy.clone());
        let scan_start = Instant::now();
        worker
            .tx
            .send((
                1,
                library::Command::OpenFolder {
                    root: root.clone(),
                    current: None,
                    recursive: true,
                    sort: library::Sort::Name,
                    descending: false,
                },
            ))
            .unwrap();
        let view = worker
            .rx
            .recv_timeout(Duration::from_secs(120))
            .expect("scan timeout")
            .result
            .expect("scan failed");
        worker
            .tx
            .send((
                2,
                library::Command::GalleryFolderSnapshot {
                    path: view.path.clone(),
                    root: Some(root.clone()),
                    recursive: true,
                    sort: library::Sort::Name,
                    descending: false,
                },
            ))
            .unwrap();
        let (_, source, locked) = worker
            .gallery_folder_rx
            .recv_timeout(Duration::from_secs(120).saturating_sub(scan_start.elapsed()))
            .expect("snapshot timeout");
        assert!(!locked);
        let Source::Paths(paths) = &source else {
            panic!("unexpected source");
        };
        assert!(!paths.is_empty() && paths.len() as u64 == view.total);
        assert!(paths.iter().all(|p| policy.read().unwrap().allows(p)));
        let scan_ms = scan_start.elapsed().as_secs_f64() * 1000.0;
        let folders = paths
            .iter()
            .filter_map(|p| p.parent())
            .collect::<HashSet<_>>()
            .len();
        let current = paths[0].clone();
        let mut phases = Vec::new();
        for (width, height) in [(1600.0, 1000.0), (1920.0, 1080.0)] {
            let mut state = State {
                source: Some(source.clone()),
                context: Context::Folder,
                expanded: true,
                grid_available: true,
                ..Default::default()
            };
            state.set_current(Some(&current));
            let mut first_grid: HashMap<PathBuf, egui::TextureId> = HashMap::new();
            for round in 0..3 {
                for expanded in [true, false, true] {
                    state.expanded = expanded;
                    let calls = thumbnails::PROBE_CALLS.load(Ordering::Relaxed);
                    let nanos = thumbnails::PROBE_NANOS.load(Ordering::Relaxed);
                    let shell = thumbnails::PROBE_SHELL.load(Ordering::Relaxed);
                    let fallback = thumbnails::PROBE_FALLBACK.load(Ordering::Relaxed);
                    let before: HashMap<_, _> = state
                        .textures
                        .iter()
                        .map(|(p, t)| (p.clone(), t.id()))
                        .collect();
                    let start = Instant::now();
                    let mut stable = 0;
                    let mut previous = Vec::new();
                    loop {
                        let mut output = ctx.run_ui(
                            egui::RawInput {
                                screen_rect: Some(egui::Rect::from_min_size(
                                    egui::Pos2::ZERO,
                                    egui::vec2(width, height),
                                )),
                                ..Default::default()
                            },
                            |ui| {
                                state.show(
                                    ui.ctx(),
                                    &policy,
                                    Some(current.clone()),
                                    false,
                                    false,
                                    ui.ctx().content_rect(),
                                    false,
                                );
                            },
                        );
                        output.textures_delta.clear();
                        if state.thumb_batch == previous {
                            stable += 1;
                        } else {
                            stable = 0;
                            previous = state.thumb_batch.clone();
                        }
                        let ready = !state.thumb_batch.is_empty()
                            && state.thumb_batch.iter().all(|(p, size)| {
                                state.failed_thumbnails.contains(p)
                                    || state.textures.contains_key(p)
                                        && state.texture_sizes.get(p).is_some_and(|n| n >= size)
                            });
                        if ready && stable >= 3 {
                            break;
                        }
                        assert!(
                            start.elapsed() < Duration::from_secs(30),
                            "phase timeout: batch={} textures={} failed={}",
                            state.thumb_batch.len(),
                            state.textures.len(),
                            state.failed_thumbnails.len()
                        );
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    let after: HashMap<_, _> = state
                        .textures
                        .iter()
                        .map(|(p, t)| (p.clone(), t.id()))
                        .collect();
                    let retained = after
                        .iter()
                        .filter(|(p, id)| before.get(*p) == Some(*id))
                        .count();
                    let reused_first = after
                        .iter()
                        .filter(|(p, id)| first_grid.get(*p) == Some(*id))
                        .count();
                    if round == 0 && expanded && first_grid.is_empty() {
                        first_grid = after.clone();
                    }
                    phases.push(serde_json::json!({"width": width, "height": height, "round":round+1, "expanded":expanded, "ready_ms":start.elapsed().as_secs_f64()*1000.0, "batch":state.thumb_batch.len(), "textures":after.len(), "failed":state.failed_thumbnails.len(), "retained_ids":retained, "reused_first_grid_ids":reused_first, "load_calls":thumbnails::PROBE_CALLS.load(Ordering::Relaxed)-calls, "load_ms":(thumbnails::PROBE_NANOS.load(Ordering::Relaxed)-nanos) as f64/1e6, "shell_hits":thumbnails::PROBE_SHELL.load(Ordering::Relaxed)-shell, "fallback_calls":thumbnails::PROBE_FALLBACK.load(Ordering::Relaxed)-fallback}));
                }
            }
        }
        let result = serde_json::json!({"root":&root, "recursive":true, "privacy_locked":true, "protected_folder_count":settings.privacy.protected_folders.len(), "folders_with_allowed_files":folders, "allowed_file_total":paths.len(), "scan_ms":scan_ms, "active_pc":true, "cache_purged":false, "native_ui":false, "gpu_upload_measured":false, "metric":"CPU and egui texture registration readiness", "phases":phases});
        let out =
            std::env::var_os("ATOM_THUMB_PROBE_OUTPUT").expect("explicit output path required");
        std::fs::write(out, serde_json::to_vec_pretty(&result).unwrap()).unwrap();
        println!("{}", serde_json::to_string(&result).unwrap());
    }
    #[test]
    fn file_count_wording_and_header_align_with_actual_last_column() {
        assert_eq!(file_count(1), "1 soubor");
        assert_eq!(file_count(4), "4 soubory");
        assert_eq!(file_count(13), "13 souborů");
        for (left, width, scale, total) in [
            (0.0, 320.0, 1.0, 13),
            (300.0, 800.0, 1.0, 13),
            (0.0, 1280.0, 1.25, 131432),
            (0.0, 3840.0, 1.0, 131432),
        ] {
            let ctx = egui::Context::default();
            let policy = Arc::new(unlocked());
            let mut state = State::visual_fixture(&ctx, policy.clone(), PathBuf::from("synthetic"));
            state.folder_tree.as_mut().unwrap().open = false;
            state.grid_scale = scale;
            state.page.as_mut().unwrap().total = total;
            let bounds = egui::Rect::from_min_size(egui::pos2(left, 0.0), egui::vec2(width, 700.0));
            for _ in 0..3 {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_max(egui::Pos2::ZERO, bounds.max)),
                        ..Default::default()
                    },
                    |ui| {
                        state.show(ui.ctx(), &policy, None, true, false, bounds, false);
                    },
                );
                output.textures_delta.clear();
            }
            let (header, card, first) = ctx.data(|d| {
                (
                    d.get_temp::<egui::Rect>(egui::Id::unique("gallery-count-test-rect"))
                        .unwrap(),
                    d.get_temp::<egui::Rect>(egui::Id::unique("gallery-last-column-test-rect"))
                        .unwrap(),
                    d.get_temp::<egui::Rect>(egui::Id::unique("gallery-first-column-test-rect"))
                        .unwrap(),
                )
            });
            assert!(
                (header.right() - card.right()).abs() <= 1.0,
                "width {width}: header {header:?}, card {card:?}"
            );
            assert!(header.bottom() <= state.grid_rect.unwrap().top());
            assert!(
                ((first.left() - bounds.left()) - (bounds.right() - card.right())).abs() <= 1.0,
                "width {width}: asymmetric card margins: {first:?} {card:?}"
            );
        }
    }

    #[test]
    fn folder_checkbox_does_not_move_when_count_changes() {
        let ctx = egui::Context::default();
        let policy = Arc::new(unlocked());
        let mut state = State::visual_fixture(&ctx, policy.clone(), PathBuf::from("synthetic"));
        state.folder_tree.as_mut().unwrap().open = false;
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(3840.0, 700.0));
        let mut positions = Vec::new();
        let mut count_positions = Vec::new();
        for total in [1, 13, 131_432, 100_000_000] {
            state.page.as_mut().unwrap().total = total;
            for _ in 0..3 {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        ..Default::default()
                    },
                    |ui| {
                        state.show(ui.ctx(), &policy, None, true, false, bounds, false);
                    },
                );
                output.textures_delta.clear();
            }
            let (checkbox, count, card) = ctx.data(|d| {
                (
                    d.get_temp::<egui::Rect>(egui::Id::unique("gallery-checkbox-test-rect"))
                        .unwrap(),
                    d.get_temp::<egui::Rect>(egui::Id::unique("gallery-count-test-rect"))
                        .unwrap(),
                    d.get_temp::<egui::Rect>(egui::Id::unique("gallery-last-column-test-rect"))
                        .unwrap(),
                )
            });
            if total >= 24 {
                assert!((count.right() - card.right()).abs() <= 1.0);
            }
            positions.push(checkbox.min.x);
            count_positions.push(count.right());
        }
        assert!(
            positions.iter().all(|x| (x - positions[0]).abs() <= 0.1),
            "{positions:?}"
        );
        assert!(
            count_positions
                .iter()
                .all(|x| (x - count_positions[0]).abs() <= 0.1),
            "{count_positions:?}"
        );
    }

    #[test]
    fn grid_removal_preserves_scroll_and_captures_directional_neighbor() {
        for (direction, expected) in [(-1, 399), (1, 400)] {
            let mut state = State {
                expanded: true,
                grid_focus_intent: true,
                grid_offset: 4200.0,
                manual_grid_scroll: true,
                selection: Some(400),
                ..Default::default()
            };
            let path = PathBuf::from("removed.jpg");
            state.page = Some(Page {
                groups: None,
                generation: state.generation,
                start: 384,
                total: 600,
                current: Some(3),
                items: vec![Item {
                    index: 400,
                    path: path.clone(),
                    root: None,
                    source_position: 400,
                    playback: None,
                }],
                unavailable: 0,
            });
            state.set_removal_direction(direction);
            state.stage_deleted(&path);
            state.invalidate_for_removal_release().recv().unwrap();
            assert_eq!(state.grid_offset, 4200.0);
            assert!(state.manual_grid_scroll);
            assert!(!state.center);
            assert_eq!(state.selection, Some(expected));
            assert_eq!(state.pending_grid_removal, Some(expected));
            state.set_current(Some(&PathBuf::from("detail.jpg")));
            assert_eq!(state.selection, Some(expected));
            state.invalidate_release().recv().unwrap();
            assert_eq!(state.pending_grid_removal, None);
        }
    }

    #[test]
    fn deleting_in_grid_discards_old_strip_snapshot() {
        let mut state = State::default();
        let path = PathBuf::from("old.jpg");
        state.removal_motion.tick(
            0.0,
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0)),
            1.0,
            false,
            false,
        );
        state.removal_motion.record(removal::Card {
            path: path.clone(),
            rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(112.0, 96.0)),
            texture: None,
            fill: false,
        });
        state.expanded = true;
        state.stage_deleted(&path);
        assert!(!state.removal_motion.active());
        state.expanded = false;
        assert!(!state.removal_motion.active());
    }

    #[test]
    fn removal_release_preserves_only_until_normal_invalidation() {
        let mut state = State::default();
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let path = PathBuf::from("old.jpg");
        state.removal_motion.tick(0.0, bounds, 1.0, false, false);
        state.removal_motion.record(removal::Card {
            path: path.clone(),
            rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(112.0, 96.0)),
            texture: None,
            fill: false,
        });
        state.stage_deleted(&path);
        state.invalidate_for_removal_release().recv().unwrap();
        assert!(state.removal_motion.active());
        state.invalidate_release().recv().unwrap();
        assert!(!state.removal_motion.active());
    }

    #[test]
    fn folder_header_fits_narrow_viewports() {
        for width in [200.0, 320.0] {
            let ctx = egui::Context::default();
            let policy = Arc::new(unlocked());
            let mut state = State::visual_fixture(&ctx, policy.clone(), PathBuf::from("synthetic"));
            state.folder_tree.as_mut().unwrap().open = false;
            state.page.as_mut().unwrap().total = 100_000_000;
            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 700.0));
            for _ in 0..3 {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        ..Default::default()
                    },
                    |ui| {
                        state.show(ui.ctx(), &policy, None, true, false, bounds, false);
                    },
                );
                output.textures_delta.clear();
            }
            let (option_control, count) = ctx.data(|d| {
                (
                    d.get_temp::<egui::Rect>(egui::Id::unique("gallery-checkbox-test-rect"))
                        .or_else(|| {
                            d.get_temp::<egui::Rect>(egui::Id::unique("gallery-more-test-rect"))
                        })
                        .unwrap(),
                    d.get_temp::<egui::Rect>(egui::Id::unique("gallery-count-test-rect"))
                        .unwrap(),
                )
            });
            assert!(
                option_control.left() >= bounds.left() && option_control.right() <= bounds.right(),
                "{width}: {option_control:?}"
            );
            assert!(
                count.left() >= bounds.left() && count.right() <= bounds.right(),
                "{width}: {count:?}"
            );
        }
    }

    #[test]
    fn folder_drawer_scales_cards_without_reflowing_columns_and_zoom_still_works() {
        for (physical_width, dpi) in [(1280.0, 1.0), (1920.0, 1.25), (3840.0, 2.0)] {
            for reduce_motion in [false, true] {
                let ctx = egui::Context::default();
                ctx.set_pixels_per_point(dpi);
                let policy = Arc::new(unlocked());
                let mut state =
                    State::visual_fixture(&ctx, policy.clone(), PathBuf::from("synthetic"));
                state.folder_tree.as_mut().unwrap().open = false;
                state.was_expanded = true;
                let bounds = egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(physical_width / dpi, 800.0),
                );
                let frame = |state: &mut State, time: f64| {
                    let mut output = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(bounds),
                            time: Some(time),
                            ..Default::default()
                        },
                        |ui| {
                            state.show(
                                ui.ctx(),
                                &policy,
                                None,
                                reduce_motion,
                                false,
                                bounds,
                                false,
                            );
                        },
                    );
                    output.textures_delta.clear();
                };
                for i in 0..3 {
                    frame(&mut state, 1.0 + i as f64 / 60.0);
                }
                let columns = state.columns;
                let closed_width = state.grid_step.x;
                state.selection = Some(columns + 1);
                state.request_grid_focus();
                frame(&mut state, 1.06);
                let selected = state.selection;
                state.folder_tree.as_mut().unwrap().open = true;
                for i in 0..24 {
                    frame(&mut state, 1.1 + i as f64 / 60.0);
                    assert_eq!(
                        state.columns, columns,
                        "drawer opening must not reflow cards at {physical_width}/{dpi}"
                    );
                    assert_eq!(state.selection, selected);
                }
                let open_width = state.grid_step.x;
                assert!(open_width < closed_width);
                state
                    .folder_tree
                    .as_mut()
                    .unwrap()
                    .resize_width(420.0, bounds);
                frame(&mut state, 1.6);
                assert_eq!(
                    state.columns, columns,
                    "resizing drawer must not reflow cards"
                );
                assert!(state.grid_step.x < open_width);
                state
                    .folder_tree
                    .as_mut()
                    .unwrap()
                    .resize_width(bounds.width(), bounds);
                frame(&mut state, 1.62);
                assert_eq!(state.columns, columns);
                let last = ctx
                    .data(|d| {
                        d.get_temp::<egui::Rect>(egui::Id::unique("gallery-last-column-test-rect"))
                    })
                    .unwrap();
                assert!(
                    last.right() <= state.grid_rect.unwrap().right(),
                    "even the widest drawer must leave the final column inside the grid"
                );
                state
                    .folder_tree
                    .as_mut()
                    .unwrap()
                    .resize_width(420.0, bounds);
                state.toggle_folder_tree(&ctx, &policy);
                for i in 0..24 {
                    frame(&mut state, 1.7 + i as f64 / 60.0);
                    assert_eq!(
                        state.columns, columns,
                        "drawer closing must not reflow cards"
                    );
                    assert_eq!(state.selection, selected);
                    assert!(state.item_focused);
                    let card = ctx.data(|d| {
                        d.get_temp::<Option<egui::Rect>>(egui::Id::unique(
                            "gallery-selected-test-rect",
                        ))
                        .flatten()
                        .expect("visible grid card")
                    });
                    assert_eq!(
                        state.selection_frame,
                        Some(card),
                        "frame {i} of drawer closing at {physical_width}/{dpi}, reduced motion {reduce_motion}"
                    );
                }
                assert!((state.grid_step.x - closed_width).abs() <= 0.01);
                state.folder_tree.as_mut().unwrap().open = true;
                for i in 0..24 {
                    frame(&mut state, 2.2 + i as f64 / 60.0);
                }
                state.zoom_grid(1.2);
                frame(&mut state, 2.7);
                assert_eq!(
                    state.columns,
                    columns - 1,
                    "zoom must change exactly one column while drawer is open"
                );
                state.zoom_grid(1.0 / 1.2);
                frame(&mut state, 2.8);
                assert_eq!(state.columns, columns);
            }
        }
    }

    #[test]
    fn grid_keyboard_return_after_scrolling_animates_quickly_and_respects_reduced_motion() {
        for reduce_motion in [false, true] {
            let ctx = egui::Context::default();
            let policy = Arc::new(unlocked());
            let mut state = State::visual_fixture(&ctx, policy.clone(), PathBuf::from("synthetic"));
            state.folder_tree.as_mut().unwrap().open = false;
            state.was_expanded = true;
            let frame = |state: &mut State, time: f64, key: Option<egui::Key>| {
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
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(800.0, 500.0),
                        )),
                        time: Some(time),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        state.key_with_shortcuts(ui.ctx(), &crate::shortcuts::Overrides::default());
                        state.show(
                            ui.ctx(),
                            &policy,
                            None,
                            reduce_motion,
                            false,
                            ui.ctx().content_rect(),
                            false,
                        );
                    },
                );
                output.textures_delta.clear();
            };
            for i in 0..3 {
                frame(&mut state, 1.0 + i as f64 / 60.0, None);
            }
            assert!(state.item_focused);
            // The user has scrolled away, while the original card retains keyboard focus.
            state.grid_anchor = Some((state.columns, 0.0));
            state.center = false;
            frame(&mut state, 1.05, None);
            let scrolled = state.grid_offset;
            assert!(scrolled > 50.0 && state.item_focused);
            frame(&mut state, 1.07, Some(egui::Key::ArrowRight));
            assert_eq!(state.selection, Some(1));
            if !reduce_motion {
                assert!(
                    state.grid_offset > scrolled * 0.8,
                    "first frame must not jump: {} from {scrolled}",
                    state.grid_offset
                );
                frame(&mut state, 1.12, None);
                assert!(
                    state.grid_offset > 1.0 && state.grid_offset < scrolled,
                    "expected intermediate frame, got {} from {scrolled}",
                    state.grid_offset
                );
            } else {
                assert!(
                    state.grid_offset <= GRID_PADDING,
                    "reduced motion must reveal immediately"
                );
            }
            for i in 0..12 {
                frame(&mut state, 1.13 + i as f64 / 60.0, None);
            }
            assert!(
                state.grid_offset <= GRID_PADDING,
                "must finish promptly, got {}",
                state.grid_offset
            );
            assert!(state.item_focused && state.selection == Some(1));
        }
    }

    #[test]
    fn thumbnail_tooltip_centers_clamps_and_limits_text_with_equal_padding() {
        for name in [
            "photo.jpg".to_owned(),
            format!("{}.jpg", "a_long_filename_".repeat(5)),
            format!("{}.jpg", "a_long_filename_".repeat(40)),
        ] {
            for x in [0.0, 340.0, 680.0] {
                let ctx = egui::Context::default();
                let card =
                    egui::Rect::from_min_size(egui::pos2(x, 180.0), egui::vec2(120.0, 100.0));
                let mut geometry = None;
                let mut text = None;
                for _ in 0..4 {
                    let mut output = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(800.0, 600.0),
                            )),
                            ..Default::default()
                        },
                        |ui| {
                            let response = ui.put(card, egui::Button::new("Thumbnail"));
                            if let Some(tooltip) =
                                show_thumbnail_tooltip(egui::Tooltip::for_widget(&response), &name)
                            {
                                geometry = Some((tooltip.response.rect, tooltip.inner.rect));
                            }
                        },
                    );
                    text = output.shapes.iter().find_map(|shape| match &shape.shape {
                        egui::Shape::Text(text) if text.galley.job.text == name => {
                            Some(text.galley.clone())
                        }
                        _ => None,
                    });
                    output.textures_delta.clear();
                }
                let (outer, label) = geometry.unwrap();
                let text = text.expect("tooltip text was rendered");
                assert!(outer.left() >= -0.1 && outer.right() <= 800.1, "{outer:?}");
                if x == 340.0 {
                    assert!(
                        (outer.center().x - card.center().x).abs() <= 1.0,
                        "tooltip {outer:?}, card {card:?}"
                    );
                }
                let margins = [
                    label.left() - outer.left(),
                    outer.right() - label.right(),
                    label.top() - outer.top(),
                    outer.bottom() - label.bottom(),
                ];
                assert!(
                    margins
                        .iter()
                        .all(|margin| (*margin - margins[0]).abs() <= 1.0),
                    "unequal padding {margins:?}"
                );
                if name == "photo.jpg" {
                    assert_eq!(text.rows.len(), 1, "no empty line after filename");
                    assert!(!text.elided);
                } else if name.len() < 200 {
                    assert_eq!(text.rows.len(), 2);
                    assert!(!text.elided);
                } else {
                    assert_eq!(text.rows.len(), 3);
                    assert!(text.elided);
                    assert_eq!(text.rows.last().unwrap().glyphs.last().unwrap().chr, '…');
                }
            }
        }
    }

    #[test]
    fn gallery_modes_share_insets_and_loading_drawer_does_not_jump() {
        let ctx = egui::Context::default();
        let policy = Arc::new(unlocked());
        let mut state = State::visual_fixture(&ctx, policy.clone(), PathBuf::from("synthetic"));
        let bounds = egui::Rect::from_min_max(egui::pos2(0.0, 68.0), egui::pos2(1280.0, 700.0));
        let frame = |state: &mut State| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_max(egui::Pos2::ZERO, bounds.max)),
                    ..Default::default()
                },
                |ui| {
                    state.show(ui.ctx(), &policy, None, true, false, bounds, false);
                },
            );
            output.textures_delta.clear();
        };
        state.folder_tree.as_mut().unwrap().open = false;
        let mut positions = Vec::new();
        for mode in [
            Context::Folder,
            Context::Favorites,
            Context::Slideshow,
            Context::Playback,
        ] {
            state.context = mode;
            for _ in 0..3 {
                frame(&mut state);
            }
            positions.push(state.visual_geometry().0.unwrap().min);
        }
        for position in &positions[1..] {
            assert!(
                (*position - positions[0]).length() <= 1.0,
                "mode offsets differ: {positions:?}"
            );
        }
        state.context = Context::Folder;
        state.folder_tree.as_mut().unwrap().open = true;
        let source = state.source.take();
        frame(&mut state);
        let loading_top = ctx
            .memory(|m| m.area_rect(egui::Id::unique("folder-drawer")))
            .unwrap()
            .top();
        state.source = source;
        for _ in 0..3 {
            frame(&mut state);
        }
        let ready_top = ctx
            .memory(|m| m.area_rect(egui::Id::unique("folder-drawer")))
            .unwrap()
            .top();
        assert!(
            (loading_top - ready_top).abs() <= 1.0,
            "loading {loading_top}, ready {ready_top}"
        );
        let grid_top = state.grid_rect.unwrap().top();
        assert!(
            (ready_top - grid_top).abs() <= 1.0,
            "drawer {ready_top} must align with visible grid edge {grid_top}"
        );
        state.grid_anchor = Some((state.columns * 5, 0.0));
        for _ in 0..3 {
            frame(&mut state);
        }
        let scrolled_top = ctx
            .memory(|m| m.area_rect(egui::Id::unique("folder-drawer")))
            .unwrap()
            .top();
        assert!(
            (scrolled_top - state.grid_rect.unwrap().top()).abs() <= 1.0,
            "scrolling must not offset the drawer from the grid"
        );
    }

    #[test]
    fn cache_monitor_is_lazy_and_a_smaller_limit_trims_hidden_entries() {
        let ctx = egui::Context::default();
        let mut state = State::default();
        state.maintain_cache(&ctx, false);
        assert!(
            !state.cache_monitor.is_started(),
            "opening a photo must not start memory queries"
        );
        state.set_cache_preferences(false, 32);
        state.maintain_cache(&ctx, false);
        assert_eq!(state.cache_budget, 32 * 1024 * 1024);
        assert!(!state.cache_monitor.is_started());
        state = State::default();
        let pixels = egui::ColorImage::filled([2048, 2048], egui::Color32::WHITE);
        let paths: Vec<_> = (0..4).map(|n| PathBuf::from(format!("{n}.png"))).collect();
        for path in &paths {
            assert!(state.admit_texture(&ctx, path.clone(), 512, &pixels));
        }
        state.set_thumb_batch(vec![(paths[0].clone(), 512), (paths[1].clone(), 512)]);
        state.set_cache_preferences(false, 32);
        state.maintain_cache(&ctx, true);
        assert_eq!(state.cache_budget, 32 * 1024 * 1024);
        assert_eq!(state.textures.len(), 2);
        assert!(state.textures.contains_key(&paths[0]) && state.textures.contains_key(&paths[1]));
        assert_eq!(state.texture_bytes, state.cache_budget);
        state.invalidate();
        assert!(state.textures.is_empty());
    }
}

#[cfg(test)]
mod feature_tests;
#[cfg(test)]
mod focus_tests;
