use crate::localization::{format as trf, text as tr};
mod about_panel;
mod missing_codec;
mod update_panel;
use update_panel::UpdateStatus;
mod backdrop;
mod chrome;
mod crop_navigation;
mod formats_panel;
mod gallery_reveal;
mod glass;
mod grid_actions;
mod grid_dispatch;
mod move_panel;
mod panels;
mod photo_info_panel;
mod welcome;
mod zoom;
use crate::{
    library::{self, Command, Sort},
    media,
    media_keys::{MediaCommand, MediaKeys},
    motion::{self, TransitionStyle},
    path_display::display_path,
    privacy,
    settings::{Settings, SlideshowMode, SlideshowSource, same_folder},
    slideshow::SourceProgress,
    slideshow_options::SlideshowOrder,
};
use eframe::egui::{self, Color32, RichText, Vec2};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
const GOLD: Color32 = Color32::from_rgb(225, 190, 116);

fn first_usable_drop(paths: Vec<PathBuf>) -> Option<(PathBuf, bool)> {
    paths.into_iter().find_map(|path| {
        let metadata = std::fs::metadata(&path).ok()?;
        (metadata.is_dir() || (metadata.is_file() && crate::files::is_image(&path)))
            .then_some((path, metadata.is_dir()))
    })
}

fn photo_click_direction(response: &egui::Response) -> Option<i64> {
    if response.clicked_by(egui::PointerButton::Primary)
        || response.clicked_by(egui::PointerButton::Extra1)
    {
        Some(-1)
    } else if response.clicked_by(egui::PointerButton::Secondary)
        || response.clicked_by(egui::PointerButton::Extra2)
    {
        Some(1)
    } else {
        None
    }
}
fn photo_drag_delta(response: &egui::Response) -> Vec2 {
    if response.dragged_by(egui::PointerButton::Primary)
        || response.dragged_by(egui::PointerButton::Middle)
    {
        response.drag_delta()
    } else {
        Vec2::ZERO
    }
}

fn crop_help_rows(state: &crate::crop_ui::CropInteraction) -> Vec<(&'static str, &'static str)> {
    let mut rows = Vec::new();
    if !state.focused {
        rows.push(("mouse-left", tr("move-crop")));
        rows.push(("mouse-middle", tr("photo-pan")));
    }
    if state.dragging {
        rows.push(("Alt", tr("temporarily-disable-snapping")));
    }
    if state.dragging && state.snapped && !state.moving {
        rows.push(("", tr("hold-at-the-edge-to-fine-tune")));
    }
    if state.focused {
        rows.push((tr("arrow-keys"), tr("move-by-one-pixel")));
        rows.push(("Shift", tr("with-an-arrow-key-10-px")));
    }
    if state.fine {
        rows.push(("", tr("fine-tune-1-px")));
    }
    rows
}

fn crop_help_row_width(ui: &egui::Ui, key: &str, text: &str) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let text_width = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE)
        .size()
        .x;
    let key_width = if key.is_empty() {
        0.0
    } else if key.starts_with("mouse-") {
        26.0 + ui.spacing().item_spacing.x
    } else {
        ui.painter()
            .layout_no_wrap(key.to_owned(), font, Color32::WHITE)
            .size()
            .x
            + 10.0
            + ui.spacing().item_spacing.x
    };
    text_width + key_width
}

fn crop_help_row(ui: &mut egui::Ui, key: &str, text: &str, inset: f32) {
    let width = (ui.available_width() - inset).max(1.0);
    let key_width = crop_help_row_width(ui, key, "");
    let text_width = (width - key_width).max(1.0);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let text_height = ui
        .painter()
        .layout(text.to_owned(), font, Color32::WHITE, text_width)
        .size()
        .y;
    let row_height = ui
        .spacing()
        .interact_size
        .y
        .max(text_height)
        .max(if inset > 0.0 { 32.0 } else { 0.0 });
    let spacing = ui.spacing().item_spacing.x;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(inset);
        ui.allocate_ui_with_layout(
            egui::vec2(width, row_height),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = spacing;
                if !key.is_empty() {
                    egui::Frame::new()
                        .fill(GOLD)
                        .corner_radius(4)
                        .inner_margin(egui::Margin::symmetric(5, 2))
                        .show(ui, |ui| {
                            if key == "mouse-left" || key == "mouse-middle" {
                                let (rect, response) = ui.allocate_exact_size(
                                    egui::vec2(16.0, 20.0),
                                    egui::Sense::hover(),
                                );
                                let label = if key == "mouse-left" {
                                    tr("left-mouse-button")
                                } else {
                                    tr("middle-mouse-button")
                                };
                                response.widget_info(|| {
                                    egui::WidgetInfo::labeled(egui::Role::Label, true, label)
                                });
                                response.on_hover_text(label);
                                let ink = Color32::from_rgb(25, 25, 25);
                                let body = rect.shrink2(egui::vec2(2.0, 1.0));
                                ui.painter().rect_stroke(
                                    body,
                                    5,
                                    egui::Stroke::new(1.2, ink),
                                    egui::StrokeKind::Inside,
                                );
                                ui.painter().line_segment(
                                    [
                                        egui::pos2(body.left(), body.top() + 7.0),
                                        egui::pos2(body.right(), body.top() + 7.0),
                                    ],
                                    egui::Stroke::new(1.0, ink),
                                );
                                if key == "mouse-left" {
                                    ui.painter().rect_filled(
                                        egui::Rect::from_min_max(
                                            body.min + egui::vec2(1.5, 1.5),
                                            body.min + egui::vec2(5.5, 6.0),
                                        ),
                                        1,
                                        ink,
                                    );
                                } else {
                                    ui.painter().rect_filled(
                                        egui::Rect::from_center_size(
                                            egui::pos2(body.center().x, body.top() + 5.0),
                                            egui::vec2(2.5, 5.0),
                                        ),
                                        1,
                                        ink,
                                    );
                                }
                            } else {
                                ui.label(
                                    RichText::new(key)
                                        .strong()
                                        .color(Color32::from_rgb(25, 25, 25)),
                                );
                            }
                        });
                }
                ui.add(egui::Label::new(text).wrap());
            },
        );
    });
}
#[derive(Clone, Copy, PartialEq)]
enum Dialog {
    None,
    Settings,
    Rename,
    ConfirmPermanentDelete,
    Move,
    Slideshow,
    PhotoInfo,
    Formats,
    Unlock,
    UnlockSettings,
    Help,
    About,
    Updates,
    Browse,
}
impl Dialog {
    fn is_unlock(self) -> bool {
        matches!(self, Self::Unlock | Self::UnlockSettings)
    }

    fn has_side_panel(self) -> bool {
        matches!(
            self,
            Self::Settings
                | Self::UnlockSettings
                | Self::Slideshow
                | Self::PhotoInfo
                | Self::Formats
        )
    }

    fn reveals_photo_controls(self) -> bool {
        !matches!(
            self,
            Self::None | Self::Move | Self::Help | Self::ConfirmPermanentDelete
        ) && !self.has_side_panel()
    }
}
struct BrowseEntry {
    path: PathBuf,
    name: String,
    directory: bool,
}
#[derive(Clone)]
struct DeleteNotice {
    id: u64,
    path: PathBuf,
    expires: Instant,
    permanent: bool,
    recycle_unavailable: bool,
}
const MOVE_UNDO_WINDOW: Duration = Duration::from_secs(10);
struct MoveUndo {
    id: u64,
    receipt: Box<crate::files::MoveReceipt>,
    roots: Vec<PathBuf>,
    origin_session: u64,
    expires: Instant,
    staged: bool,
    source_was_favorite: bool,
    destination_was_favorite: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SystemUnlock {
    #[default]
    Ready,
    Pending(u64),
    PinFallback,
}

#[derive(Clone)]
enum UndoNotice {
    Delete(DeleteNotice),
    Move {
        id: u64,
        original: PathBuf,
        destination: PathBuf,
        expires: Instant,
    },
}
impl UndoNotice {
    fn key(&self) -> (bool, u64) {
        match self {
            Self::Delete(notice) => (false, notice.id),
            Self::Move { id, .. } => (true, *id),
        }
    }

    fn expires(&self) -> Instant {
        match self {
            Self::Delete(notice) => notice.expires,
            Self::Move { expires, .. } => *expires,
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Self::Move { .. } => tr("photo-moved"),
            Self::Delete(notice) if notice.recycle_unavailable => {
                tr("recycle-bin-unavailable-the-photo-will-be-permanently")
            }
            Self::Delete(notice) if notice.permanent => {
                tr("photo-removed-permanent-deletion-pending")
            }
            Self::Delete(_) => tr("photo-removed-move-to-the-recycle-bin-pending"),
        }
    }
}
struct SnackbarVisual {
    notice: UndoNotice,
    started: Instant,
    hiding: bool,
    from_visibility: f32,
}
impl SnackbarVisual {
    fn sample(&self, now: Instant, reduce_motion: bool) -> motion::FeedbackSample {
        motion::popup_sample(
            motion::elapsed_progress(now.saturating_duration_since(self.started), 180),
            self.from_visibility,
            self.hiding,
            reduce_motion,
        )
    }
}
#[derive(Clone)]
struct PreviousFrame {
    texture: egui::TextureHandle,
    original: [u32; 2],
    path: PathBuf,
    fit: bool,
    zoom: f32,
    pan: Vec2,
}
struct Feedback {
    kind: motion::FeedbackKind,
    started: Instant,
    frame: Option<PreviousFrame>,
    backdrop: Option<PreviousFrame>,
}
struct PlaybackFeedback {
    kind: motion::FeedbackKind,
    started: Instant,
    color: Color32,
}
struct HeldPanKey {
    key: egui::Key,
    modifiers: egui::Modifiers,
    direction: Vec2,
    speed: f32,
}
struct KeyboardPan {
    path: PathBuf,
    target: Vec2,
    velocity: Vec2,
    last_time: f64,
    held: Vec<HeldPanKey>,
    hold_time: f32,
}
struct PendingWrap {
    generation: u64,
    root: PathBuf,
    from: PathBuf,
    target: u64,
    total: u64,
    direction: i64,
}
struct WrapFeedback {
    started: Instant,
    direction: i64,
    color: Color32,
    boundary: bool,
    interval_text: Option<String>,
}
fn navigation_notice_layer() -> egui::LayerId {
    egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("navigation-notice"))
}
fn boundary_wrap_target(position: u64, total: u64, direction: i64) -> Option<u64> {
    if total <= 1 {
        return None;
    }
    match direction {
        1 if position == total - 1 => Some(0),
        -1 if position == 0 => Some(total - 1),
        _ => None,
    }
}
fn can_target_displayed(busy: bool, path: Option<&PathBuf>, displayed: Option<&PathBuf>) -> bool {
    !busy && path.is_some() && path == displayed
}
fn playback_icon_color(
    pixels: &egui::ColorImage,
    image_rect: egui::Rect,
    center: egui::Pos2,
) -> Color32 {
    if !image_rect.is_positive() || pixels.size[0] == 0 || pixels.size[1] == 0 {
        return Color32::WHITE;
    }
    let linear = |channel: u8| {
        let v = f32::from(channel) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let mut luminance = 0.0;
    for y in 0..9 {
        for x in 0..9 {
            let p = center + Vec2::new((x as f32 - 4.0) * 18.0, (y as f32 - 4.0) * 18.0);
            if image_rect.contains(p) {
                let uv = (p - image_rect.min) / image_rect.size();
                let px = ((uv.x * pixels.size[0] as f32) as usize).min(pixels.size[0] - 1);
                let py = ((uv.y * pixels.size[1] as f32) as usize).min(pixels.size[1] - 1);
                let color = pixels.pixels[py * pixels.size[0] + px];
                // ColorImage pixels are premultiplied, so RGB already includes
                // compositing over the viewer's black photo backdrop.
                luminance += 0.2126 * linear(color.r())
                    + 0.7152 * linear(color.g())
                    + 0.0722 * linear(color.b());
            }
        }
    }
    // Prefer white on midtones; reserve black for clearly bright backgrounds
    // rather than switching as soon as black has the mathematically higher contrast.
    if luminance / 81.0 > 0.40 {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}
struct ImageTransition {
    // Register/upload the texture in a black frame before starting the reveal.
    // Otherwise first-frame renderer work can consume the entire animation.
    elapsed: Duration,
    queued_frame: u64,
    last_frame: Option<u64>,
    last_visible_at: Option<Instant>,
    style: TransitionStyle,
    opening: bool,
    direction: i32,
    previous: Option<PreviousFrame>,
}
impl ImageTransition {
    fn elapsed(&self) -> Duration {
        self.elapsed
    }

    fn sample(&self, duration_ms: u32) -> motion::MotionSample {
        motion::sample(
            self.style,
            motion::elapsed_progress(self.elapsed(), u64::from(duration_ms.clamp(100, 1000))),
            self.direction,
            self.opening,
            false,
        )
    }

    fn advance(&mut self, frame: u64, now: Instant, visible: bool) {
        if !visible {
            self.last_visible_at = None;
            return;
        }
        if frame <= self.queued_frame || self.last_frame == Some(frame) {
            return;
        }
        self.last_frame = Some(frame);
        if let Some(previous) = self.last_visible_at.replace(now) {
            self.elapsed += now
                .saturating_duration_since(previous)
                .min(Duration::from_millis(32));
        }
    }
}
struct RotationAnimation {
    frame: PreviousFrame,
    clockwise: bool,
    started: Instant,
    reload_started: bool,
}
enum BrowseResult {
    Directory(PathBuf, Vec<BrowseEntry>),
    Image(PathBuf),
    Error,
}
struct OpenWithEntry {
    handler: crate::open_with::Handler,
    texture: Option<egui::TextureHandle>,
}
struct CropSession {
    path: PathBuf,
    identity: crate::crop::SourceIdentity,
    original: [u32; 2],
    orientation: u8,
    existing: Option<crate::crop::Bounds>,
    edit_revision: Option<crate::crop_edits::EditRevision>,
    state: Option<crate::crop_ui::State>,
    old_view: (bool, f32, Vec2, bool),
    token: u64,
    cancel: Arc<AtomicBool>,
    saving: bool,
    checking_overwrite: bool,
    message: Option<String>,
    help_visible: bool,
}
#[derive(Clone, Copy)]
enum MoveOrigin {
    Detail,
    Grid { generation: u64, index: u64 },
    Strip { generation: u64, index: u64 },
}
#[derive(Clone)]
struct RenameSession {
    id: u64,
    source: PathBuf,
    identity: crate::crop::SourceIdentity,
    origin: MoveOrigin,
    gallery_context: crate::gallery::Context,
    photo_request: u64,
    operation: u64,
}
struct MoveSession {
    id: u64,
    source: PathBuf,
    identity: crate::crop::SourceIdentity,
    photo_request: u64,
    operation: u64,
    picker_pending: bool,
    show_favorites: bool,
    focus_recent: bool,
    notice: Option<String>,
    origin: MoveOrigin,
    gallery_context: crate::gallery::Context,
    collision: Option<move_panel::Collision>,
}
enum CropCompletion {
    OverwriteChecked,
    Saved,
    Reset,
    Exported(PathBuf, Vec<String>),
    Overwritten(Vec<String>),
    Cancelled,
}
enum Event {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    DefaultAppUpdated(Result<crate::default_app::Report, &'static str>),
    DroppedPaths(u64, u64, u64, u64, u64, Option<(PathBuf, bool)>),
    PrivateFolderValidated(u64, u64, usize, String, Result<PathBuf, String>),
    #[cfg(unix)]
    PrivateLocationsConfirmed {
        profile: PathBuf,
        roots: Vec<PathBuf>,
        confirmed: Vec<PathBuf>,
    },
    PrivateFolderPicked(u64, u64, Result<Option<PathBuf>, String>),
    CropHints(u64, crate::crop_edges::Hints),
    CropFinished(u64, Result<CropCompletion, String>),
    OpenWithListed(PathBuf, Result<Vec<crate::open_with::Handler>, String>),
    OpenWithInvoked(String, Result<(), String>),
    Copied(Result<(), String>),
    #[cfg(any(windows, target_os = "macos"))]
    SharePrepared(
        PathBuf,
        egui::Rect,
        anyhow::Result<crate::photo_share::PreparedFile>,
    ),
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    LogFolderOpenFailed(String),
    SourceOrders(Vec<(PathBuf, SlideshowOrder, bool)>),
    Listing(u64, BrowseResult),
    FolderPicked(u64, u64, bool, Result<Option<PathBuf>, String>),
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    ImagePicked(u64, u64, Result<Option<PathBuf>, String>),
    MoveCollisionPrepared(u64, Result<move_panel::CollisionData, String>),
    MoveCollisionByteMatch(u64, bool),
    MoveCollisionOriginals(u64, Result<move_panel::CollisionOriginals, String>),
    MoveFolderPicked(
        u64,
        Result<Option<(PathBuf, privacy::Authorization)>, String>,
    ),
    MoveDestinationUsed(PathBuf),
    RecoveredMoves(std::io::Result<crate::move_recovery::Outcome>),
    GridRotated {
        id: u64,
        operation: u64,
        origin_session: u64,
        source: PathBuf,
        result: Result<(), String>,
    },
    PhotoRenamed {
        rename_id: u64,
        operation: u64,
        photo_request: u64,
        origin_session: u64,
        origin_root: Option<PathBuf>,
        origin_context: crate::gallery::Context,
        origin_mixed: bool,
        roots: Vec<PathBuf>,
        source: PathBuf,
        result: Result<PathBuf, String>,
    },
    PhotoMovedAway {
        move_id: u64,
        operation: u64,
        photo_request: u64,
        origin_session: u64,
        origin_root: Option<PathBuf>,
        origin_context: crate::gallery::Context,
        origin_mixed: bool,
        roots: Vec<PathBuf>,
        direction: i64,
        source: PathBuf,
        result: Result<PathBuf, String>,
        undo: Option<Box<crate::files::MoveReceipt>>,
    },
    MoveUndone(Box<MoveUndo>, Result<(), String>),
    Rotated(PathBuf, Result<(), String>),
    Unlocked(u64, bool),
    SystemUnlockFinished(u64, bool),
    LockedPhotoChecked {
        request: u64,
        private: bool,
    },
}
pub fn run() -> eframe::Result {
    use crate::support_log::{Level, record};
    crate::localization::set_language(crate::localization::LanguagePreference::System);
    crate::startup_profile::mark("viewer_run_begin");
    let started = Instant::now();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|s| s == "--register") {
        if let Err(e) = crate::windows::register() {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if args.first().is_some_and(|s| s == "--default-apps") {
        if let Err(e) = crate::windows::open_default_apps() {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    let setup_preview = match args.first() {
        Some(arg) if arg == "--preview-setup" => Some(false),
        Some(arg) if arg == "--preview-setup-error" => Some(true),
        _ => None,
    };
    let slide = args.first().is_some_and(|s| s == "--slideshow");
    let path = args.get(usize::from(slide)).map(PathBuf::from);
    if cfg!(windows) && (setup_preview.is_some() || crate::install_ui::should_show(path.as_deref()))
    {
        return run_setup(args, started, setup_preview);
    }
    crate::startup_profile::mark("args_ready");
    let (config, settings_recovery) = {
        let _s = crate::startup_profile::span("settings_load");
        Settings::load_with_warning()
    };
    let startup_fullscreen = config.startup_fullscreen();
    crate::localization::set_language(config.language);
    if let Err(error) =
        crate::support_log::configure(config.support_logging, config.support_log_photo_names)
    {
        eprintln!("Could not start diagnostic logging: {}", error.kind());
    }
    record(Level::Info, "Startup", || {
        format!(
            "Version {} · settings ready in {} ms · image argument: {}",
            env!("ATOM_BUILD_VERSION"),
            started.elapsed().as_millis(),
            path.is_some() && !slide
        )
    });
    if settings_recovery.is_some() {
        record(Level::Warn, "Settings", || {
            "Primary settings could not be read".into()
        });
    }
    let discard_startup_open =
        settings_recovery == Some(crate::settings::SettingsRecovery::Unreadable);
    let path = path.filter(|_| !discard_startup_open);
    let slide = slide && !discard_startup_open;
    if !discard_startup_open {
        crate::updates::apply_pending_codecs();
    }
    let renderer_preference = config.renderer;
    #[cfg(windows)]
    let auto_directx = config.renderer_history.prefers_directx();
    #[cfg(not(windows))]
    let auto_directx = false;
    let policy = {
        let _s = crate::startup_profile::span("privacy_snapshot");
        Arc::new(RwLock::new(privacy::snapshot(&config.privacy, false)))
    };
    let media = {
        let _s = crate::startup_profile::span("media_worker_start");
        media::Worker::start(policy.clone())
    };
    if !slide && let Some(p) = path.as_ref().filter(|p| crate::files::is_image(p)) {
        // Filesystem resolution and the privacy check run on the worker, so a
        // slow network metadata request cannot delay renderer initialization.
        let _ = media.tx.send(media::Command::Load(media::Request {
            id: 0,
            path: p.clone(),
            prefetch: vec![],
        }));
        crate::startup_profile::mark("prime_queued");
    }
    let _options_span = crate::startup_profile::span("native_options");
    let mut viewport = egui::ViewportBuilder::default()
        .with_icon(crate::icons::app_icon())
        .with_decorations(!cfg!(windows))
        .with_fullscreen(startup_fullscreen)
        .with_maximized(!startup_fullscreen && config.startup_window_maximized())
        .with_title(&crate::identity::app().display_name)
        .with_min_inner_size(MIN_VIEWER_SIZE);
    if !startup_fullscreen {
        // On Windows, applying the normal size can override initial fullscreen.
        viewport = viewport
            .with_inner_size(startup_window_size(&config).unwrap_or(egui::vec2(1280.0, 820.0)));
        if let Some(position) = startup_window_position(&config) {
            viewport = viewport.with_position(position);
        }
    }
    let options = eframe::NativeOptions {
        wgpu_options: crate::gpu_options::configuration(renderer_preference, auto_directx),
        persist_window: false,
        viewport,
        ..Default::default()
    };
    drop(_options_span);
    #[cfg(windows)]
    let renderer_started = Instant::now();
    crate::startup_profile::mark("framework_run_begin");
    record(Level::Info, "Renderer", || {
        "Initializing native window and renderer".into()
    });
    #[cfg(target_os = "macos")]
    let _finder = crate::macos_open_files::Observer::register();
    run_with_renderer_fallback(
        renderer_preference,
        &args,
        options,
        Box::new(move |cc| {
            record(Level::Info, "Renderer", || {
                let adapter = cc
                    .wgpu_render_state
                    .as_ref()
                    .map(|state| state.adapter.get_info());
                let backend = adapter.as_ref().map(|info| info.backend);
                let name = adapter.as_ref().map_or("", |info| info.name.as_str());
                format!(
                    "Renderer ready ({backend:?}, {name}) in {} ms",
                    started.elapsed().as_millis()
                )
            });
            crate::startup_profile::mark("creation_context_ready");
            #[cfg(target_os = "macos")]
            let path = {
                crate::macos_open_files::attach(&cc.egui_ctx);
                if slide || discard_startup_open {
                    path
                } else {
                    crate::macos_open_files::take().or(path)
                }
            };
            #[cfg(windows)]
            let renderer_elapsed = renderer_started.elapsed();
            let mut app = Viewer::new(cc, path, slide, config, policy, media, settings_recovery);
            if !discard_startup_open {
                app.start_profile_services();
                #[cfg(windows)]
                if std::env::var_os("ATOMIMAGEVIEWER_RENDERER").is_none()
                    && std::env::var_os("ATOMIMAGEVIEWER_BENCH_BACKEND").is_none()
                    && let Some(state) = &cc.wgpu_render_state
                    && app
                        .config
                        .renderer_history
                        .observe(&state.adapter.get_info(), renderer_elapsed)
                {
                    app.save();
                }
            }
            crate::startup_profile::mark("viewer_construct_end_closure");
            app.started = started;
            Ok(Box::new(app))
        }),
    )
}

fn run_with_renderer_fallback(
    preference: crate::settings::RendererPreference,
    args: &[std::ffi::OsString],
    options: eframe::NativeOptions,
    create: eframe::AppCreator<'_>,
) -> eframe::Result {
    #[cfg(windows)]
    if std::env::var_os("ATOMIMAGEVIEWER_RENDERER").is_none()
        && std::env::var_os("ATOMIMAGEVIEWER_BENCH_BACKEND").is_none()
        && (preference == crate::settings::RendererPreference::DirectX11
            || (preference == crate::settings::RendererPreference::Auto
                && crate::d3d11_renderer::auto_prefers_d3d11()))
    {
        let result = crate::d3d11_renderer::run(options, create);
        if let Err(error) = &result {
            use crate::support_log::{Level, record};
            record(Level::Error, "Renderer", || {
                format!("Direct3D 11 failed: {error:#}")
            });
            if crate::d3d11_renderer::active_renderer().is_none()
                && let Ok(executable) = std::env::current_exe()
                && crate::gpu_options::fallback_command(&executable, args, true)
                    .spawn()
                    .is_ok()
            {
                return Ok(());
            }
        }
        return result.map_err(|error| eframe::Error::AppCreation(error.into()));
    }
    use crate::support_log::{Level, record};
    let primary_directx = matches!(&options.wgpu_options.wgpu_setup,
        eframe::egui_wgpu::WgpuSetup::CreateNew(setup)
            if setup.instance_descriptor.backends == wgpu::Backends::DX12);
    let renderer_override = std::env::var_os("ATOMIMAGEVIEWER_RENDERER").is_some();
    let fallback_marker = std::env::var_os("ATOMIMAGEVIEWER_RENDERER_FALLBACK").is_some();
    let benchmark_override = cfg!(feature = "benchmark-backends")
        && std::env::var_os("ATOMIMAGEVIEWER_BENCH_BACKEND").is_some();
    let created = Arc::new(AtomicBool::new(false));
    let created_in_closure = created.clone();
    let result = eframe::run_native(
        &crate::identity::app().app_id,
        options,
        Box::new(move |context| {
            let app = create(context);
            created_in_closure.store(app.is_ok(), Ordering::Release);
            app
        }),
    );
    if result.is_err() {
        record(Level::Error, "Renderer", || {
            "Native window or renderer failed".into()
        });
    }
    if crate::gpu_options::should_fallback(
        preference,
        renderer_override,
        benchmark_override,
        fallback_marker,
        created.load(Ordering::Acquire),
        result.is_err(),
    ) && let Ok(executable) = std::env::current_exe()
        && crate::gpu_options::fallback_command(&executable, args, primary_directx)
            .spawn()
            .is_ok()
    {
        return Ok(());
    }
    result
}
fn active_renderer_info(context: &eframe::CreationContext<'_>) -> String {
    #[cfg(windows)]
    if let Some(name) = crate::d3d11_renderer::active_renderer() {
        return name.to_owned();
    }
    context
        .wgpu_render_state
        .as_ref()
        .map(|state| {
            let info = state.adapter.get_info();
            format!("{} ({:?})", info.name, info.backend)
        })
        .unwrap_or_else(|| tr("unavailable").to_owned())
}

struct SetupApp {
    setup: crate::install_ui::Setup,
    theme: crate::theme::ThemeState,
    viewer: Option<Viewer>,
    args: Vec<std::ffi::OsString>,
    hwnd: isize,
    render_state: Option<eframe::egui_wgpu::RenderState>,
    renderer_info: String,
    started: Instant,
}
impl eframe::App for SetupApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if let Some(viewer) = &mut self.viewer {
            viewer.ui(ui, frame);
            return;
        }
        self.theme.update(ui.ctx(), &Settings::default(), true);
        match self.setup.ui(ui) {
            crate::install_ui::Outcome::Pending => {}
            crate::install_ui::Outcome::Cancelled => {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close)
            }
            crate::install_ui::Outcome::Installed(exe) => {
                // Relaunch only while the wizard still owns the result. A
                // detached elevated helper can finish without reopening the UI.
                match std::process::Command::new(exe).args(&self.args).spawn() {
                    Ok(_) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
                    Err(error) => self.setup.launch_failed(error),
                }
            }
            crate::install_ui::Outcome::Portable => {
                let (config, recovery) = Settings::load_with_warning();
                let startup_fullscreen = config.startup_fullscreen();
                crate::localization::set_language(config.language);
                if let Err(error) = crate::support_log::configure(
                    config.support_logging,
                    config.support_log_photo_names,
                ) {
                    eprintln!("Could not start diagnostic logging: {}", error.kind());
                }
                let slide = self.args.first().is_some_and(|s| s == "--slideshow");
                let path = self.args.get(usize::from(slide)).map(PathBuf::from);
                let discard_open = recovery == Some(crate::settings::SettingsRecovery::Unreadable);
                let path = path.filter(|_| !discard_open);
                let slide = slide && !discard_open;
                let policy = Arc::new(RwLock::new(privacy::snapshot(&config.privacy, false)));
                let media = media::Worker::start(policy.clone());
                let renderer_info = self.renderer_info.clone();
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::Decorations(false));
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::Fullscreen(startup_fullscreen));
                if !startup_fullscreen {
                    if let Some(size) = startup_window_size(&config) {
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
                    }
                    if let Some(position) = startup_window_position(&config) {
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::OuterPosition(position));
                    }
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(
                        config.startup_window_maximized(),
                    ));
                }
                let mut viewer = Viewer::new_with_recovery(
                    ui.ctx().clone(),
                    self.hwnd,
                    renderer_info,
                    path,
                    slide,
                    config,
                    policy,
                    media,
                    Settings::path(),
                    recovery,
                );
                if !discard_open {
                    viewer.start_profile_services();
                }
                viewer.set_render_state(ui.ctx(), self.render_state.clone());
                viewer.started = self.started;
                self.viewer = Some(viewer);
                ui.ctx().request_repaint();
            }
        }
    }
}
fn run_setup(
    args: Vec<std::ffi::OsString>,
    started: Instant,
    preview: Option<bool>,
) -> eframe::Result {
    let preference = crate::settings::RendererPreference::Auto;
    let name = &crate::identity::app().display_name;
    let title = if preview.is_some() {
        trf("setup-preview", &[("name", (name).to_string())])
    } else {
        name.clone()
    };
    let options = eframe::NativeOptions {
        wgpu_options: crate::gpu_options::configuration(preference, false),
        persist_window: preview.is_none(),
        viewport: egui::ViewportBuilder::default()
            .with_icon(crate::icons::app_icon())
            .with_title(title)
            .with_inner_size(if preview == Some(true) {
                [900.0, 900.0]
            } else {
                [760.0, 560.0]
            })
            .with_min_inner_size([700.0, 500.0]),
        ..Default::default()
    };
    let launch_args = args.clone();
    let result = run_with_renderer_fallback(
        preference,
        &args,
        options,
        Box::new(move |cc| {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            let hwnd = cc
                .window_handle()
                .ok()
                .and_then(|h| match h.as_raw() {
                    RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
                    _ => None,
                })
                .unwrap_or(0);
            #[cfg(windows)]
            let hwnd = crate::d3d11_renderer::window_handle().unwrap_or(hwnd);
            let mut theme = crate::theme::ThemeState::default();
            theme.update(&cc.egui_ctx, &Settings::default(), true);
            if preview == Some(true) {
                cc.egui_ctx.set_zoom_factor(2.0);
            }
            Ok(Box::new(SetupApp {
                setup: preview.map_or_else(
                    crate::install_ui::Setup::new,
                    crate::install_ui::Setup::preview,
                ),
                theme,
                viewer: None,
                args: launch_args,
                hwnd,
                render_state: cc.wgpu_render_state.clone(),
                renderer_info: active_renderer_info(cc),
                started,
            }))
        }),
    );
    #[cfg(windows)]
    if let Err(error) = &result {
        use windows::{
            Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
            core::PCWSTR,
        };
        let text: Vec<_> = trf(
            "could-not-start-the-setup-wizard-n",
            &[("error", (error).to_string())],
        )
        .encode_utf16()
        .chain(Some(0))
        .collect();
        let title: Vec<_> = crate::identity::app()
            .display_name
            .encode_utf16()
            .chain(Some(0))
            .collect();
        // Graphics initialization can fail before egui can show any controls.
        unsafe {
            MessageBoxW(
                None,
                PCWSTR(text.as_ptr()),
                PCWSTR(title.as_ptr()),
                MB_OK | MB_ICONERROR,
            )
        };
    }
    result
}
fn planned_grid_requested(collection_active: bool, mixed: bool) -> bool {
    collection_active && mixed
}
fn playback_preview_radius(viewport_width: f32) -> usize {
    // A whole viewport on either side also fills the strip when history is short.
    // Keep the sum within the planner's 128-item limit. The strip step is 122 points.
    const STRIP_STEP: f32 = 122.0;
    const BUFFER: usize = 6;
    let visible = (viewport_width.max(0.0) / STRIP_STEP).ceil() as usize;
    visible.saturating_add(BUFFER).clamp(12, 63)
}
fn apply_playback_preview(
    gallery: &mut crate::gallery::State,
    grid_seed: &mut Option<(Arc<crate::slideshow::PlaybackPreview>, u64)>,
    snapshot: crate::slideshow::PlaybackPreview,
    version: u64,
) {
    if gallery.is_playback_grid() {
        return;
    }
    let snapshot = Arc::new(snapshot);
    *grid_seed = Some((snapshot.clone(), version));
    gallery.replace_playback(snapshot, version);
    if gallery.expanded && gallery.context == crate::gallery::Context::Playback {
        gallery.start_playback_grid();
    }
}
fn accept_playback_preview(gallery: &crate::gallery::State, complete: bool) -> bool {
    complete || !gallery.hold_playback_prefixes()
}
fn playback_preview_needed(
    overlay: bool,
    expanded: bool,
    collection_active: bool,
    catalog: bool,
    mixed: bool,
    context: crate::gallery::Context,
    grid_ready: bool,
) -> bool {
    (overlay || expanded)
        && collection_active
        && (catalog || mixed)
        && (!expanded || (mixed && context == crate::gallery::Context::Playback && !grid_ready))
}
fn planned_selection_page(is_grid: bool, item: &crate::gallery::Item) -> Option<u64> {
    (is_grid
        && item
            .playback
            .as_ref()
            .is_some_and(|pick| pick.target.offset != 0))
    .then(|| item.index / crate::gallery::PAGE_SIZE * crate::gallery::PAGE_SIZE)
}
#[derive(Debug, PartialEq, Eq)]
enum EmptyCanvas {
    Welcome,
    Loading,
    Empty,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PrivateCanvas {
    None,
    Checking(u64),
    Hidden,
}
fn empty_canvas_state(content_requested: bool, busy: bool, photo_in_flight: bool) -> EmptyCanvas {
    if busy || photo_in_flight {
        EmptyCanvas::Loading
    } else if !content_requested {
        EmptyCanvas::Welcome
    } else {
        EmptyCanvas::Empty
    }
}

fn needs_photo_request(
    current: Option<&PathBuf>,
    requested: &Path,
    has_photo: bool,
    in_flight: bool,
) -> bool {
    current.is_none_or(|path| !same_folder(path, requested)) || (!has_photo && !in_flight)
}
struct ScaleAnimation {
    from: egui::Rect,
    started: Instant,
    path: PathBuf,
}

enum DeletePhase {
    Staging(PathBuf),
    Selecting(u64),
    Loading(u64),
    Drawing(PathBuf),
}

struct PendingSourceIndex {
    root: PathBuf,
    completed: mpsc::Receiver<Result<SourceProgress, String>>,
}

struct Viewer {
    association_prompt_active: bool,
    association_prompt_error: Option<String>,
    view_stats: crate::view_stats::ViewStats,
    last_counted_photo: Option<PathBuf>,
    pending_views: u64,
    view_stats_error: Option<String>,
    scale_animation: Option<ScaleAnimation>,
    smooth_zoom: Option<zoom::SmoothZoom>,
    rotation: Option<RotationAnimation>,
    config: Settings,
    favorite_store: Option<crate::photo_favorites::Store>,
    favorites: Vec<PathBuf>,
    favorite_shuffle_seed: u32,
    theme: crate::theme::ThemeState,
    backdrop: backdrop::Backdrop,
    photo_viewport: egui::Rect,
    fit_viewport: egui::Rect,
    fit_between_visible_panels: bool,
    keyboard_pan: Option<KeyboardPan>,
    ui_collection: crate::gallery::Context,
    hover_panels: chrome::HoverPanels,
    ui_keyboard_focus: bool,
    dock_rect: Option<egui::Rect>,
    settings_recovery: Option<crate::settings::SettingsRecovery>,
    settings_path: PathBuf,
    privacy_session: crate::privacy_session::Manager,
    settings_writer: crate::settings_writer::Writer,
    renderer_info: String,
    software_renderer: bool,
    unlocked: bool,
    pending_private_open: Option<PathBuf>,
    pending_private_folder: Option<crate::folder_tree::FolderChoice>,
    close_on_startup_unlock_cancel: bool,
    private_canvas: PrivateCanvas,
    policy: Arc<RwLock<privacy::PrivacySnapshot>>,
    media_authorizations: std::collections::VecDeque<privacy::Authorization>,
    media: media::Worker,
    library: library::Worker,
    deletion: crate::deletion::Worker,
    shutdown_started: bool,
    delete_pending: bool,
    delete_confirmations: std::collections::VecDeque<crate::deletion::FallbackRequest>,
    remember_delete_source: bool,
    delete_timing: Option<(crate::support_log::DeleteTiming, DeletePhase)>,
    delete_capture: Option<PreviousFrame>,
    delete_direction: i64,
    move_capture: Option<(u64, PreviousFrame)>,
    feedback: Option<Feedback>,
    playback_feedback: Option<PlaybackFeedback>,
    pending_wrap: Option<PendingWrap>,
    ready_wrap: Option<(PathBuf, i64)>,
    wrap_feedback: Option<WrapFeedback>,
    photo_action_notice: Option<Instant>,
    restore_feedback_path: Option<PathBuf>,
    undo_generation: Option<u64>,
    copy_pending: bool,
    #[cfg(windows)]
    share_sheet: std::cell::OnceCell<Option<crate::photo_share::ShareSheet>>,
    #[cfg(target_os = "macos")]
    share_sheet: crate::photo_share::ShareSheet,
    #[cfg(any(windows, target_os = "macos"))]
    share_pending: bool,
    open_with_path: Option<PathBuf>,
    open_with_loading: bool,
    open_with_entries: Vec<OpenWithEntry>,
    open_with_error: Option<String>,
    delete_notices: Vec<DeleteNotice>,
    move_undo: Vec<MoveUndo>,
    move_undo_worker: Option<std::thread::JoinHandle<()>>,
    snackbar_visual: Option<SnackbarVisual>,
    deferred_restores: Vec<PathBuf>,
    events: mpsc::Receiver<Event>,
    send: mpsc::Sender<Event>,
    ctx: egui::Context,
    hwnd: isize,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    native_dialog_window: Option<std::sync::Arc<dyn crate::native_dialog::PlatformWindow>>,
    media_keys: MediaKeys,
    _window_chrome: crate::window_chrome::WindowChrome,
    generation: u64,
    collection_session: u64,
    maintenance_refresh_pending: Option<u64>,
    recovery_refresh_pending: Option<(u64, PathBuf)>,
    photo_request: u64,
    photo_in_flight: bool,
    quality_in_flight: bool,
    quality_attempted: bool,
    preserve_pan_request: Option<u64>,
    pending_previous: Option<PreviousFrame>,
    content_requested: bool,
    loading_started: Option<Instant>,
    photo_load_error: Option<PathBuf>,
    pending_prefetch: Vec<PathBuf>,
    view: Option<library::View>,
    collection_active: bool,
    gallery: crate::gallery::State,
    gallery_reveal: Option<gallery_reveal::GalleryReveal>,
    gallery_open_queued: Option<crate::gallery::Item>,
    photo_info: Option<crate::photo_info::Loader>,
    gallery_current: Option<PathBuf>,
    gallery_dirty: bool,
    playback_request: Option<(u64, PathBuf, PathBuf, u64, usize)>,
    playback_request_id: u64,
    grid_request_serial: u64,
    grid_inflight: Option<u64>,
    grid_continue: Option<u64>,
    grid_click: Option<crate::gallery::Item>,
    grid_verifying: bool,
    planned_navigation: Option<u64>,
    planned_warning: Option<String>,
    grid_seed: Option<(Arc<crate::slideshow::PlaybackPreview>, u64)>,
    gallery_open_pending: bool,
    pending_explicit_photo: Option<PathBuf>,
    crop_session: Option<CropSession>,
    crop_serial: u64,
    crop_notice: Option<String>,
    sidecar_notice: Option<(String, Instant)>,
    source_progress: Vec<SourceProgress>,
    pending_source_indexes: Vec<PendingSourceIndex>,
    pending_shuffles: Vec<(PathBuf, u64)>,
    source_progress_token: u64,
    progress_dialog_open: bool,
    path: Option<PathBuf>,
    displayed_path: Option<PathBuf>,
    last_photo_capabilities: (bool, bool),
    displayed_pixels: Option<Arc<egui::ColorImage>>,
    texture: Option<egui::TextureHandle>,
    transition: Option<ImageTransition>,
    navigation_direction: i32,
    photo: Option<Arc<media::Photo>>,
    status: String,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    default_app_pending: bool,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    default_app_result: Option<Result<crate::default_app::Report, &'static str>>,
    busy: bool,
    overlay: bool,
    dialog: Dialog,
    rename: String,
    move_target: String,
    move_session: Option<MoveSession>,
    move_serial: u64,
    move_picker_inflight: bool,
    favorites_snapshot: Option<Arc<std::collections::HashSet<PathBuf>>>,
    move_pending: Option<u64>,
    rename_session: Option<RenameSession>,
    rename_serial: u64,
    rename_pending: Option<u64>,
    grid_prepare: Option<grid_actions::PrepareWorker>,
    grid_info_path: Option<PathBuf>,
    grid_info_detail_path: Option<PathBuf>,
    grid_open_with: bool,
    grid_open_with_armed: bool,
    grid_open_with_pos: Option<egui::Pos2>,
    grid_open_with_return_focus: Option<egui::Id>,
    grid_open_with_action: Option<crate::gallery::photo_actions::PhotoAction>,
    grid_open_with_popup: Option<egui::Id>,
    grid_open_with_identity: Option<crate::crop::SourceIdentity>,
    grid_rotation_pending: Option<u64>,
    grid_rotation_serial: u64,
    grid_crop_pending: Option<(PathBuf, u64, crate::crop::SourceIdentity)>,
    pin: String,
    system_unlock: SystemUnlock,
    pin_confirm: String,
    change_pin: bool,
    pin_error: Option<String>,
    pin_confirm_error: Option<String>,
    private_error: Option<String>,
    private_picker_generation: u64,
    private_picker_busy: bool,
    new_private: String,
    private_validation_lanes: std::collections::HashSet<usize>,
    browse_generation: u64,
    native_browse_pending: bool,
    operation_generation: u64,
    browse_path: Option<PathBuf>,
    browse_input: String,
    browse_entries: Vec<BrowseEntry>,
    browse_loading: bool,
    browse_folder: bool,
    browse_catalog: bool,
    attempts: u32,
    retry_at: Instant,
    sort: Sort,
    descending: bool,
    playing: bool,
    slideshow_at: Instant,
    slideshow_wait_blocked: bool,
    fit: bool,
    zoom: f32,
    pan: Vec2,
    ui_zoom: f32,
    include_exif: bool,
    resolving_source_orders: bool,
    started: Instant,
    first_drawn: bool,
    ui_frames: u64,
    updates: crate::updates::Updates,
    update_status: Option<UpdateStatus>,
    #[cfg(windows)]
    prepared_update: Option<crate::updates::Package>,
    #[cfg(windows)]
    update_restart: bool,
    #[cfg(windows)]
    automatic_update_attempt: Option<semver::Version>,
    cursor_hidden: bool,
    cursor_hide_origin: Option<egui::Pos2>,
    restore_marked: bool,
    first_photo_at: Option<Instant>,
    animation: Option<crate::animation::Stream>,
    animation_due: Instant,
    animation_count: u64,
    #[cfg(feature = "motion-benchmark")]
    motion_probe: Option<crate::motion_probe::Probe>,
    #[cfg(feature = "motion-benchmark")]
    motion_workload: Option<crate::motion_probe::Workload>,
    #[cfg(feature = "motion-benchmark")]
    motion_alternate: Option<egui::TextureHandle>,
}
impl Viewer {
    fn new(
        cc: &eframe::CreationContext<'_>,
        path: Option<PathBuf>,
        slide: bool,
        config: Settings,
        policy: Arc<RwLock<privacy::PrivacySnapshot>>,
        media: media::Worker,
        recovery: Option<crate::settings::SettingsRecovery>,
    ) -> Self {
        let _construct = crate::startup_profile::span("viewer_construct");
        if let (Some(state), Some(path)) = (
            &cc.wgpu_render_state,
            std::env::var_os("LUMENVIEW_ADAPTER_METRICS"),
        ) {
            let info = state.adapter.get_info();
            let _=std::fs::write(path,serde_json::json!({"name":info.name,"backend":format!("{:?}",info.backend),"device_type":format!("{:?}",info.device_type)}).to_string());
        }
        let renderer_info = active_renderer_info(cc);
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let hwnd = cc
            .window_handle()
            .ok()
            .and_then(|h| match h.as_raw() {
                RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
                _ => None,
            })
            .unwrap_or(0);
        #[cfg(windows)]
        let hwnd = crate::d3d11_renderer::window_handle().unwrap_or(hwnd);
        let mut viewer = Self::new_with_recovery(
            cc.egui_ctx.clone(),
            hwnd,
            renderer_info,
            path,
            slide,
            config,
            policy,
            media,
            Settings::path(),
            recovery,
        );
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            viewer.native_dialog_window = cc.winit_window().map(|window| {
                window.clone() as std::sync::Arc<dyn crate::native_dialog::PlatformWindow>
            });
        }
        viewer.set_render_state(&cc.egui_ctx, cc.wgpu_render_state.clone());
        viewer
    }

    fn set_render_state(
        &mut self,
        ctx: &egui::Context,
        render_state: Option<eframe::egui_wgpu::RenderState>,
    ) {
        if let Some(state) = &render_state {
            let info = state.adapter.get_info();
            #[cfg(windows)]
            if crate::gpu_options::uses_software_renderer(&info) {
                self.software_renderer = true;
                egui_winit::pace_software_pointer_repaints(ctx);
            }
            // CPU-rendered textures share system RAM, so leave the video
            // memory query disabled for a software adapter.
            if !self.software_renderer {
                crate::gallery::State::set_cache_adapter(ctx, info.vendor, info.device);
            }
        }
        self.backdrop.set_state(render_state);
    }

    fn start_profile_services(&mut self) {
        self.settings_writer
            .watch_privacy(self.settings_path.clone(), self.ctx.clone());
        #[cfg(unix)]
        {
            let legacy = self.config.privacy.unconfirmed_locations();
            if !legacy.is_empty() {
                let (send, ctx) = (self.send.clone(), self.ctx.clone());
                let profile = self.settings_path.clone();
                let roots = self.config.privacy.protected_folders.clone();
                // A legacy entry might be an alias or live on a stalled share.
                // Validate away from both the UI and the first-photo worker.
                std::thread::spawn(move || {
                    let confirmed: Vec<_> = legacy
                        .into_iter()
                        .filter(|root| {
                            privacy::validate_directory(root)
                                .is_ok_and(|path| path.as_os_str() == root.as_os_str())
                        })
                        .collect();
                    if !confirmed.is_empty() {
                        let _ = send.send(Event::PrivateLocationsConfirmed {
                            profile,
                            roots,
                            confirmed,
                        });
                        ctx.request_repaint();
                    }
                });
            }
        }
        let directory = self.settings_path.with_file_name("moves");
        let policy = self.policy.clone();
        let send = self.send.clone();
        let ctx = self.ctx.clone();
        // Recovery may have to inspect network folders from a previous run.
        // Keep it independent of opening the first photo and of ordinary moves.
        std::thread::spawn(move || {
            let _ = send.send(Event::RecoveredMoves(crate::move_recovery::recover(
                &directory, &policy,
            )));
            ctx.request_repaint();
        });
    }
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    fn new_in_context(
        ctx: egui::Context,
        hwnd: isize,
        renderer_info: String,
        path: Option<PathBuf>,
        slide: bool,
        config: Settings,
        policy: Arc<RwLock<privacy::PrivacySnapshot>>,
        media: media::Worker,
        settings_path: PathBuf,
    ) -> Self {
        Self::new_with_recovery(
            ctx,
            hwnd,
            renderer_info,
            path,
            slide,
            config,
            policy,
            media,
            settings_path,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn new_with_recovery(
        ctx: egui::Context,
        hwnd: isize,
        renderer_info: String,
        path: Option<PathBuf>,
        slide: bool,
        mut config: Settings,
        policy: Arc<RwLock<privacy::PrivacySnapshot>>,
        media: media::Worker,
        settings_path: PathBuf,
        recovery: Option<crate::settings::SettingsRecovery>,
    ) -> Self {
        let _styles = crate::startup_profile::span("styles_config");
        // We draw the title bar ourselves. Native theme synchronization sends
        // WM_NCACTIVATE and can briefly repaint a classic caption on Windows.
        ctx.options_mut(|options| options.sync_window_theme = false);
        crate::startup_profile::mark("native_title_theme_sync_disabled");
        let mut theme = crate::theme::ThemeState::default();
        theme.update(&ctx, &config, false);
        ctx.all_styles_mut(|s| {
            s.spacing.item_spacing = Vec2::new(10.0, 9.0);
            s.spacing.button_padding = Vec2::new(12.0, 8.0);
        });
        let ui_zoom = config.ui_zoom.clamp(0.65, 2.5);
        ctx.set_zoom_factor(ui_zoom);
        drop(_styles);
        {
            let _s = crate::startup_profile::span("media_attach");
            media.attach_context(ctx.clone());
        }
        let library = {
            let _s = crate::startup_profile::span("library_worker_start");
            library::Worker::new(ctx.clone(), policy.clone())
        };
        let deletion = if recovery == Some(crate::settings::SettingsRecovery::Unreadable) {
            crate::deletion::Worker::inactive()
        } else {
            let _s = crate::startup_profile::span("deletion_worker_start");
            crate::deletion::Worker::new(
                ctx.clone(),
                policy.clone(),
                settings_path.parent().unwrap().to_path_buf(),
            )
        };
        let (send, events) = mpsc::channel();
        let privacy_session =
            crate::privacy_session::Manager::new(&settings_path, &config.privacy, &ctx);
        // Keep the loaded values as the merge baseline so the layout actually
        // used in this session becomes the last layout when settings are saved.
        let settings_writer = crate::settings_writer::Writer::for_viewer(config.clone());
        config.fullscreen = config.startup_fullscreen();
        let overlay = config.startup_panels_visible();
        config.pinned_controls = overlay;
        let initial_scale = config.initial_scale_mode();
        let association_prompt_active = cfg!(windows) && !config.association_prompt_seen;
        let (favorite_store, favorites, initial_status) = match config
            .open_photo_favorites(&settings_path)
        {
            Ok((store, paths)) => (Some(store), paths, tr("ready")),
            Err(_) => {
                crate::support_log::record(crate::support_log::Level::Warn, "Favorites", || {
                    "Could not open the photo favorites database".into()
                });
                (
                    None,
                    config.favorites.clone(),
                    tr("could-not-load-photo-favorites"),
                )
            }
        };
        let mut app = Self {
            association_prompt_active,
            association_prompt_error: None,
            favorite_store,
            favorites,
            favorite_shuffle_seed: rand::random(),
            view_stats: crate::view_stats::ViewStats::new(
                settings_path
                    .parent()
                    .unwrap_or(Path::new("."))
                    .to_path_buf(),
                ctx.clone(),
            ),
            last_counted_photo: None,
            pending_views: 0,
            view_stats_error: None,
            rotation: None,
            backdrop: backdrop::Backdrop::default(),
            photo_viewport: egui::Rect::NOTHING,
            fit_viewport: egui::Rect::NOTHING,
            scale_animation: None,
            smooth_zoom: None,
            fit_between_visible_panels: initial_scale
                == crate::settings::InitialScaleMode::BetweenPanels,
            keyboard_pan: None,
            ui_collection: crate::gallery::Context::Folder,
            hover_panels: chrome::HoverPanels::default(),
            ui_keyboard_focus: false,
            dock_rect: None,
            settings_recovery: recovery,
            settings_writer,
            shutdown_started: false,
            config,
            theme,
            settings_path,
            privacy_session,
            renderer_info,
            software_renderer: false,
            unlocked: false,
            pending_private_open: None,
            pending_private_folder: None,
            close_on_startup_unlock_cancel: false,
            private_canvas: PrivateCanvas::None,
            policy,
            media_authorizations: std::collections::VecDeque::new(),
            media,
            library,
            deletion,
            delete_pending: false,
            delete_confirmations: Default::default(),
            remember_delete_source: false,
            delete_timing: None,
            delete_capture: None,
            delete_direction: 1,
            move_capture: None,
            feedback: None,
            playback_feedback: None,
            pending_wrap: None,
            ready_wrap: None,
            wrap_feedback: None,
            photo_action_notice: None,
            restore_feedback_path: None,
            undo_generation: None,
            copy_pending: false,
            #[cfg(any(windows, target_os = "macos"))]
            share_sheet: Default::default(),
            #[cfg(any(windows, target_os = "macos"))]
            share_pending: false,
            open_with_path: None,
            open_with_loading: false,
            open_with_entries: Vec::new(),
            open_with_error: None,
            delete_notices: vec![],
            move_undo: Vec::new(),
            move_undo_worker: None,
            snackbar_visual: None,
            deferred_restores: vec![],
            events,
            send,
            ctx: ctx.clone(),
            hwnd,
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            native_dialog_window: None,
            media_keys: {
                let _s = crate::startup_profile::span("media_keys_install");
                MediaKeys::install(hwnd, ctx.clone())
            },
            _window_chrome: crate::window_chrome::WindowChrome::install(hwnd),
            generation: 0,
            collection_session: 0,
            maintenance_refresh_pending: None,
            recovery_refresh_pending: None,
            photo_request: 0,
            photo_in_flight: false,
            quality_in_flight: false,
            quality_attempted: false,
            preserve_pan_request: None,
            pending_previous: None,
            content_requested: path.is_some(),
            loading_started: None,
            photo_load_error: None,
            pending_prefetch: vec![],
            view: None,
            collection_active: false,
            gallery: crate::gallery::State::default(),
            gallery_reveal: None,
            gallery_open_queued: None,
            photo_info: None,
            gallery_current: None,
            gallery_dirty: false,
            playback_request: None,
            playback_request_id: 0,
            grid_request_serial: 0,
            grid_inflight: None,
            grid_continue: None,
            grid_click: None,
            grid_verifying: false,
            planned_navigation: None,
            planned_warning: None,
            grid_seed: None,
            gallery_open_pending: false,
            pending_explicit_photo: None,
            crop_session: None,
            crop_serial: 0,
            crop_notice: None,
            sidecar_notice: None,
            source_progress: Vec::new(),
            pending_source_indexes: Vec::new(),
            pending_shuffles: Vec::new(),
            source_progress_token: 0,
            progress_dialog_open: false,
            path: None,
            displayed_path: None,
            last_photo_capabilities: (false, false),
            displayed_pixels: None,
            texture: None,
            transition: None,
            navigation_direction: 1,
            photo: None,
            status: initial_status.into(),
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            default_app_pending: false,
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            default_app_result: None,
            busy: false,
            overlay,
            dialog: Dialog::None,
            rename: String::new(),
            move_target: String::new(),
            move_session: None,
            move_serial: 0,
            move_picker_inflight: false,
            favorites_snapshot: None,
            move_pending: None,
            rename_session: None,
            rename_serial: 0,
            rename_pending: None,
            grid_prepare: None,
            grid_info_path: None,
            grid_info_detail_path: None,
            grid_open_with: false,
            grid_open_with_armed: false,
            grid_open_with_pos: None,
            grid_open_with_return_focus: None,
            grid_open_with_action: None,
            grid_open_with_popup: None,
            grid_open_with_identity: None,
            grid_rotation_pending: None,
            grid_rotation_serial: 0,
            grid_crop_pending: None,
            pin: String::new(),
            system_unlock: SystemUnlock::Ready,
            pin_confirm: String::new(),
            change_pin: false,
            pin_error: None,
            pin_confirm_error: None,
            private_error: None,
            private_picker_generation: 0,
            private_picker_busy: false,
            new_private: String::new(),
            private_validation_lanes: std::collections::HashSet::new(),
            browse_generation: 0,
            native_browse_pending: false,
            operation_generation: 0,
            browse_path: None,
            browse_input: String::new(),
            browse_entries: Vec::new(),
            browse_loading: false,
            browse_folder: false,
            browse_catalog: false,
            attempts: 0,
            retry_at: Instant::now(),
            sort: Sort::Name,
            descending: false,
            playing: false,
            slideshow_at: Instant::now(),
            slideshow_wait_blocked: false,
            fit: initial_scale != crate::settings::InitialScaleMode::ActualSize,
            zoom: 1.0,
            pan: Vec2::ZERO,
            ui_zoom,
            include_exif: false,
            resolving_source_orders: false,
            started: Instant::now(),
            first_drawn: false,
            ui_frames: 0,
            updates: Default::default(),
            update_status: None,
            #[cfg(windows)]
            prepared_update: None,
            #[cfg(windows)]
            update_restart: false,
            #[cfg(windows)]
            automatic_update_attempt: None,
            cursor_hidden: false,
            cursor_hide_origin: None,
            restore_marked: false,
            first_photo_at: None,
            animation: None,
            animation_due: Instant::now(),
            animation_count: 0,
            #[cfg(feature = "motion-benchmark")]
            motion_probe: crate::motion_probe::Probe::from_env(),
            #[cfg(feature = "motion-benchmark")]
            motion_workload: None,
            #[cfg(feature = "motion-benchmark")]
            motion_alternate: None,
        };
        app.gallery
            .restore_grid_thumbnail_scale(app.config.grid_thumbnail_scale);
        app.config.grid_thumbnail_scale = app.gallery.grid_thumbnail_scale();
        app.gallery.restore_show_names(app.config.grid_show_names);
        app.gallery
            .set_filename_font_size(app.config.grid_filename_font_size);
        app.descending = app.config.descending;
        app.sort = Sort::ALL
            .into_iter()
            .find(|s| format!("{s:?}") == app.config.sort)
            .unwrap_or(Sort::Name);
        let _ = app.library.tx.send((
            u64::MAX,
            Command::RepeatPolicy {
                folder: app.config.folder_repeat,
                presentation: app.config.slideshow_repeat,
            },
        ));
        if let Some(p) = path {
            let _s = crate::startup_profile::span("initial_open");
            if slide {
                app.open_catalog(p, false)
            } else {
                app.open(p);
                app.close_on_startup_unlock_cancel = app.pending_private_open.is_some();
            }
        }
        app
    }
    fn tick_private_session(&mut self) {
        if let Some(privacy) = self.settings_writer.poll_privacy()
            && privacy != self.config.privacy
        {
            let locations_removed = self
                .policy
                .read()
                .is_ok_and(|policy| policy.has_removed_locations(&privacy));
            self.config.privacy = privacy;
            if self.privacy_session.external_config(&self.config.privacy) {
                // Invalidate UI proofs before an old decode or PIN reply can reach this frame.
                self.clear_locked_content();
                self.status = tr("privacy-rules-changed-in-another-window").into();
            } else if locations_removed && !self.unlocked {
                self.clear_locked_content();
            }
        }
        if let Some(restored) = self.privacy_session.poll()
            && restored
        {
            self.unlocked = true;
            self.private_canvas = PrivateCanvas::None;
            *self.policy.write().unwrap() = privacy::snapshot(&self.config.privacy, true);
            self.attempts = 0;
            self.retry_at = Instant::now();
            if self.dialog.is_unlock() {
                self.finish_unlock_dialog();
            } else {
                self.pin.clear();
            }
            self.resume_private_open();
        }
        if let Some(error) = self.privacy_session.error() {
            self.status = error.to_owned();
        }
    }
    pub(super) fn sync_unlocked_privacy_policy(&mut self) {
        let changed = self.policy.read().is_ok_and(|p| {
            !p.unlocked
                || p.folders != self.config.privacy.protected_folders
                || p.canonical_locations != self.config.privacy.confirmed_locations()
        });
        if changed {
            *self.policy.write().unwrap() = privacy::snapshot(&self.config.privacy, true);
        }
    }
    fn reset_privacy_form(&mut self) {
        self.pin.clear();
        self.pin_confirm.clear();
        self.change_pin = false;
        self.pin_error = None;
        self.pin_confirm_error = None;
        self.private_error = None;
        self.new_private.clear();
        self.private_picker_generation = self.private_picker_generation.wrapping_add(1);
        self.private_picker_busy = false;
    }
    fn submit_privacy_pin(&mut self) {
        if self.config.privacy.pin_hash.is_some() && !self.unlocked {
            return;
        }
        self.pin_error = None;
        self.pin_confirm_error = None;
        if !(4..=128).contains(&self.pin.len()) || !self.pin.bytes().all(|b| b.is_ascii_digit()) {
            self.pin_error = Some(tr("the-pin-must-contain-4-to-128-digits-2").into());
            return;
        }
        if self.pin != self.pin_confirm {
            self.pin_confirm_error = Some(tr("the-pins-do-not-match").into());
            return;
        }
        match privacy::set_pin(&mut self.config.privacy, &self.pin) {
            Ok(()) => {
                self.privacy_session.authenticated(&self.config.privacy);
                self.unlocked = true;
                self.pin.clear();
                self.pin_confirm.clear();
                self.change_pin = false;
                *self.policy.write().unwrap() = privacy::snapshot(&self.config.privacy, true);
                self.save();
            }
            Err(error) => self.pin_error = Some(error.to_string()),
        }
    }
    fn dialog_owner(&self) -> crate::native_dialog::Owner {
        crate::native_dialog::Owner {
            #[cfg(windows)]
            hwnd: self.hwnd,
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            window: self.native_dialog_window.clone(),
        }
    }

    fn pick_private_folder(&mut self) {
        if self.private_picker_busy || !self.unlocked {
            return;
        }
        self.private_picker_generation = self.private_picker_generation.wrapping_add(1);
        let token = self.private_picker_generation;
        let epoch = self.policy.read().map_or(0, |p| p.epoch);
        let (send, ctx, owner) = (self.send.clone(), self.ctx.clone(), self.dialog_owner());
        self.private_picker_busy = true;
        std::thread::spawn(move || {
            let result = crate::native_dialog::pick_folder(owner, None).map_err(|e| e.to_string());
            let _ = send.send(Event::PrivateFolderPicked(token, epoch, result));
            ctx.request_repaint();
        });
    }
    fn apply_private_folder_picker(
        &mut self,
        token: u64,
        epoch: u64,
        result: Result<Option<PathBuf>, String>,
    ) {
        if token != self.private_picker_generation {
            return;
        }
        self.private_picker_busy = false;
        if !self.unlocked
            || self.dialog != Dialog::Settings
            || self
                .ctx
                .data(|d| d.get_temp::<usize>(egui::Id::unique("settings-category")))
                != Some(3)
            || !self
                .policy
                .read()
                .is_ok_and(|p| p.unlocked && p.epoch == epoch)
        {
            return;
        }
        match result {
            Ok(Some(path)) => {
                self.new_private = display_path(&path);
                self.private_error = None;
            }
            Ok(None) => {}
            Err(error) => self.private_error = Some(error),
        }
    }
    pub(super) fn validate_private_directory(&mut self) {
        self.validate_private_directory_with(self.new_private.clone(), |path| {
            privacy::validate_directory(&path).map_err(|error| error.to_string())
        });
    }
    fn validate_private_directory_with(
        &mut self,
        input: String,
        validate: impl FnOnce(PathBuf) -> Result<PathBuf, String> + Send + 'static,
    ) {
        let path = PathBuf::from(input.trim());
        let lane = crate::thumbnails::path_lane(&path);
        if !self.private_validation_lanes.insert(lane) {
            return;
        }
        let token = self.operation_generation;
        let epoch = self.policy.read().map_or(0, |p| p.epoch);
        let send = self.send.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = validate(path);
            let _ = send.send(Event::PrivateFolderValidated(
                token, epoch, lane, input, result,
            ));
            ctx.request_repaint();
        });
    }
    fn allowed(&self, p: &std::path::Path) -> bool {
        if self
            .policy
            .read()
            .is_ok_and(|policy| policy.unlocked || policy.folders.is_empty())
        {
            return true;
        }
        self.media_authorizations
            .iter()
            .any(|proof| privacy::accept_authorized(&self.policy, proof, p))
            || privacy::allows_ui(&self.policy, p, &self.ctx)
    }
    fn restore_button_ready(&self, ctx: &egui::Context) -> bool {
        if let Some(first_photo_at) = self.first_photo_at {
            let remaining = Duration::from_millis(200).saturating_sub(first_photo_at.elapsed());
            if !remaining.is_zero() {
                ctx.request_repaint_after(remaining);
                return false;
            }
        } else if self.busy || self.photo_in_flight || self.photo.is_some() {
            return false;
        }
        true
    }
    fn finish_transition(&mut self) {
        if let Some(transition) = &self.transition {
            crate::startup_profile::value(
                "photo_reveal_finish_elapsed_ms",
                transition.elapsed().as_secs_f64() * 1000.0,
            );
        }
        self.transition = None;
    }
    fn tick_transition(&mut self, frame: u64, now: Instant, visible: bool) {
        self.tick_gallery_reveal(frame, now, visible);
        if let Some(transition) = &mut self.transition {
            transition.advance(frame, now, visible);
        }
        if let Some(transition) = &self.transition {
            if motion::elapsed_progress(
                transition.elapsed(),
                u64::from(self.config.transition_ms.clamp(100, 1000)),
            ) >= 1.0
            {
                self.finish_transition();
            } else {
                self.ctx.request_repaint_after(Duration::from_millis(16));
            }
        }
    }
    fn trace_photo_sample(&self, sample: &motion::MotionSample) {
        if self.transition.is_some()
            || self
                .first_photo_at
                .is_none_or(|at| at.elapsed() < Duration::from_secs(2))
        {
            crate::startup_profile::value("photo_reveal_alpha", f64::from(sample.new_alpha));
            crate::startup_profile::value(
                "photo_reveal_frame",
                self.ctx.cumulative_frame_nr() as f64,
            );
        }
    }
    fn paint_feedback(&mut self, ui: &egui::Ui, viewport: egui::Rect) {
        let Some(effect) = &self.feedback else {
            return;
        };
        let sample = motion::feedback_sample(
            effect.kind,
            motion::elapsed_progress(
                effect.started.elapsed(),
                motion::feedback_duration_ms(effect.kind),
            ),
            self.config.reduce_motion,
        );
        if sample.finished {
            self.feedback = None;
            self.ctx.request_repaint();
            return;
        }
        self.ctx.request_repaint_after(Duration::from_millis(16));
        if self.gallery.expanded || self.crop_session.is_some() {
            return;
        }
        let painter = ui.painter().with_clip_rect(viewport);
        if let Some(backdrop) = &effect.backdrop
            && self.allowed(&backdrop.path)
        {
            let rect = Self::photo_rect(
                self.geometry_viewport(viewport, backdrop.fit),
                backdrop.original,
                self.ctx.pixels_per_point(),
                backdrop.fit,
                backdrop.zoom,
                backdrop.pan,
            );
            painter.image(
                backdrop.texture.id(),
                rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        if matches!(
            effect.kind,
            motion::FeedbackKind::FavoriteAdded | motion::FeedbackKind::FavoriteRemoved
        ) {
            let center = viewport.center() + Vec2::new(0.0, sample.offset_y * viewport.height());
            let radius = 64.0 * sample.scale;
            let points = (0..10)
                .map(|i| {
                    let angle =
                        -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
                    let r = if i % 2 == 0 { radius } else { radius * 0.43 };
                    center + Vec2::new(angle.cos() * r, angle.sin() * r)
                })
                .collect();
            let points: Vec<egui::Pos2> = points;
            let color = Color32::from_rgba_unmultiplied(255, 205, 55, (sample.alpha * 255.0) as u8);
            // Share the fan vertices so only the outer contour is feathered.
            // Separate antialiased triangles leave translucent seams inside the star.
            let mut mesh = egui::Mesh::default();
            mesh.colored_vertex(center, color);
            for &point in &points {
                mesh.colored_vertex(point, color);
            }
            let feather = 1.0 / self.ctx.pixels_per_point();
            for i in 0..10 {
                let prev = points[(i + 9) % 10];
                let point = points[i];
                let next = points[(i + 1) % 10];
                let incoming = (point - prev).normalized();
                let outgoing = (next - point).normalized();
                // The points run clockwise in screen coordinates. Intersect the
                // offset edges, including at the concave valleys of the star.
                let n1 = Vec2::new(incoming.y, -incoming.x);
                let n2 = Vec2::new(outgoing.y, -outgoing.x);
                let miter = (n1 + n2).normalized();
                let offset = miter * (feather / miter.dot(n1));
                mesh.colored_vertex(point + offset, Color32::TRANSPARENT);
            }
            for i in 0..10_u32 {
                let next = (i + 1) % 10;
                mesh.add_triangle(0, 1 + i, 1 + next);
                mesh.add_triangle(1 + i, 11 + i, 11 + next);
                mesh.add_triangle(1 + i, 11 + next, 1 + next);
            }
            painter.add(egui::Shape::mesh(mesh));
        } else {
            let frame = effect.frame.as_ref();
            let current = self
                .texture
                .as_ref()
                .zip(self.photo.as_ref())
                .zip(self.displayed_path.as_ref());
            let (texture, original, path, fit, zoom, pan) = if let Some(frame) = frame {
                (
                    &frame.texture,
                    frame.original,
                    &frame.path,
                    frame.fit,
                    frame.zoom,
                    frame.pan,
                )
            } else if let Some(((texture, photo), path)) = current {
                (texture, photo.original, path, self.fit, self.zoom, self.pan)
            } else {
                return;
            };
            if !self.allowed(path) {
                return;
            }
            let rect = Self::photo_rect(
                self.geometry_viewport(viewport, fit),
                original,
                self.ctx.pixels_per_point(),
                fit,
                zoom,
                pan,
            );
            let rect = egui::Rect::from_center_size(
                rect.center() + Vec2::new(0.0, sample.offset_y * viewport.height()),
                rect.size() * sample.scale,
            );
            painter.image(
                texture.id(),
                rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                Color32::from_white_alpha((sample.alpha * 255.0) as u8),
            );
        }
    }
    fn paint_playback_feedback(&mut self, ui: &egui::Ui, viewport: egui::Rect) {
        if self.feedback.as_ref().is_some_and(|effect| {
            matches!(
                effect.kind,
                motion::FeedbackKind::Discard | motion::FeedbackKind::Restore
            )
        }) {
            self.playback_feedback = None;
            return;
        }
        let Some(effect) = &self.playback_feedback else {
            return;
        };
        let sample = motion::feedback_sample(
            effect.kind,
            motion::elapsed_progress(
                effect.started.elapsed(),
                motion::feedback_duration_ms(effect.kind),
            ),
            self.config.reduce_motion,
        );
        if sample.finished {
            self.playback_feedback = None;
            return;
        }
        self.ctx.request_repaint_after(Duration::from_millis(16));
        if self.gallery.expanded || self.crop_session.is_some() {
            return;
        }
        let painter = ui.painter().with_clip_rect(viewport);
        let center = viewport.center();
        let radius = 64.0 * sample.scale;
        let color = Color32::from_rgba_unmultiplied(
            effect.color.r(),
            effect.color.g(),
            effect.color.b(),
            (sample.alpha * 255.0) as u8,
        );
        if effect.kind == motion::FeedbackKind::PlaybackStarted {
            painter.add(egui::Shape::convex_polygon(
                vec![
                    center + Vec2::new(-0.42 * radius, -radius),
                    center + Vec2::new(radius, 0.0),
                    center + Vec2::new(-0.42 * radius, radius),
                ],
                color,
                egui::Stroke::NONE,
            ));
        } else {
            for x in [-0.55, 0.15] {
                painter.rect_filled(
                    egui::Rect::from_min_max(
                        center + Vec2::new(x * radius, -radius),
                        center + Vec2::new((x + 0.4) * radius, radius),
                    ),
                    3.0 * sample.scale,
                    color,
                );
            }
        }
    }
    fn paint_wrap_feedback(&mut self, ui: &egui::Ui, viewport: egui::Rect) {
        let Some(effect) = &self.wrap_feedback else {
            return;
        };
        let elapsed = effect.started.elapsed();
        let sample = motion::navigation_notice_sample(elapsed, self.config.reduce_motion);
        if sample.finished {
            self.wrap_feedback = None;
            return;
        }
        self.ctx
            .request_repaint_after(motion::navigation_notice_repaint_after(
                elapsed,
                self.config.reduce_motion,
            ));
        if self.gallery.expanded || self.crop_session.is_some() {
            return;
        }
        // A passive overlay above the foreground side panels; it creates no input area.
        let painter = ui
            .ctx()
            .layer_painter(navigation_notice_layer())
            .with_clip_rect(viewport);
        let center = viewport.center() - Vec2::new(0.0, 12.0);
        let color = Color32::from_rgba_unmultiplied(
            effect.color.r(),
            effect.color.g(),
            effect.color.b(),
            (sample.alpha * 255.0) as u8,
        );
        let scale = sample.scale;
        let font = egui::FontId::proportional(crate::theme::font_size(ui.ctx(), 27.0) * scale);
        let text = if let Some(text) = &effect.interval_text {
            text.clone()
        } else if effect.boundary {
            if effect.direction > 0 {
                tr("end-of-collection").to_owned()
            } else {
                tr("beginning-of-collection").to_owned()
            }
        } else if effect.direction > 0 {
            tr("back-to-the-beginning").to_owned()
        } else {
            tr("back-to-the-end").to_owned()
        };
        let text_size = painter
            .layout_no_wrap(text.clone(), font.clone(), color)
            .size();
        let badge_size = Vec2::new(
            (text_size.x + 36.0).max(120.0 * scale),
            text_size.y + 112.0 * scale,
        );
        let background = if effect.color.r() < 128 {
            Color32::WHITE
        } else {
            Color32::BLACK
        };
        painter.rect_filled(
            egui::Rect::from_center_size(center, badge_size),
            12.0,
            Color32::from_rgba_unmultiplied(
                background.r(),
                background.g(),
                background.b(),
                (sample.alpha * 200.0) as u8,
            ),
        );
        let icon_center = center - Vec2::new(0.0, text_size.y * 0.5 + 8.0 * scale);
        if effect.interval_text.is_some() {
            let radius = 25.0 * scale;
            let stroke = egui::Stroke::new(4.0 * scale, color);
            painter.circle_stroke(icon_center, radius, stroke);
            painter.line_segment(
                [icon_center + Vec2::new(0.0, -radius * 0.63), icon_center],
                stroke,
            );
            painter.line_segment(
                [
                    icon_center,
                    icon_center + Vec2::new(radius * 0.48, radius * 0.27),
                ],
                stroke,
            );
        } else {
            // Adapted from Google Material Symbols first_page / last_page (Apache-2.0);
            // see assets/icons/material-symbols. Mirroring selects the other boundary.
            let first = (effect.direction > 0) != effect.boundary;
            let mirror = if first { 1.0 } else { -1.0 };
            let unit = 6.0 * scale;
            painter.rect_filled(
                egui::Rect::from_center_size(
                    icon_center + Vec2::new(-5.0 * mirror * unit, 0.0),
                    Vec2::new(2.0 * unit, 12.0 * unit),
                ),
                0.0,
                color,
            );
            let point = |x: f32, y: f32| icon_center + Vec2::new(x * mirror * unit, y * unit);
            painter.add(egui::Shape::line(
                vec![point(5.7, -5.3), point(0.4, 0.0), point(5.7, 5.3)],
                egui::Stroke::new(2.0 * unit, color),
            ));
        }
        painter.text(
            center + Vec2::new(0.0, 28.0 * scale),
            egui::Align2::CENTER_TOP,
            text,
            font,
            color,
        );
    }
    fn playback_feedback_color(&self) -> Color32 {
        let Some((photo, pixels)) = self.photo.as_ref().zip(self.displayed_pixels.as_ref()) else {
            return Color32::WHITE;
        };
        let viewport = self.photo_viewport;
        if !viewport.is_positive() {
            return Color32::WHITE;
        }
        let rect = Self::photo_rect(
            self.geometry_viewport(viewport, self.fit),
            photo.original,
            self.ctx.pixels_per_point(),
            self.fit,
            self.zoom,
            self.pan,
        );
        playback_icon_color(pixels, rect, viewport.center())
    }
    fn photo_rect(
        viewport: egui::Rect,
        original: [u32; 2],
        dpi: f32,
        fit: bool,
        zoom: f32,
        pan: Vec2,
    ) -> egui::Rect {
        let native = Vec2::new(original[0] as f32, original[1] as f32) / dpi;
        let factor = if fit {
            (viewport.width() / native.x).min(viewport.height() / native.y)
        } else {
            zoom
        };
        egui::Rect::from_center_size(viewport.center() + pan, native * factor)
    }
    fn fit_area(
        canvas: egui::Rect,
        enabled: bool,
        fullscreen: bool,
        dock_height: f32,
    ) -> egui::Rect {
        if !enabled {
            return canvas;
        }
        let top = if fullscreen {
            chrome::HEADER + 24.0
        } else {
            0.0
        };
        let bottom = crate::gallery::STRIP_HEIGHT + 5.0 + dock_height;
        let available = (canvas.height() - 1.0).max(0.0);
        let top = top.min(available);
        let bottom = bottom.min((available - top).max(0.0));
        egui::Rect::from_min_max(
            canvas.min + egui::vec2(0.0, top),
            canvas.max - egui::vec2(0.0, bottom),
        )
    }
    fn fit_area_for_visible_panels(&self, canvas: egui::Rect, dock_height: f32) -> egui::Rect {
        Self::fit_area(
            canvas,
            self.fit_between_visible_panels && self.overlay && self.crop_session.is_none(),
            self.uses_floating_header(),
            dock_height,
        )
    }
    fn scale_rect(&self, target: egui::Rect, now: Instant) -> egui::Rect {
        let Some(animation) = self.scale_animation.as_ref().filter(|a| {
            !self.config.reduce_motion && self.displayed_path.as_ref() == Some(&a.path)
        }) else {
            return target;
        };
        let t = (now
            .saturating_duration_since(animation.started)
            .as_secs_f32()
            / 0.18)
            .clamp(0.0, 1.0);
        let t = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
        egui::Rect::from_min_max(
            animation.from.min.lerp(target.min, t),
            animation.from.max.lerp(target.max, t),
        )
    }
    fn current_scale_rect(&self, now: Instant) -> Option<egui::Rect> {
        let photo = self.photo.as_ref()?;
        if !self.photo_viewport.is_positive() || self.texture.is_none() {
            return None;
        }
        let target = Self::photo_rect(
            self.geometry_viewport(self.photo_viewport, self.fit),
            photo.original,
            self.ctx.pixels_per_point(),
            self.fit,
            self.zoom,
            self.pan,
        );
        Some(self.scale_rect(target, now))
    }
    fn begin_scale_animation(&mut self) {
        self.smooth_zoom = None;
        let now = Instant::now();
        let from = self.current_scale_rect(now);
        self.scale_animation = if self.config.reduce_motion || self.crop_session.is_some() {
            None
        } else {
            from.zip(self.displayed_path.clone())
                .map(|(from, path)| ScaleAnimation {
                    from,
                    started: now,
                    path,
                })
        };
        if self.scale_animation.is_some() {
            self.ctx.request_repaint();
        }
    }
    // Convert the currently displayed rectangle to manual geometry before a
    // direct manipulation, so interrupted animation does not jump to its target.
    fn interrupt_scale_animation(&mut self, now: Instant) {
        if self.scale_animation.is_none() {
            return;
        }
        let current = self.current_scale_rect(now);
        self.scale_animation = None;
        if let (Some(rect), Some(photo)) = (current, self.photo.as_ref()) {
            let native = Vec2::new(photo.original[0] as f32, photo.original[1] as f32)
                / self.ctx.pixels_per_point();
            if native.x > 0.0 && rect.is_positive() {
                self.zoom = rect.width() / native.x;
                self.pan = rect.center() - self.photo_viewport.center();
                self.fit = false;
            }
        }
    }

    fn set_pinned_controls(&mut self, visible: bool) {
        if self.overlay != visible && self.fit && self.fit_between_visible_panels {
            self.begin_scale_animation();
        }
        self.overlay = visible;
        if self.config.pinned_controls != visible {
            self.config.pinned_controls = visible;
            self.save();
        }
    }

    fn effective_fit_between_panels(&self) -> bool {
        self.overlay && self.fit_between_visible_panels
    }

    fn cycle_image_scale(&mut self) {
        self.begin_scale_animation();
        self.keyboard_pan = None;
        self.finish_transition();
        if self.fit {
            if !self.overlay || self.fit_between_visible_panels {
                self.fit = false;
            } else {
                self.fit_between_visible_panels = true;
            }
        } else if (self.zoom - 1.0).abs() < 0.001 {
            self.fit = true;
            self.fit_between_visible_panels = false;
        } else {
            self.fit = false;
        }
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
    }
    fn geometry_viewport(&self, canvas: egui::Rect, fit: bool) -> egui::Rect {
        if fit && self.fit_viewport.is_positive() {
            self.fit_viewport
        } else {
            canvas
        }
    }
    fn leave_fit(&mut self, dpi: f32) {
        self.interrupt_scale_animation(Instant::now());
        if !self.fit {
            return;
        }
        if let Some(photo) = &self.photo {
            // Keyboard input can arrive after drain() loads a photo but before the
            // first UI frame has stored its viewport. Reconstruct that frame's
            // canvas instead of using Rect::NOTHING and producing NaNs.
            let canvas = if self.photo_viewport.is_positive() {
                self.photo_viewport
            } else {
                let content = self.ctx.content_rect();
                if self.config.fullscreen {
                    content
                } else {
                    egui::Rect::from_min_max(
                        content.min + egui::vec2(0.0, self.window_header_height(&self.ctx)),
                        content.max,
                    )
                }
            };
            let fit = if self.fit_viewport.is_positive() {
                self.fit_viewport
            } else {
                let style = self.ctx.global_style();
                let row = self
                    .ctx
                    .fonts_mut(|fonts| fonts.row_height(&egui::TextStyle::Button.resolve(&style)));
                let dock_height = style
                    .spacing
                    .interact_size
                    .y
                    .max(row + 2.0 * style.spacing.button_padding.y)
                    + 12.0;
                self.fit_area_for_visible_panels(canvas, dock_height)
            };
            let native = Vec2::new(photo.original[0] as f32, photo.original[1] as f32) / dpi;
            if canvas.is_positive() && fit.is_positive() && native.x > 0.0 && native.y > 0.0 {
                let zoom = (fit.width() / native.x).min(fit.height() / native.y);
                let pan_delta = fit.center() - canvas.center();
                if zoom.is_finite() && pan_delta.x.is_finite() && pan_delta.y.is_finite() {
                    self.zoom = zoom;
                    self.pan += pan_delta;
                }
            }
        }
        self.fit = false;
    }
    #[allow(clippy::too_many_arguments)]
    fn paint_layer(
        painter: &egui::Painter,
        viewport: egui::Rect,
        texture: &egui::TextureHandle,
        image_rect: egui::Rect,
        alpha: f32,
        scale: f32,
        offset: f32,
        opaque_plane: bool,
        additive: bool,
    ) {
        if alpha <= 0.0 {
            return;
        }
        let shift = Vec2::new(offset * viewport.width(), 0.0);
        let plane = viewport.translate(shift);
        let clip = viewport.intersect(plane);
        if clip.width() <= 0.0 || clip.height() <= 0.0 {
            return;
        }
        let painter = painter.with_clip_rect(clip);
        if opaque_plane {
            painter.rect_filled(plane, 0, Color32::BLACK);
        }
        let rect =
            egui::Rect::from_center_size(image_rect.center() + shift, image_rect.size() * scale);
        painter.image(
            texture.id(),
            rect,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            Self::transition_tint(alpha, additive),
        );
    }
    fn transition_tint(alpha: f32, additive: bool) -> Color32 {
        let alpha = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        if additive {
            Color32::from_rgb_additive(alpha, alpha, alpha)
        } else {
            Color32::from_white_alpha(alpha)
        }
    }
    fn paint_crop_photo(&self, ui: &egui::Ui, viewport: egui::Rect) -> bool {
        if !self
            .displayed_path
            .as_ref()
            .is_some_and(|path| self.allowed(path))
        {
            return false;
        }
        let Some((texture, photo)) = self.texture.as_ref().zip(self.photo.as_ref()) else {
            return false;
        };
        let image = Self::photo_rect(
            viewport,
            photo.original,
            ui.ctx().pixels_per_point(),
            self.fit,
            self.zoom,
            self.pan,
        );
        // The fitting rectangle reserves room for tools, but moving or zooming
        // must not clip the photo to that initial rectangle.
        Self::paint_layer(
            ui.painter(),
            ui.max_rect(),
            texture,
            image,
            1.0,
            1.0,
            0.0,
            false,
            false,
        );
        true
    }
    fn paint_pending_photo(&mut self, ui: &egui::Ui, viewport: egui::Rect) -> bool {
        // A fast navigation must keep its outgoing frame continuous until the
        // incoming texture is ready. Painting black here and then reusing this
        // frame as the fade's old layer made it visibly disappear and return.
        if !self.photo_in_flight || self.discard_expired_pending_photo() {
            return false;
        }
        let Some(previous) = self
            .pending_previous
            .as_ref()
            .filter(|p| self.allowed(&p.path))
        else {
            return false;
        };
        let rect = Self::photo_rect(
            self.geometry_viewport(viewport, previous.fit),
            previous.original,
            ui.ctx().pixels_per_point(),
            previous.fit,
            previous.zoom,
            previous.pan,
        );
        Self::paint_layer(
            ui.painter(),
            viewport,
            &previous.texture,
            rect,
            1.0,
            1.0,
            0.0,
            false,
            false,
        );
        ui.ctx().request_repaint_after(Duration::from_millis(16));
        true
    }

    fn discard_expired_pending_photo(&mut self) -> bool {
        let expired = self
            .loading_started
            .is_none_or(|started| started.elapsed() >= Duration::from_millis(150));
        if expired {
            // Once the loading canvas replaces this image, a newer request
            // must not bring it back by restarting the loading timer.
            self.pending_previous = None;
        }
        expired
    }
    fn paint_rotation(&self, ui: &egui::Ui, viewport: egui::Rect) -> Option<bool> {
        let rotation = self.rotation.as_ref()?;
        let frame = &rotation.frame;
        if self.path.as_ref() != Some(&frame.path) || !self.allowed(&frame.path) {
            return None;
        }
        let t = if self.config.reduce_motion {
            1.0
        } else {
            (rotation.started.elapsed().as_secs_f32() / 0.56).min(1.0)
        };
        let angle = motion::rotation_fraction(t)
            * std::f32::consts::FRAC_PI_2
            * if rotation.clockwise { 1.0 } else { -1.0 };
        let rect = Self::photo_rect(
            self.geometry_viewport(viewport, frame.fit),
            frame.original,
            ui.ctx().pixels_per_point(),
            frame.fit,
            frame.zoom,
            frame.pan,
        );
        let (sin, cos) = angle.sin_cos();
        let size = if frame.fit {
            let original = egui::vec2(frame.original[0] as f32, frame.original[1] as f32);
            let bounds = egui::vec2(
                original.x * cos.abs() + original.y * sin.abs(),
                original.x * sin.abs() + original.y * cos.abs(),
            );
            let fit_viewport = self.geometry_viewport(viewport, true);
            original * (fit_viewport.width() / bounds.x).min(fit_viewport.height() / bounds.y)
        } else {
            rect.size()
        };
        let mut mesh = egui::Mesh::with_texture(frame.texture.id());
        for (corner, uv) in [
            (egui::vec2(-0.5, -0.5), egui::pos2(0.0, 0.0)),
            (egui::vec2(0.5, -0.5), egui::pos2(1.0, 0.0)),
            (egui::vec2(0.5, 0.5), egui::pos2(1.0, 1.0)),
            (egui::vec2(-0.5, 0.5), egui::pos2(0.0, 1.0)),
        ] {
            let v = corner * size;
            mesh.vertices.push(egui::epaint::Vertex {
                pos: rect.center() + egui::vec2(v.x * cos - v.y * sin, v.x * sin + v.y * cos),
                uv,
                color: Color32::WHITE,
            });
        }
        mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
        ui.painter().with_clip_rect(viewport).add(mesh);
        Some(true)
    }
    fn tick_rotation(&mut self) {
        let Some(rotation) = &self.rotation else {
            return;
        };
        let stale = self.path.as_ref() != Some(&rotation.frame.path);
        let finished =
            self.config.reduce_motion || rotation.started.elapsed() >= Duration::from_millis(560);
        let reload_finished = rotation.reload_started && !self.photo_in_flight;
        if stale || reload_finished && (finished || self.texture.is_none()) {
            self.rotation = None;
            self.finish_transition();
        } else if !finished {
            self.ctx.request_repaint_after(Duration::from_millis(16));
        }
    }
    #[cfg(feature = "motion-benchmark")]
    fn paint_photo(&self, ui: &egui::Ui, viewport: egui::Rect) -> bool {
        if let Some(painted) = self.paint_gallery_reveal(ui, viewport) {
            return painted;
        }
        if self.crop_session.is_some() {
            return self.paint_crop_photo(ui, viewport);
        }
        if let Some(painted) = self.paint_rotation(ui, viewport) {
            return painted;
        }
        if !self
            .displayed_path
            .as_ref()
            .is_some_and(|p| self.allowed(p))
        {
            return false;
        }
        let Some((texture, photo)) = self.texture.as_ref().zip(self.photo.as_ref()) else {
            return false;
        };
        let sample = self.motion_workload.map(|w| w.sample).unwrap_or_else(|| {
            self.transition
                .as_ref()
                .map(|t| t.sample(self.config.transition_ms))
                .unwrap_or_else(|| motion::sample(TransitionStyle::None, 1.0, 1, false, true))
        });
        if self.motion_workload.is_some_and(|w| w.two_layers) {
            let rect = Self::photo_rect(
                self.geometry_viewport(viewport, true),
                photo.original,
                ui.ctx().pixels_per_point(),
                true,
                1.0,
                Vec2::ZERO,
            );
            Self::paint_layer(
                ui.painter(),
                viewport,
                texture,
                rect,
                sample.old_alpha,
                1.0,
                sample.old_offset,
                sample.opaque_planes,
                false,
            );
        }
        if let Some(previous) = self
            .transition
            .as_ref()
            .and_then(|t| t.previous.as_ref())
            .filter(|p| self.motion_workload.is_none() && self.allowed(&p.path))
        {
            let rect = Self::photo_rect(
                self.geometry_viewport(viewport, previous.fit),
                previous.original,
                ui.ctx().pixels_per_point(),
                previous.fit,
                previous.zoom,
                previous.pan,
            );
            Self::paint_layer(
                ui.painter(),
                viewport,
                &previous.texture,
                rect,
                sample.old_alpha,
                1.0,
                sample.old_offset,
                sample.opaque_planes,
                false,
            );
        }
        let rect = if let Some(w) = self.motion_workload {
            let base = Self::photo_rect(
                self.geometry_viewport(viewport, true),
                photo.original,
                ui.ctx().pixels_per_point(),
                true,
                1.0,
                Vec2::ZERO,
            );
            egui::Rect::from_center_size(
                base.center()
                    + Vec2::new(
                        w.pan_fraction[0] * viewport.width(),
                        w.pan_fraction[1] * viewport.height(),
                    ),
                base.size() * w.zoom_factor,
            )
        } else {
            Self::photo_rect(
                self.geometry_viewport(viewport, self.fit),
                photo.original,
                ui.ctx().pixels_per_point(),
                self.fit,
                self.zoom,
                self.pan,
            )
        };
        let rect = if self.motion_workload.is_none() {
            self.scale_rect(rect, Instant::now())
        } else {
            rect
        };
        Self::paint_layer(
            ui.painter(),
            viewport,
            if self.motion_workload.is_some_and(|w| w.two_layers) {
                self.motion_alternate.as_ref().unwrap_or(texture)
            } else {
                texture
            },
            rect,
            sample.new_alpha,
            sample.new_scale,
            sample.new_offset,
            sample.opaque_planes,
            self.motion_workload
                .is_some_and(|w| w.two_layers && !w.sample.opaque_planes)
                || self.motion_workload.is_none()
                    && self.transition.as_ref().is_some_and(|t| {
                        !t.opening
                            && matches!(
                                t.style,
                                TransitionStyle::CrossFade | TransitionStyle::FadeZoom
                            )
                    }),
        );
        self.trace_photo_sample(&sample);
        sample.new_alpha > 0.0
    }
    #[cfg(not(feature = "motion-benchmark"))]
    fn paint_photo(&self, ui: &egui::Ui, viewport: egui::Rect) -> bool {
        if let Some(painted) = self.paint_gallery_reveal(ui, viewport) {
            return painted;
        }
        if self.crop_session.is_some() {
            return self.paint_crop_photo(ui, viewport);
        }
        if let Some(painted) = self.paint_rotation(ui, viewport) {
            return painted;
        }
        if !self
            .displayed_path
            .as_ref()
            .is_some_and(|p| self.allowed(p))
        {
            return false;
        }
        let Some((texture, photo)) = self.texture.as_ref().zip(self.photo.as_ref()) else {
            return false;
        };
        let sample = self
            .transition
            .as_ref()
            .map(|t| t.sample(self.config.transition_ms))
            .unwrap_or_else(|| motion::sample(TransitionStyle::None, 1.0, 1, false, true));
        if let Some(previous) = self
            .transition
            .as_ref()
            .and_then(|t| t.previous.as_ref())
            .filter(|p| self.allowed(&p.path))
        {
            let rect = Self::photo_rect(
                self.geometry_viewport(viewport, previous.fit),
                previous.original,
                ui.ctx().pixels_per_point(),
                previous.fit,
                previous.zoom,
                previous.pan,
            );
            Self::paint_layer(
                ui.painter(),
                viewport,
                &previous.texture,
                rect,
                sample.old_alpha,
                1.0,
                sample.old_offset,
                sample.opaque_planes,
                false,
            );
        }
        let rect = Self::photo_rect(
            self.geometry_viewport(viewport, self.fit),
            photo.original,
            ui.ctx().pixels_per_point(),
            self.fit,
            self.zoom,
            self.pan,
        );
        let rect = self.scale_rect(rect, Instant::now());
        Self::paint_layer(
            ui.painter(),
            viewport,
            texture,
            rect,
            sample.new_alpha,
            sample.new_scale,
            sample.new_offset,
            sample.opaque_planes,
            self.transition.as_ref().is_some_and(|t| {
                !t.opening
                    && matches!(
                        t.style,
                        TransitionStyle::CrossFade | TransitionStyle::FadeZoom
                    )
            }),
        );
        self.trace_photo_sample(&sample);
        sample.new_alpha > 0.0
    }
    fn gallery_reset(&mut self, context: crate::gallery::Context) {
        self.refresh_gallery_source(context, false);
    }
    fn refresh_gallery_source(&mut self, context: crate::gallery::Context, preserve_removal: bool) {
        let context = if context == crate::gallery::Context::Slideshow
            && self.collection_active
            && self.view.as_ref().is_some_and(|v| v.mixed)
        {
            crate::gallery::Context::Playback
        } else {
            context
        };
        self.grid_inflight = None;
        self.grid_continue = None;
        self.grid_click = None;
        self.grid_verifying = false;
        self.library.cancel_gallery_request();
        self.gallery
            .invalidate_for_refresh(&self.ctx, preserve_removal);
        self.gallery.context = context;
        match context {
            crate::gallery::Context::Playback => {
                self.grid_seed = None;
                self.playback_request = None;
            }
            crate::gallery::Context::Folder => {
                self.library.track_gallery_request(self.gallery.generation);
                let _ = self.library.tx.send((
                    self.gallery.generation,
                    Command::GalleryFolderSnapshot {
                        path: self.path.clone(),
                        root: self.gallery.folder_root(),
                        recursive: self.config.folder_recursive,
                        sort: self.sort,
                        descending: self.descending,
                    },
                ));
            }
            crate::gallery::Context::Favorites => {
                if let Some(query) = self.favorite_query() {
                    let locked_paths =
                        (!query.permitted(&self.policy)).then(|| Arc::new(self.favorites.clone()));
                    self.gallery.set_favorite_database(query, locked_paths);
                } else {
                    self.gallery
                        .set_source(crate::gallery::Source::Favorites(Arc::new(
                            self.favorites.clone(),
                        )));
                }
            }
            crate::gallery::Context::Slideshow => {
                self.gallery.set_source(crate::gallery::Source::Prepared(
                    self.mix_sources(),
                    self.config.slideshow_repeat,
                ));
            }
        }
    }
    fn gallery_expand(&mut self) {
        if (self.busy || self.gallery_dirty)
            && self.gallery.context != crate::gallery::Context::Favorites
        {
            if !self.gallery_open_pending {
                self.ctx.data_mut(|d| {
                    d.insert_temp(
                        egui::Id::unique("gallery-pending-needs-refresh"),
                        !self.gallery_dirty,
                    )
                });
                self.cancel_grid_selection();
                self.gallery.invalidate_for_refresh(&self.ctx, false);
            }
            self.gallery_open_pending = true;
            self.gallery.expanded = true;
            self.gallery.request_grid_focus();
            self.playing = false;
            return;
        }
        if self.gallery_open_pending && self.gallery.expanded {
            // Dirty library commands refresh the source on reply. A pending
            // navigation command does not, so request its source exactly once.
            let needs_refresh = self.ctx.data_mut(|d| {
                let id = egui::Id::unique("gallery-pending-needs-refresh");
                let needs = d.get_temp::<bool>(id).unwrap_or(false);
                d.remove::<bool>(id);
                needs
            });
            self.gallery_open_pending = false;
            if needs_refresh && self.gallery.source.is_none() {
                self.gallery_reset(self.gallery.context);
            }
            return;
        }
        self.gallery_open_pending = false;
        self.cancel_grid_selection();
        let planned = planned_grid_requested(
            self.collection_active,
            self.view.as_ref().is_some_and(|v| v.mixed),
        );
        self.gallery.expanded = true;
        self.playing = false;
        // Returning from a photo to the same folder/favorites changes presentation,
        // not the collection. Retain its page and bounded thumbnail cache. Mutating
        // library commands and privacy changes still take the hard invalidation path.
        let policy_changed = self.gallery.sync_policy(&self.policy);
        let reusable = !policy_changed
            && !self.gallery_dirty
            && !planned
            && match (self.gallery.context, self.gallery.source.as_ref()) {
                (crate::gallery::Context::Folder, Some(crate::gallery::Source::Paths(_))) => {
                    self.view.as_ref().is_some_and(|view| {
                        !view.catalog
                            && !view.mixed
                            && self
                                .gallery
                                .folder_root()
                                .as_ref()
                                .is_some_and(|root| same_folder(root, &view.root))
                    })
                }
                (
                    crate::gallery::Context::Favorites,
                    Some(
                        crate::gallery::Source::Favorites(_)
                        | crate::gallery::Source::VerifiedFavorites(_)
                        | crate::gallery::Source::FavoriteDatabase(_),
                    ),
                ) => true,
                _ => false,
            };
        if reusable {
            self.gallery.reopen_current(self.path.as_ref());
            return;
        }
        if planned {
            self.gallery_reset(crate::gallery::Context::Playback);
        } else if self.collection_active
            && self.view.as_ref().is_some_and(|v| v.catalog && !v.mixed)
        {
            self.gallery_reset(crate::gallery::Context::Slideshow);
        } else {
            self.gallery_reset(self.gallery.context);
        }
    }
    fn cancel_grid_selection(&mut self) {
        self.gallery_open_pending = false;
        self.gallery_open_queued = None;
        self.grid_inflight = None;
        self.grid_continue = None;
        self.grid_click = None;
        self.grid_verifying = false;
    }
    fn request_gallery_select(&mut self, item: crate::gallery::Item) {
        if let Some(start) = planned_selection_page(self.gallery.is_playback_grid(), &item) {
            self.grid_inflight = None;
            self.grid_continue = Some(start);
            self.grid_click = Some(item);
            self.grid_verifying = true;
        } else {
            if self.gallery.expanded {
                self.gallery_open_queued = Some(item);
            } else {
                self.gallery_select(item);
            }
        }
    }
    fn gallery_select(&mut self, item: crate::gallery::Item) {
        let prepared = self.gallery.is_prepared();
        let opening_from_grid = self.gallery.expanded;
        let reveal = opening_from_grid
            .then(|| self.prepare_gallery_reveal(&item))
            .flatten();
        if opening_from_grid {
            self.gallery.prepare_detail_selection(item.index);
            self.clear();
            self.feedback = None;
            self.restore_feedback_path = None;
            self.busy = true;
        }
        self.gallery_reveal = reveal;
        self.playing = false;
        self.gallery.expanded = false;
        if let Some(pick) = item.playback {
            if pick.target.offset != 0 {
                let planned = self.gallery.is_playback_grid();
                if planned {
                    self.grid_inflight = None;
                    self.grid_continue = None;
                }
                let command = if planned {
                    Command::StepPlaybackGrid {
                        version: pick.version,
                        current: pick.current,
                        target: pick.target,
                    }
                } else {
                    Command::StepPreview {
                        version: pick.version,
                        current: pick.current,
                        target: pick.target,
                    }
                };
                self.command(command);
                if planned {
                    self.planned_navigation = Some(self.generation);
                    self.status = tr("jumping-in-the-playback-order").into();
                }
            } else if opening_from_grid {
                self.request(item.path, vec![]);
            }
            return;
        }
        if opening_from_grid && self.gallery.context == crate::gallery::Context::Folder {
            // The thumbnail already identifies the file. Decode it while the
            // library resolves its position and neighboring paths separately.
            self.request(item.path.clone(), Vec::new());
        }
        if self.gallery.context == crate::gallery::Context::Folder
            && self
                .view
                .as_ref()
                .is_some_and(|v| v.catalog || v.mixed || v.root.as_os_str().is_empty())
        {
            self.collection_active = false;
            self.command(Command::Open(
                item.path,
                self.sort,
                self.descending,
                self.config.folder_recursive,
            ));
            return;
        }
        match self.gallery.context {
            crate::gallery::Context::Favorites => {
                self.collection_active = false;
                if let Some(query) = self.gallery.favorite_database_query() {
                    self.command(Command::FavoritesInOrder(query, Some(item.path)));
                    return;
                }
                let Some(paths) = self.gallery.favorites_snapshot() else {
                    return;
                };
                if !paths.contains(&item.path) {
                    return;
                }
                self.command(Command::FavoritesAt(
                    paths,
                    item.path,
                    self.favorites.clone(),
                ));
                return;
            }
            crate::gallery::Context::Slideshow
                if prepared
                    || !self.collection_active
                    || !self.view.as_ref().is_some_and(|v| v.mixed) =>
            {
                let Some(root) = item.root.clone() else {
                    self.status = tr("the-source-is-missing").into();
                    self.busy = false;
                    return;
                };
                self.collection_active = true;
                self.command(Command::GalleryMix {
                    sources: self.config.slideshow_sources.clone(),
                    exif: self.include_exif,
                    favorites: self.favorites.clone(),
                    target: (item.path, root, item.source_position),
                });
                return;
            }
            _ => {}
        }
        self.command(Command::GalleryJump {
            path: item.path,
            root: item.root,
            position: item.source_position,
        });
    }
    fn save(&mut self) {
        if self.settings_recovery == Some(crate::settings::SettingsRecovery::Unreadable) {
            return;
        }
        self.privacy_session.configure(&self.config.privacy);
        self.settings_writer.queue(
            self.config.clone(),
            self.settings_path.clone(),
            self.ctx.clone(),
        );
    }
    fn favorite_order(&self) -> (Sort, bool) {
        let order = match self.config.favorite_sort.as_str() {
            "Name" => Sort::Name,
            "Path" => Sort::Path,
            "Modified" => Sort::Modified,
            "Created" => Sort::Created,
            "Size" => Sort::Size,
            "Shuffle" => Sort::Shuffle,
            _ => Sort::Favorites,
        };
        (order, self.config.favorite_descending)
    }
    fn favorite_query(&self) -> Option<crate::photo_favorites::Query> {
        self.favorite_store.as_ref()?;
        let (order, descending) = self.favorite_order();
        Some(crate::photo_favorites::Query {
            settings: self.settings_path.clone(),
            order,
            descending,
            shuffle_seed: self.favorite_shuffle_seed,
            privacy_epoch: self.policy.read().ok()?.epoch,
            verified: None,
            cache: Default::default(),
        })
    }
    fn change_favorite_order(&mut self, order: Sort, descending: bool) {
        if order == Sort::Shuffle && self.favorite_order().0 != Sort::Shuffle {
            self.favorite_shuffle_seed = rand::random();
        }
        self.config.favorite_sort = format!("{order:?}");
        self.config.favorite_descending = descending;
        self.save();
        if let Some(query) = self.favorite_query() {
            self.gallery.reorder_favorite_database(query);
        }
        if !self.gallery.expanded
            && let Some(query) = self.gallery.favorite_database_query()
        {
            let current = self
                .displayed_path
                .clone()
                .filter(|path| self.favorites.contains(path));
            self.command(Command::FavoritesInOrder(query, current));
        }
    }
    fn edit_favorites(&mut self, remove: &[PathBuf], add: &[PathBuf]) -> bool {
        if remove.is_empty() && add.is_empty() {
            return true;
        }
        if !self
            .favorite_store
            .as_mut()
            .is_some_and(|store| store.edit(remove, add).is_ok())
        {
            self.status = tr("could-not-save-photo-favorites").into();
            return false;
        }
        self.favorites.retain(|path| !remove.contains(path));
        for path in add {
            if !self.favorites.contains(path) {
                self.favorites.push(path.clone());
            }
        }
        self.favorites_snapshot = None;
        true
    }
    fn set_photo_favorite(&mut self, path: &PathBuf, value: bool) -> bool {
        let paths = std::slice::from_ref(path);
        if value {
            self.edit_favorites(&[], paths)
        } else {
            self.edit_favorites(paths, &[])
        }
    }
    fn relocate_favorite(&mut self, source: &Path, destination: &Path) {
        if !self.favorites.iter().any(|path| path == source) {
            return;
        }
        if !self
            .favorite_store
            .as_mut()
            .is_some_and(|store| store.relocate(source, destination).is_ok())
        {
            self.status = tr("could-not-save-photo-favorites").into();
            return;
        }
        if self.favorites.iter().any(|path| path == destination) {
            self.favorites.retain(|path| path != source);
        } else if let Some(path) = self.favorites.iter_mut().find(|path| *path == source) {
            *path = destination.to_path_buf();
        }
        self.favorites_snapshot = None;
    }
    fn remove_deleted_favorite(&mut self, path: &Path) {
        let removed: Vec<_> = self
            .favorites
            .iter()
            .filter(|p| same_folder(p, path))
            .cloned()
            .collect();
        self.edit_favorites(&removed, &[]);
    }
    fn command(&mut self, c: Command) {
        match &c {
            Command::Open(_, sort, _, _)
            | Command::OpenFolder { sort, .. }
            | Command::Sort(sort, _) => {
                self.library
                    .folder_exif_requested
                    .store(*sort == Sort::Exif, Ordering::Release);
            }
            _ => {}
        }
        if let Some(pending) = &self.pending_private_open {
            let replaces_open = match &c {
                Command::Open(path, ..) => path != pending,
                Command::OpenFolder { current, .. } => current.as_ref() != Some(pending),
                Command::Catalog { .. }
                | Command::Mix { .. }
                | Command::GalleryMix { .. }
                | Command::Favorites(..)
                | Command::FavoritesAt(..)
                | Command::FavoritesInOrder(..)
                | Command::Clear => true,
                _ => false,
            };
            if replaces_open {
                self.clear();
            }
        }
        if matches!(
            &c,
            Command::Open(..)
                | Command::OpenFolder { .. }
                | Command::Catalog { .. }
                | Command::Mix { .. }
                | Command::GalleryMix { .. }
                | Command::Favorites(..)
                | Command::FavoritesAt(..)
                | Command::FavoritesInOrder(..)
                | Command::Clear
        ) {
            self.library.cancel_scans();
            self.pending_explicit_photo = match &c {
                Command::Open(path, ..) => Some(path.clone()),
                _ => None,
            };
            self.collection_session = self.collection_session.wrapping_add(1);
        }
        self.ready_wrap = None;
        // Favorites replaces an in-memory path list and does not mutate a catalog.
        if matches!(
            &c,
            Command::Favorites(..) | Command::FavoritesAt(..) | Command::FavoritesInOrder(..)
        ) {
            self.content_requested = true;
            self.loading_started = Some(Instant::now());
            self.planned_warning = None;
            self.generation += 1;
            self.busy = true;
            self.gallery_dirty = false;
            if self.library.tx.send((self.generation, c)).is_err() {
                self.busy = false;
                self.loading_started = None;
                self.status = tr("the-library-could-not-be-loaded").into();
            }
            return;
        }
        if matches!(
            &c,
            Command::Open(..)
                | Command::OpenFolder { .. }
                | Command::Catalog { .. }
                | Command::Mix { .. }
                | Command::GalleryMix { .. }
                | Command::Favorites(..)
        ) {
            self.content_requested = true;
            self.loading_started = Some(Instant::now());
        }
        self.planned_warning = None;
        if self.gallery.is_playback()
            && matches!(
                &c,
                Command::Step(..)
                    | Command::StepPreview { .. }
                    | Command::StepPlaybackGrid { .. }
                    | Command::Jump(..)
                    | Command::GalleryJump { .. }
            )
        {
            self.gallery.begin_playback();
        }
        if matches!(
            &c,
            Command::Open(..)
                | Command::Catalog { .. }
                | Command::OpenFolder { .. }
                | Command::Mix { .. }
                | Command::GalleryMix { .. }
                | Command::SourceOrder { .. }
                | Command::ResetSource(..)
                | Command::StageDelete(..)
                | Command::StageDeleteDirected { .. }
                | Command::RemoveMoved { .. }
                | Command::UndoDelete(..)
                | Command::UndoDeleteKeepingSelection(..)
                | Command::CommitDelete(..)
                | Command::Favorites(..)
                | Command::Sort(..)
                | Command::Star(..)
                | Command::Relocate(..)
                | Command::RepeatPolicy { .. }
                | Command::Clear
        ) {
            let ack = if matches!(
                &c,
                Command::StageDeleteDirected { .. }
                    | Command::RemoveMoved { .. }
                    | Command::Relocate(..)
            ) {
                self.gallery.invalidate_for_removal_release()
            } else {
                self.gallery.invalidate_release()
            };
            self.gallery_dirty = true;
            self.generation += 1;
            if matches!(&c, Command::Open(..) | Command::OpenFolder { .. }) {
                self.library.track_folder_request(self.generation);
            }
            self.busy = true;
            if self
                .library
                .tx
                .send((
                    self.generation,
                    Command::GalleryGuarded(Box::new(c), std::sync::Mutex::new(ack)),
                ))
                .is_err()
            {
                self.busy = false;
                self.gallery_dirty = false;
                self.loading_started = None;
                self.status = tr("the-library-could-not-be-loaded").into();
            }
            return;
        }
        self.generation += 1;
        self.busy = true;
        if self.library.tx.send((self.generation, c)).is_err() {
            self.busy = false;
            self.loading_started = None;
            self.status = tr("the-library-could-not-be-loaded").into();
        }
    }
    fn update_repeat_policy(&mut self) {
        self.save();
        self.command(Command::RepeatPolicy {
            folder: self.config.folder_repeat,
            presentation: self.config.slideshow_repeat,
        });
    }
    fn draw_crop_ui(
        &mut self,
        ui: &mut egui::Ui,
        viewport: egui::Rect,
        photo_viewport: egui::Rect,
    ) {
        let Some(mut session) = self.crop_session.take() else {
            return;
        };
        let mut action = crate::crop_ui::Action::None;
        if let (Some(state), Some(texture), Some(photo)) =
            (&mut session.state, &self.texture, &self.photo)
        {
            let image_rect = Self::photo_rect(
                photo_viewport,
                photo.original,
                ui.ctx().pixels_per_point(),
                self.fit,
                self.zoom,
                self.pan,
            );
            let moving_view = self.crop_pan_active(ui.ctx());
            ui.scope(|ui| {
                state.show(
                    ui,
                    texture.id(),
                    image_rect,
                    session.original,
                    photo.pixels.size,
                    session.saving || moving_view,
                );
            });
        }
        let control_height =
            ui.text_style_height(&egui::TextStyle::Button) + 2.0 * ui.spacing().button_padding.y;
        let panel_height =
            chrome::HEADER.max(control_height.max(ui.spacing().interact_size.y) + 12.0);
        let title_slot = (!self.uses_floating_header())
            .then(|| {
                ui.ctx().data(|data| {
                    data.get_temp::<(u64, egui::Rect)>(egui::Id::unique("crop-title-slot"))
                })
            })
            .flatten()
            .filter(|(pass, _)| *pass == ui.ctx().cumulative_pass_nr())
            .map(|(_, rect)| rect);
        let available_width =
            title_slot.map_or((viewport.width() - 24.0).max(1.0), |slot| slot.width());
        let panel_height = title_slot.map_or(panel_height, |slot| slot.height());
        let help_rows = if session.help_visible {
            session
                .state
                .as_ref()
                .map(|state| crop_help_rows(&state.interaction()))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let preview_details = if session.help_visible {
            session.state.as_ref().and_then(|_| {
                self.photo.as_ref().and_then(|photo| {
                    crate::crop_ui::State::preview_details(session.original, photo.pixels.size)
                })
            })
        } else {
            None
        };
        let close_reserve = 32.0 + ui.spacing().item_spacing.x;
        let mut help_content_width: f32 = close_reserve;
        for (index, (key, text)) in help_rows.iter().enumerate() {
            help_content_width = help_content_width.max(
                crop_help_row_width(ui, key, text) + if index == 0 { close_reserve } else { 0.0 },
            );
        }
        if let Some(text) = &preview_details {
            help_content_width = help_content_width.max(
                crop_help_row_width(ui, "", text)
                    + if help_rows.is_empty() {
                        close_reserve
                    } else {
                        0.0
                    },
            );
        }
        let help_width = (help_content_width + 20.0).min((viewport.width() - 24.0).max(1.0));
        let font = egui::TextStyle::Button.resolve(ui.style());
        let status_width = |text: &str| {
            ui.painter()
                .layout_no_wrap(text.to_owned(), font.clone(), ui.visuals().text_color())
                .size()
                .x
                .ceil()
        };
        let gap = 20.0;
        let mut compact = false;
        let mut aspect_in_menu = false;
        let mut coordinates = None;
        let mut coordinates_width = 0.0;
        let mut panel_width = available_width;
        if let Some(state) = &session.state {
            let available = (available_width - 12.0).max(1.0);
            let full_status = state.coordinates(session.original);
            let wide = state.controls_width(ui, false, false);
            compact = wide + gap + status_width(&full_status) > available;
            let controls = if compact {
                state.controls_width(ui, true, false)
            } else {
                wide
            };
            aspect_in_menu = compact && controls > available;
            let controls = if aspect_in_menu {
                state.controls_width(ui, true, true)
            } else {
                controls
            };
            let status = if compact {
                state.dimensions_label(session.original)
            } else {
                full_status.clone()
            };
            let measured_status = status_width(&status);
            if controls + gap + measured_status <= available {
                coordinates_width = measured_status;
                coordinates = Some((status, full_status));
            }
            panel_width = (controls
                + 12.0
                + coordinates_width
                + if coordinates.is_some() { gap } else { 0.0 })
            .min(available_width);
        }
        let panel = egui::Rect::from_min_size(
            title_slot.map_or(viewport.min + egui::vec2(12.0, 12.0), |slot| slot.min),
            egui::vec2(panel_width, panel_height),
        );
        #[cfg(test)]
        ui.ctx()
            .data_mut(|data| data.insert_temp(egui::Id::unique("test-crop-background"), panel));
        egui::Area::new(egui::Id::unique("crop-controls"))
            .fade_in(false)
            .order(egui::Order::Foreground)
            .fixed_pos(panel.min)
            .show(ui.ctx(), |ui| {
                if title_slot.is_none() {
                    self.glass_background(ui, panel);
                }
                egui::Frame::new().inner_margin(6).show(ui, |ui| {
                    ui.set_min_size(panel.size() - egui::vec2(12.0, 12.0));
                    let status_gap = if coordinates.is_some() { gap } else { 0.0 };
                    let controls_width =
                        (panel.width() - 12.0 - coordinates_width - status_gap).max(1.0);
                    ui.horizontal(|ui| {
                        let standard_spacing = ui.spacing().item_spacing.x;
                        ui.spacing_mut().item_spacing.x = 0.0;
                        egui::ScrollArea::horizontal()
                            .id_salt("crop-controls-scroll")
                            .max_width(controls_width)
                            .max_height(panel_height - 12.0)
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.x = standard_spacing;
                                if let Some(state) = &mut session.state {
                                    action = state.controls(
                                        ui,
                                        session.original,
                                        session.saving,
                                        compact,
                                        aspect_in_menu,
                                    );
                                } else {
                                    ui.horizontal(|ui| {
                                        ui.spinner();
                                        ui.label(tr("loading-uncropped-original"));
                                        if ui.button(tr("cancel")).clicked() {
                                            action = crate::crop_ui::Action::Cancel;
                                        }
                                    });
                                }
                            });
                        if let Some((text, tooltip)) = coordinates {
                            ui.add_space(status_gap);
                            let coordinates_response = ui
                                .add_sized(
                                    egui::vec2(coordinates_width, panel_height - 12.0),
                                    egui::Label::new(RichText::new(&text).font(font))
                                        .truncate()
                                        .selectable(false),
                                )
                                .on_hover_text(tooltip);
                            #[cfg(test)]
                            ui.ctx().data_mut(|data| {
                                data.insert_temp(
                                    egui::Id::unique("test-crop-coordinates"),
                                    coordinates_response.rect,
                                )
                            });
                            #[cfg(not(test))]
                            let _ = coordinates_response;
                        }
                    });
                });
            });
        if session.help_visible {
            let help = egui::Area::new(egui::Id::unique("crop-help"))
                .fade_in(false)
                .order(egui::Order::Foreground)
                .interactable(false)
                .constrain(false)
                .pivot(egui::Align2::RIGHT_TOP)
                .fixed_pos(egui::pos2(
                    viewport.right() - 12.0,
                    if title_slot.is_none()
                        && panel.right() + 16.0 <= viewport.right() - help_width - 12.0
                    {
                        panel.top()
                    } else {
                        panel.bottom() + 8.0
                    },
                ))
                .show(ui.ctx(), |ui| {
                    egui::Frame::new()
                        .fill(if self.config.glass_panels {
                            crate::theme::glass_tint(ui.ctx())
                        } else {
                            crate::theme::surface(ui.ctx())
                        })
                        .corner_radius(12)
                        .inner_margin(10)
                        .show(ui, |ui| {
                            ui.set_width((help_width - 20.0).max(1.0));
                            for (index, (key, text)) in help_rows.iter().enumerate() {
                                crop_help_row(
                                    ui,
                                    key,
                                    text,
                                    if index == 0 { close_reserve } else { 0.0 },
                                );
                            }
                            if let Some(text) = &preview_details {
                                let inset = if help_rows.is_empty() {
                                    close_reserve
                                } else {
                                    0.0
                                };
                                crop_help_row(ui, "", text, inset);
                            }
                            if help_rows.is_empty() && preview_details.is_none() {
                                ui.allocate_space(egui::vec2(ui.available_width(), 32.0));
                            }
                        });
                });
            egui::Area::new(egui::Id::unique("crop-help-close"))
                .order(egui::Order::Foreground)
                .fixed_pos(help.response.rect.left_top() + egui::vec2(10.0, 10.0))
                .constrain(false)
                .show(ui.ctx(), |ui| {
                    let close = crate::folder_tree::FolderTree::close_button(ui);
                    #[cfg(test)]
                    ui.ctx().data_mut(|data| {
                        data.insert_temp(egui::Id::unique("test-crop-help-close"), close.rect)
                    });
                    if close.clicked() {
                        session.help_visible = false;
                    }
                });
        }
        if session.saving || session.message.is_some() {
            egui::Area::new(egui::Id::unique("crop-status"))
                .fade_in(false)
                .order(egui::Order::Foreground)
                .fixed_pos(panel.left_bottom() + egui::vec2(0.0, 8.0))
                .show(ui.ctx(), |ui| {
                    ui.set_max_width(panel.width());
                    if session.saving {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(
                                egui::RichText::new(if session.checking_overwrite {
                                    tr("checking-whether-the-original-can-be-overwritten")
                                } else {
                                    tr("saving")
                                })
                                .color(Color32::LIGHT_GRAY),
                            );
                            if ui.button(tr("cancel-saving")).clicked() {
                                action = crate::crop_ui::Action::Cancel;
                            }
                        });
                    }
                    if let Some(message) = &session.message {
                        ui.colored_label(Color32::LIGHT_RED, message);
                    }
                });
        }
        self.crop_session = Some(session);
        self.crop_action(action);
    }
    pub(super) fn crop_supported(&self) -> bool {
        self.photo
            .as_ref()
            .map_or(self.busy && self.last_photo_capabilities.0, |photo| {
                photo.crop_supported
            })
    }
    pub(super) fn rotate_supported(&self) -> bool {
        self.photo
            .as_ref()
            .map_or(self.busy && self.last_photo_capabilities.1, |photo| {
                photo.rotate_supported
            })
    }
    fn begin_crop(&mut self) {
        self.smooth_zoom = None;
        Self::reset_crop_pan(&self.ctx);
        self.feedback = None;
        self.delete_capture = None;
        self.restore_feedback_path = None;
        if self.crop_session.is_some()
            || self.busy
            || self.photo_in_flight
            || self.delete_pending
            || self.path != self.displayed_path
            || self.dialog != Dialog::None
        {
            return;
        }
        let (Some(path), Some(photo)) = (self.displayed_path.clone(), self.photo.clone()) else {
            return;
        };
        if !self.allowed(&path) {
            return;
        }
        if !photo.crop_supported {
            self.status = tr("cropping-is-supported-only-for-static-jpeg-and").into();
            return;
        }
        self.playing = false;
        self.finish_transition();
        self.cancel_grid_selection();
        self.gallery.expanded = false;
        self.gallery_open_pending = false;
        self.crop_serial = self.crop_serial.wrapping_add(1);
        self.sidecar_notice = None;
        self.crop_session = Some(CropSession {
            path: path.clone(),
            identity: photo.source_identity.clone(),
            original: photo.source_original,
            orientation: photo.source_orientation,
            existing: photo.applied_crop,
            edit_revision: None,
            state: None,
            old_view: (self.fit, self.zoom, self.pan, self.overlay),
            token: self.crop_serial,
            cancel: Arc::new(AtomicBool::new(false)),
            saving: false,
            checking_overwrite: false,
            message: None,
            help_visible: true,
        });
        self.fit = true;
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
        self.overlay = false;
        self.animation = None;
        self.photo_request = self.photo_request.wrapping_add(1);
        self.photo_in_flight = self
            .media
            .tx
            .send(media::Command::LoadOriginal(media::Request {
                id: self.photo_request,
                path,
                prefetch: vec![],
            }))
            .is_ok();
        self.busy = self.photo_in_flight;
        self.status = tr("loading-original-for-cropping").into();
    }
    fn cancel_crop(&mut self, reload: bool) {
        Self::reset_crop_pan(&self.ctx);
        let Some(session) = self.crop_session.take() else {
            return;
        };
        session.cancel.store(true, Ordering::Release);
        (self.fit, self.zoom, self.pan, self.overlay) = session.old_view;
        if reload && self.allowed(&session.path) {
            self.reload_cropped_photo(session.path);
            self.preserve_pan_request = Some(self.photo_request);
        }
    }
    fn reload_cropped_photo(&mut self, path: PathBuf) {
        self.photo_request = self.photo_request.wrapping_add(1);
        self.quality_attempted = false;
        self.quality_in_flight = false;
        self.finish_transition();
        self.animation = None;
        self.photo = None;
        self.texture = None;
        self.displayed_path = None;
        self.displayed_pixels = None;
        self.pending_prefetch.clear();
        self.path = Some(path.clone());
        self.photo_in_flight = self
            .media
            .tx
            .send(media::Command::LoadFresh(media::Request {
                id: self.photo_request,
                path,
                prefetch: vec![],
            }))
            .is_ok();
        self.busy = self.photo_in_flight;
        self.loading_started = self.photo_in_flight.then(Instant::now);
        self.gallery.invalidate();
        self.gallery_current = None;
        self.grid_seed = None;
        self.playback_request = None;
    }
    fn crop_original_ready(&mut self, path: &PathBuf, photo: &media::Photo) {
        let Some(session) = self
            .crop_session
            .as_mut()
            .filter(|s| s.path == *path && s.state.is_none())
        else {
            return;
        };
        if session.identity != photo.source_identity {
            session.existing = None;
            session.message = Some(tr("the-source-changed-the-current-original-was-loaded").into());
        }
        session.identity = photo.source_identity.clone();
        session.original = photo.source_original;
        session.orientation = photo.source_orientation;
        if let Some(edit) = photo.editor_edit {
            session.existing = edit.bounds;
            session.edit_revision = Some(edit.revision);
        }
        let mut state = crate::crop_ui::State::new();
        if let Some(bounds) = session.existing {
            state.set_bounds(bounds, session.original);
        }
        state.set_reset_available(photo.sidecar_present);
        session.state = Some(state);
        let (token, cancel) = (session.token, session.cancel.clone());
        let (pixels, policy, send, ctx, path) = (
            photo.pixels.clone(),
            self.policy.clone(),
            self.send.clone(),
            self.ctx.clone(),
            path.clone(),
        );
        std::thread::spawn(move || {
            if !privacy::allows_worker(&policy, &path) {
                return;
            }
            let hints = crate::crop_edges::detect(&pixels, &cancel);
            if !cancel.load(Ordering::Acquire) && privacy::allows_worker(&policy, &path) {
                let _ = send.send(Event::CropHints(token, hints));
                ctx.request_repaint();
            }
        });
    }
    fn crop_action(&mut self, action: crate::crop_ui::Action) {
        use crate::crop_ui::Action;
        if matches!(action, Action::Cancel) {
            self.cancel_crop(true);
            return;
        }
        if matches!(action, Action::None) {
            return;
        }
        let Some(session) = self
            .crop_session
            .as_mut()
            .filter(|s| !s.saving && s.state.is_some())
        else {
            return;
        };
        session.saving = true;
        session.checking_overwrite = matches!(action, Action::CheckOverwrite(_));
        session.message = None;
        let (path, identity, original, orientation, token, cancel) = (
            session.path.clone(),
            session.identity.clone(),
            session.original,
            session.orientation,
            session.token,
            session.cancel.clone(),
        );
        let edit_revision = session.edit_revision;
        let (policy, send, ctx) = (self.policy.clone(), self.send.clone(), self.ctx.clone());
        let owner = self.dialog_owner();
        std::thread::spawn(move || {
            let result = (|| -> anyhow::Result<CropCompletion> {
                match action {
                    Action::CheckOverwrite(bounds) => {
                        crate::crop::validate_overwrite(
                            &path, bounds, original, &identity, &policy, &cancel,
                        )?;
                        Ok(CropCompletion::OverwriteChecked)
                    }
                    Action::Save(bounds) => {
                        crate::crop_edits::save_checked(
                            &path,
                            &identity,
                            original,
                            orientation,
                            bounds,
                            edit_revision
                                .ok_or_else(|| anyhow::anyhow!(tr("the-edit-file-is-invalid")))?,
                            &policy,
                            &cancel,
                        )?;
                        Ok(CropCompletion::Saved)
                    }
                    Action::Reset => {
                        crate::crop_edits::reset_checked(
                            &path,
                            &identity,
                            edit_revision
                                .ok_or_else(|| anyhow::anyhow!(tr("the-edit-file-is-invalid")))?,
                            &policy,
                            &cancel,
                        )?;
                        Ok(CropCompletion::Reset)
                    }
                    Action::Overwrite(bounds) => {
                        let mut saved = crate::crop::overwrite(
                            &path, bounds, original, &identity, &policy, &cancel,
                        )?;
                        if let Err(error) = crate::crop_edits::remove_after_overwrite(
                            &path,
                            &identity,
                            original,
                            orientation,
                            &policy,
                        ) {
                            saved.warnings.push(trf(
                                "the-original-edit-file-was-kept",
                                &[("error", (error).to_string())],
                            ));
                        }
                        Ok(CropCompletion::Overwritten(saved.warnings))
                    }
                    Action::Export(bounds) => {
                        let destination = crate::native_dialog::save_copy_path(owner, &path)
                            .map_err(anyhow::Error::msg)?;
                        let Some(destination) = destination else {
                            return Ok(CropCompletion::Cancelled);
                        };
                        let saved = crate::crop::save_copy(
                            &path,
                            &destination,
                            bounds,
                            original,
                            &identity,
                            &policy,
                            &cancel,
                        )?;
                        Ok(CropCompletion::Exported(saved.path, saved.warnings))
                    }
                    _ => unreachable!(),
                }
            })()
            .map_err(|error| error.to_string());
            let _ = send.send(Event::CropFinished(token, result));
            ctx.request_repaint();
        });
    }
    fn request(&mut self, p: PathBuf, next: Vec<PathBuf>) {
        self.private_canvas = PrivateCanvas::None;
        if self.path.as_ref() != Some(&p) {
            self.keyboard_pan = None;
            self.sidecar_notice = None;
        }
        self.content_requested = true;
        self.discard_expired_pending_photo();
        self.loading_started = Some(Instant::now());
        if self.displayed_path.as_ref() != Some(&p)
            && self.feedback.as_ref().is_some_and(|f| {
                matches!(
                    f.kind,
                    motion::FeedbackKind::FavoriteAdded
                        | motion::FeedbackKind::FavoriteRemoved
                        | motion::FeedbackKind::Restore
                )
            })
        {
            self.feedback = None;
        }
        // The decoder authorizes every actual read on its worker. Newly opened
        // paths must not synchronously resolve a network share on the UI thread.
        self.photo_request += 1;
        self.finish_transition();
        if self.displayed_path.as_ref() != Some(&p) {
            self.smooth_zoom = None;
            if let Some(photo) = &self.photo {
                self.last_photo_capabilities = (photo.crop_supported, photo.rotate_supported);
            }
            if let Some(frame) = self
                .texture
                .as_ref()
                .zip(self.photo.as_ref())
                .zip(self.displayed_path.as_ref())
                .map(|((texture, photo), path)| PreviousFrame {
                    texture: texture.clone(),
                    original: photo.original,
                    path: path.clone(),
                    fit: self.fit,
                    zoom: self.zoom,
                    pan: self.pan,
                })
            {
                self.pending_previous = Some(frame);
            }
            self.texture = None;
            self.photo = None;
            self.displayed_path = None;
            self.displayed_pixels = None;
        }
        self.quality_in_flight = false;
        self.quality_attempted = false;
        self.animation = None;
        self.path = Some(p.clone());
        self.busy = true;
        self.pending_prefetch.clear();
        self.photo_in_flight = self
            .media
            .tx
            .send(media::Command::Load(media::Request {
                id: self.photo_request,
                path: p,
                prefetch: next,
            }))
            .is_ok();
        if !self.photo_in_flight {
            self.busy = false;
            self.loading_started = None;
            self.status = tr("the-image-could-not-be-loaded").into();
        }
    }
    fn request_high_quality_if_needed(&mut self) {
        if self.fit
            || self.busy
            || self.quality_attempted
            || self.photo_in_flight
            || self.crop_session.is_some()
            || !self
                .photo
                .as_ref()
                .is_some_and(|photo| photo.reduced_preview)
            || self.path != self.displayed_path
        {
            return;
        }
        let Some(path) = self.displayed_path.clone() else {
            return;
        };
        self.quality_attempted = true;
        self.photo_request += 1;
        self.photo_in_flight = self
            .media
            .tx
            .send(media::Command::LoadHighQuality(media::Request {
                id: self.photo_request,
                path,
                prefetch: Vec::new(),
            }))
            .is_ok();
        self.quality_in_flight = self.photo_in_flight;
        self.busy = self.photo_in_flight;
        self.loading_started = self.photo_in_flight.then(Instant::now);
        if !self.photo_in_flight {
            self.status = tr("the-image-could-not-be-loaded").into();
        }
    }
    fn note_photo_view(&mut self) {
        if self.gallery.expanded
            || self.crop_session.is_some()
            || self.path != self.displayed_path
            || self.photo.is_none()
        {
            return;
        }
        if let Some(path) = &self.displayed_path
            && self.last_counted_photo.as_ref() != Some(path)
        {
            self.last_counted_photo = Some(path.clone());
            self.pending_views = self.pending_views.saturating_add(1);
        }
    }

    fn flush_view_statistics(&mut self) {
        match std::mem::take(&mut self.pending_views) {
            0 => {}
            1 => self.view_stats.record_view(),
            count => self.view_stats.record_views(count),
        }
    }

    fn clear(&mut self) {
        self.pending_private_open = None;
        self.pending_private_folder = None;
        self.private_canvas = PrivateCanvas::None;
        self.sidecar_notice = None;
        self.smooth_zoom = None;
        self.last_counted_photo = None;
        self.scale_animation = None;
        self.move_capture = None;
        self.keyboard_pan = None;
        self.pending_wrap = None;
        self.ready_wrap = None;
        self.wrap_feedback = None;
        self.photo_action_notice = None;
        self.gallery_reveal = None;
        self.gallery_open_queued = None;
        self.playback_feedback = None;
        self.quality_in_flight = false;
        self.quality_attempted = false;
        self.pending_previous = None;
        self.rotation = None;
        self.cancel_crop(false);
        self.finish_transition();
        self.animation = None;
        self.photo_request += 1;
        self.photo_in_flight = false;
        self.loading_started = None;
        self.photo_load_error = None;
        self.pending_prefetch.clear();
        self.path = None;
        self.displayed_path = None;
        self.last_photo_capabilities = (false, false);
        self.displayed_pixels = None;
        self.photo = None;
        self.texture = None;
        self.pan = Vec2::ZERO;
    }
    fn open(&mut self, p: PathBuf) {
        self.open_target(p, false);
    }
    fn open_target(&mut self, p: PathBuf, folder_selected: bool) {
        let image_path = !folder_selected && crate::files::is_image(&p);
        self.close_on_startup_unlock_cancel = false;
        self.private_canvas = PrivateCanvas::None;
        if self.dialog.is_unlock()
            && (self.pending_private_open.is_some() || self.pending_private_folder.is_some())
        {
            self.cancel_unlock();
            self.finish_unlock_dialog();
        }
        self.pending_private_open =
            (image_path && self.config.privacy.pin_hash.is_some() && !self.unlocked)
                .then(|| p.clone());
        self.smooth_zoom = None;
        self.content_requested = true;
        self.cancel_grid_selection();
        self.ui_collection = crate::gallery::Context::Folder;
        self.gallery.invalidate();
        self.gallery.context = crate::gallery::Context::Folder;
        self.gallery_current = None;
        self.feedback = None;
        self.delete_capture = None;
        self.restore_feedback_path = None;
        self.cancel_crop(false);
        self.library.cancel_scans();
        self.collection_active = false;
        self.playing = false;
        self.view = None;
        self.gallery.set_folder_options(
            if image_path {
                p.parent().map(|parent| {
                    if parent.as_os_str().is_empty() {
                        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
                    } else {
                        parent.to_owned()
                    }
                })
            } else {
                Some(p.clone())
            },
            self.config.folder_recursive,
        );
        if image_path {
            self.gallery.expanded = false;
            self.request(p.clone(), vec![]);
        } else if !folder_selected && crate::catalog::is_index_path(&p) {
            if let Some(root) = p.parent() {
                self.open_catalog(root.to_owned(), false);
            }
            return;
        }
        if image_path {
            self.command(Command::Open(
                p,
                self.sort,
                self.descending,
                self.config.folder_recursive,
            ));
        } else {
            self.clear();
            self.open_active_folder(p, None);
            self.gallery.expanded = true;
            self.gallery.request_first_grid_item();
        }
    }

    fn set_gallery_recursive(&mut self, recursive: bool) {
        self.config.folder_recursive = recursive;
        self.save();
        if let Some(path) = self.pending_explicit_photo.clone() {
            // The initial source may still point at an alias. Let the worker
            // resolve the target again instead of scanning the provisional parent.
            self.gallery
                .set_folder_options(self.gallery.folder_root(), recursive);
            self.command(Command::Open(path, self.sort, self.descending, recursive));
        } else if let Some(root) = self.gallery.folder_root() {
            self.open_active_folder(root, self.path.clone());
        }
    }
    fn open_active_folder(&mut self, root: PathBuf, current: Option<PathBuf>) {
        self.private_canvas = PrivateCanvas::None;
        self.library.cancel_scans();
        self.ui_collection = crate::gallery::Context::Folder;
        self.collection_active = false;
        self.playing = false;
        self.gallery.context = crate::gallery::Context::Folder;
        self.gallery
            .set_folder_options(Some(root.clone()), self.config.folder_recursive);
        self.gallery_current = None;
        self.grid_seed = None;
        self.playback_request = None;
        self.command(Command::OpenFolder {
            root,
            current,
            recursive: self.config.folder_recursive,
            sort: self.sort,
            descending: self.descending,
        });
    }
    fn open_folder_from_tree(&mut self, folder: PathBuf, keep_tree_focus: bool) {
        self.ui_collection = crate::gallery::Context::Folder;
        let locked = self
            .policy
            .read()
            .is_ok_and(|policy| policy.locked_root_for(&folder).is_some());
        if locked {
            self.clear();
            self.library.cancel_scans();
            self.playing = false;
            self.view = None;
            self.collection_active = false;
            self.gallery
                .set_folder_options(Some(folder.clone()), self.config.folder_recursive);
            self.gallery.context = crate::gallery::Context::Folder;
            self.gallery.expanded = true;
            self.overlay = true;
            self.command(Command::Clear);
            self.pending_private_folder = Some(crate::folder_tree::FolderChoice {
                path: folder,
                keep_tree_focus,
            });
            self.private_canvas = PrivateCanvas::Hidden;
            self.dialog = Dialog::Unlock;
            return;
        }
        self.open_active_folder(folder, None);
        self.gallery.context = crate::gallery::Context::Folder;
        self.gallery.expanded = true;
        if keep_tree_focus && self.gallery.has_open_folder_tree() {
            self.gallery.retain_tree_focus(&self.ctx);
        } else {
            self.gallery.request_first_grid_item();
        }
        self.overlay = true;
    }
    fn open_catalog(&mut self, root: PathBuf, scan: bool) {
        self.content_requested = true;
        self.ui_collection = crate::gallery::Context::Slideshow;
        self.feedback = None;
        self.delete_capture = None;
        self.restore_feedback_path = None;
        self.library.cancel_scans();
        self.playing = false;
        self.clear();
        self.collection_active = false;
        if !self
            .config
            .slideshow_sources
            .iter()
            .any(|s| same_folder(&s.root, &root))
        {
            self.config.slideshow_sources.push(SlideshowSource {
                root: root.clone(),
                enabled: false,
                ..Default::default()
            });
        }
        Settings::remember(&mut self.config.slideshow_roots, root.clone());
        let source = self
            .config
            .slideshow_sources
            .iter()
            .find(|s| same_folder(&s.root, &root))
            .cloned()
            .unwrap();
        self.save();
        self.status = if scan {
            tr("scanning-folders")
        } else {
            tr("opening-index")
        }
        .into();
        self.command(Command::Catalog {
            root,
            scan,
            exif: self.include_exif || source.order == SlideshowOrder::Exif,
            order: source.order,
            descending: source.descending,
            favorites: self.favorites.clone(),
        });
    }
    fn mix_sources(&self) -> Vec<SlideshowSource> {
        self.config
            .slideshow_sources
            .iter()
            .filter(|s| s.enabled && s.weight > 0)
            .cloned()
            .collect()
    }
    fn update_mix(&mut self) {
        if self.collection_active {
            let sources = self.mix_sources();
            if sources.is_empty() {
                self.playing = false;
                self.status = tr("select-at-least-one-enabled-folder-with-a").into();
            }
            self.command(Command::Mix {
                fresh: false,
                sources,
                exif: self.include_exif,
                favorites: self.favorites.clone(),
            });
        }
    }
    fn open_mixed(&mut self) {
        self.ui_collection = crate::gallery::Context::Slideshow;
        let sources = self.mix_sources();
        if sources.is_empty() {
            self.playing = false;
            self.status = tr("select-at-least-one-enabled-folder-with-a").into();
            return;
        }
        self.library.cancel_scans();
        self.collection_active = true;
        self.clear();
        self.view = None;
        self.status = tr("opening-indexes").into();
        self.command(Command::Mix {
            fresh: true,
            sources,
            exif: self.include_exif,
            favorites: self.favorites.clone(),
        });
    }
    fn add_source(&mut self, root: PathBuf) {
        if !self.allowed(&root) {
            self.status = tr("the-folder-is-locked-or-unavailable").into();
            return;
        }
        if let Some(source) = self
            .config
            .slideshow_sources
            .iter_mut()
            .find(|s| same_folder(&s.root, &root))
        {
            source.enabled = true;
            if source.weight == 0 {
                source.weight = 50;
            }
        } else {
            self.config.slideshow_sources.push(SlideshowSource {
                root: root.clone(),
                ..Default::default()
            });
        }
        Settings::remember(&mut self.config.slideshow_roots, root.clone());
        self.save();
        if self.collection_active {
            self.update_mix();
            self.refresh_source_progress();
        } else if !self
            .pending_source_indexes
            .iter()
            .any(|pending| same_folder(&pending.root, &root))
        {
            let exif = self.include_exif
                || self.config.slideshow_sources.iter().any(|source| {
                    same_folder(&source.root, &root) && source.order == SlideshowOrder::Exif
                });
            let (completed, reply) = mpsc::channel();
            if self
                .library
                .tx
                .send((
                    0,
                    Command::PrepareSlideshowSource {
                        root: root.clone(),
                        exif,
                        completed,
                    },
                ))
                .is_ok()
            {
                self.pending_source_indexes.push(PendingSourceIndex {
                    root,
                    completed: reply,
                });
                if self.gallery.expanded && self.gallery.slideshow_locked(&self.policy) {
                    self.gallery.invalidate_for_refresh(&self.ctx, false);
                }
            } else {
                self.status = tr("slideshow-index-preparation-is-unavailable").into();
            }
        }
    }
    fn poll_source_indexes(&mut self) {
        let mut index = 0;
        let mut refresh = false;
        while index < self.pending_source_indexes.len() {
            let result = match self.pending_source_indexes[index].completed.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => {
                    index += 1;
                    continue;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    Err(tr("slideshow-index-preparation-was-interrupted").into())
                }
            };
            let pending = self.pending_source_indexes.swap_remove(index);
            if !self
                .config
                .slideshow_sources
                .iter()
                .any(|source| same_folder(&source.root, &pending.root))
            {
                continue;
            }
            match result {
                Ok(progress) => self.merge_source_progress(vec![progress]),
                Err(error) => {
                    self.status = trf(
                        "could-not-prepare-the-slideshow-index",
                        &[("error", (error).to_string())],
                    )
                }
            }
            refresh = true;
        }
        if refresh {
            self.refresh_source_progress();
            if !self.collection_active
                && self.gallery.expanded
                && self.gallery.context == crate::gallery::Context::Slideshow
            {
                self.gallery_reset(crate::gallery::Context::Slideshow);
            }
        }
    }
    fn source_order(&mut self, source: SlideshowSource, reshuffle: bool) {
        self.slideshow_at = Instant::now();
        let root = source.root.clone();
        self.command(Command::SourceOrder {
            root: source.root,
            order: source.order,
            descending: source.descending,
            reshuffle,
            exif: self.include_exif,
            favorites: self.favorites.clone(),
        });
        if reshuffle && self.busy {
            self.pending_shuffles.push((root, self.generation));
        }
        self.refresh_source_progress();
    }
    fn refresh_source_progress(&mut self) {
        self.source_progress_token = self.source_progress_token.wrapping_add(1);
        let roots = self
            .config
            .slideshow_sources
            .iter()
            .map(|s| s.root.clone())
            .collect();
        // The progress workers apply the current privacy policy before emitting rows.
        let _ = self.library.tx.send((
            self.source_progress_token,
            Command::ReadSourceProgress(roots),
        ));
    }
    fn merge_source_progress(&mut self, progress: Vec<SourceProgress>) {
        for row in progress {
            // Retain the worker reply; display policy is evaluated by the card.
            // A cold/evicted UI proof must not permanently discard progress.
            if let Some(existing) = self
                .source_progress
                .iter_mut()
                .find(|p| same_folder(&p.root, &row.root))
            {
                *existing = row;
            } else {
                self.source_progress.push(row);
            }
        }
    }
    fn reset_source_position(&mut self, root: PathBuf) {
        self.slideshow_at = Instant::now();
        if self.ui_collection == crate::gallery::Context::Slideshow {
            self.playing = false;
            self.collection_active = false;
            self.gallery.context = crate::gallery::Context::Slideshow;
            self.grid_seed = None;
            self.playback_request = None;
        }
        self.command(Command::ResetSource(root));
        self.refresh_source_progress();
    }

    fn resolve_source_orders(&mut self) {
        if self.resolving_source_orders {
            return;
        }
        let roots: Vec<_> = self
            .config
            .slideshow_sources
            .iter()
            .filter(|s| s.order == SlideshowOrder::Stored)
            .map(|s| s.root.clone())
            .collect();
        if roots.is_empty() {
            return;
        }
        self.resolving_source_orders = true;
        let policy = self.policy.clone();
        let send = self.send.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let mut orders = Vec::new();
            for root in roots {
                if privacy::allows_worker(&policy, &root) {
                    let (order, descending) = SlideshowOrder::read_legacy(&root);
                    orders.push((root, order, descending));
                }
            }
            let _ = send.send(Event::SourceOrders(orders));
            ctx.request_repaint();
        });
    }

    fn set_playing(&mut self, playing: bool) {
        self.playing = playing;
        self.slideshow_at = Instant::now();
    }
    fn playback_feedback_for_change(&mut self, previous: bool) {
        if previous == self.playing {
            return;
        }
        let kind = if self.playing {
            motion::FeedbackKind::PlaybackStarted
        } else {
            motion::FeedbackKind::PlaybackPaused
        };
        self.playback_feedback = Some(PlaybackFeedback {
            kind,
            started: Instant::now(),
            color: self.playback_feedback_color(),
        });
        self.ctx.request_repaint();
    }
    pub(super) fn cursor_hidden(&self) -> bool {
        self.cursor_hidden
    }
    fn hide_cursor_for_detail(&mut self) {
        if self.dialog != Dialog::None
            || self.gallery.expanded
            || self.crop_session.is_some()
            || self.ctx.egui_wants_keyboard_input()
            || !self.ctx.input(|input| input.focused)
        {
            return;
        }
        if !self.cursor_hidden {
            self.cursor_hide_origin = self.ctx.input(|input| input.pointer.hover_pos());
            self.cursor_hidden = true;
            self.ctx
                .send_viewport_cmd(egui::ViewportCommand::CursorVisible(false));
        }
    }
    fn update_cursor_visibility(&mut self, ctx: &egui::Context) {
        if self.cursor_hidden {
            let restore = self.dialog != Dialog::None
                || self.gallery.expanded
                || self.crop_session.is_some()
                || ctx.input(|input| {
                    !input.focused
                        || input.events.iter().any(|event| match event {
                            egui::Event::PointerGone | egui::Event::WindowFocused(false) => true,
                            egui::Event::PointerMoved(pos) => self.cursor_hide_origin != Some(*pos),
                            _ => false,
                        })
                });
            if restore {
                self.cursor_hidden = false;
                self.cursor_hide_origin = None;
                ctx.send_viewport_cmd(egui::ViewportCommand::CursorVisible(true));
            }
        }
    }
    fn user_set_playing(&mut self, playing: bool) {
        if self.playing == playing {
            return;
        }
        let previous = self.playing;
        if playing && self.ui_collection == crate::gallery::Context::Slideshow {
            self.start_selected_slideshow(true);
        } else {
            self.set_playing(playing);
            if playing {
                self.hide_cursor_for_detail();
            }
        }
        self.playback_feedback_for_change(previous);
    }
    fn handle_media_command(&mut self, command: MediaCommand, foreground: bool) {
        let allowed = foreground
            && matches!(self.dialog, Dialog::None | Dialog::Slideshow)
            && self.crop_session.is_none();
        crate::input_trace::record(format_args!(
            "media dispatch command={command:?} foreground={foreground} allowed={allowed}"
        ));
        if !allowed {
            return;
        }
        match command {
            MediaCommand::Next => self.navigate(1),
            MediaCommand::Previous => self.navigate(-1),
            MediaCommand::Pause => self.user_set_playing(false),
            MediaCommand::TogglePlayback if self.playing => self.user_set_playing(false),
            MediaCommand::Play | MediaCommand::TogglePlayback => {
                self.cancel_grid_selection();
                if self.ui_collection != crate::gallery::Context::Slideshow {
                    self.gallery.expanded = false;
                }
                self.user_set_playing(true);
            }
        }
    }
    fn start_selected_slideshow(&mut self, playing: bool) {
        if crate::slideshow::all_sources_locked(&self.mix_sources(), &self.policy) {
            self.playing = false;
            self.collection_active = false;
            self.gallery.expanded = true;
            self.gallery_reset(crate::gallery::Context::Slideshow);
            return;
        }
        if !self.collection_active || !self.view.as_ref().is_some_and(|v| v.mixed) {
            if self.mix_sources().is_empty() {
                self.playing = false;
                self.status = tr("enable-at-least-one-slideshow-folder-with-a").into();
                return;
            }
            self.open_mixed();
        }
        self.gallery.expanded = false;
        if self.dialog == Dialog::Slideshow {
            self.dialog = Dialog::None;
        }
        self.set_playing(playing);
        if playing {
            self.hide_cursor_for_detail();
        }
    }
    fn interval_control(&mut self, ui: &mut egui::Ui) {
        let mut seconds = self.config.slideshow_seconds as f64;
        if panels::settings_slider(
            ui,
            tr("seconds-per-photo"),
            &mut seconds,
            0.5..=60.0,
            "s",
            1,
        ) {
            self.config.slideshow_seconds = seconds as f32;
            self.slideshow_at = Instant::now();
            self.save();
        }
    }
    fn browse_clear(&mut self) {
        self.browse_generation += 1;
        self.browse_path = None;
        self.browse_input.clear();
        self.browse_entries.clear();
        self.browse_loading = false;
    }
    fn close_browse(&mut self) {
        self.browse_clear();
        self.dialog = if self.browse_catalog {
            Dialog::Slideshow
        } else {
            Dialog::None
        };
    }
    fn browse_to(&mut self, path: PathBuf) {
        self.browse_candidates(vec![path]);
    }
    fn browse_candidates(&mut self, paths: Vec<PathBuf>) {
        self.browse_generation += 1;
        let token = self.browse_generation;
        self.browse_entries.clear();
        self.browse_loading = true;
        let policy = self.policy.clone();
        let send = self.send.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = (|| -> Option<BrowseResult> {
                let snapshot = policy.read().ok()?.clone();
                let (path, dir) = paths.into_iter().find_map(|path| {
                    if !snapshot.allows(&path) {
                        return None;
                    }
                    if path.is_file() && crate::files::is_image(&path) {
                        return Some((path, None));
                    }
                    std::fs::read_dir(&path).ok().map(|dir| (path, Some(dir)))
                })?;
                let Some(dir) = dir else {
                    return Some(BrowseResult::Image(path));
                };
                let mut entries = Vec::new();
                for entry in dir.flatten() {
                    let p = entry.path();
                    if !snapshot.allows(&p) {
                        continue;
                    }
                    let Ok(t) = entry.file_type() else { continue };
                    let directory = t.is_dir();
                    if !directory && !(t.is_file() && crate::files::is_image(&p)) {
                        continue;
                    }
                    entries.push(BrowseEntry {
                        path: p,
                        name: entry.file_name().to_string_lossy().into_owned(),
                        directory,
                    });
                }
                entries.sort_by(|a, b| {
                    b.directory.cmp(&a.directory).then_with(|| {
                        natord::compare(&a.name.to_lowercase(), &b.name.to_lowercase())
                    })
                });
                Some(BrowseResult::Directory(path, entries))
            })()
            .unwrap_or(BrowseResult::Error);
            let _ = send.send(Event::Listing(token, result));
            ctx.request_repaint();
        });
    }
    fn pick(&mut self, folder: bool, catalog: bool) {
        if self.native_browse_pending {
            return;
        }
        self.browse_clear();
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if !folder && crate::native_dialog::available() {
            self.native_browse_pending = true;
            let token = self.browse_generation;
            let operation = self.operation_generation;
            let initial = self
                .path
                .as_deref()
                .and_then(Path::parent)
                .map(PathBuf::from);
            let send = self.send.clone();
            let owner = self.dialog_owner();
            let ctx = self.ctx.clone();
            std::thread::spawn(move || {
                let result = crate::native_dialog::pick_image(owner, initial)
                    .map_err(|error| error.to_string());
                let _ = send.send(Event::ImagePicked(token, operation, result));
                ctx.request_repaint();
            });
            return;
        }
        if folder && crate::native_dialog::available() {
            self.native_browse_pending = true;
            let token = self.browse_generation;
            let operation = self.operation_generation;
            let initial = self
                .path
                .as_ref()
                .and_then(|p| p.parent())
                .map(|p| p.to_owned());
            let send = self.send.clone();
            let owner = self.dialog_owner();
            let ctx = self.ctx.clone();

            let policy = self.policy.clone();
            std::thread::spawn(move || {
                let result = crate::native_dialog::pick_folder(owner, initial)
                    .map_err(|e| e.to_string())
                    .and_then(|picked| {
                        picked
                            .map(|path| {
                                let path = path.canonicalize().map_err(|e| e.to_string())?;
                                if !path.is_dir() || !privacy::allows_worker(&policy, &path) {
                                    return Err(
                                        tr("the-folder-is-locked-or-unavailable").to_owned()
                                    );
                                }
                                Ok(path)
                            })
                            .transpose()
                    });
                let _ = send.send(Event::FolderPicked(token, operation, catalog, result));
                ctx.request_repaint();
            });
            return;
        }
        self.browse_folder = folder;
        self.browse_catalog = catalog;
        self.dialog = Dialog::Browse;
        let mut starts = Vec::new();
        if let Some(p) = self.path.as_ref().and_then(|p| p.parent()) {
            starts.push(p.to_owned());
        }
        if let Some(p) =
            directories::UserDirs::new().and_then(|d| d.picture_dir().map(|p| p.to_owned()))
        {
            starts.push(p);
        }
        if let Ok(p) = std::env::current_dir() {
            starts.push(p);
        }
        if !starts.is_empty() {
            self.browse_candidates(starts)
        }
    }
    fn lock(&mut self) {
        let displayed = self.displayed_path.clone();
        let private_canvas = self.private_canvas;
        let show_gallery =
            self.gallery.expanded || self.ui_collection == crate::gallery::Context::Favorites;
        self.privacy_session.revoke();
        self.clear_locked_content();
        if show_gallery {
            self.gallery.context = self.ui_collection;
            self.gallery.expanded = true;
        }
        self.private_canvas = private_canvas;
        if let Some(path) = displayed
            && !self.config.privacy.protected_folders.is_empty()
        {
            // Hide pixels now. Resolving a path through a junction or a share
            // can block, so classify it away from the UI thread.
            let snapshot = self.policy.read().unwrap().clone();
            let request = self.photo_request;
            self.private_canvas = PrivateCanvas::Checking(request);
            let send = self.send.clone();
            let ctx = self.ctx.clone();
            std::thread::spawn(move || {
                let private = matches!(snapshot.check_public(&path), Ok(false));
                let _ = send.send(Event::LockedPhotoChecked { request, private });
                ctx.request_repaint();
            });
        }
    }
    fn clear_locked_content(&mut self) {
        self.close_on_startup_unlock_cancel = false;
        self.pending_private_open = None;
        if let Some(loader) = &mut self.photo_info {
            loader.select(None, &self.ctx);
        }
        self.playback_feedback = None;
        self.backdrop.clear();
        self.source_progress_token = self.source_progress_token.wrapping_add(1);
        self.source_progress.clear();
        self.pending_source_indexes.clear();
        self.feedback = None;
        self.delete_capture = None;
        self.restore_feedback_path = None;
        self.sidecar_notice = None;
        self.cancel_crop(false);
        self.gallery_open_pending = false;
        self.cancel_grid_selection();
        self.grid_seed = None;
        self.planned_navigation = None;
        self.planned_warning = None;
        self.gallery.invalidate();
        self.gallery.expanded = false;
        self.gallery_current = None;
        self.playback_request = None;
        self.unlocked = false;
        self.reset_privacy_form();
        self.media_authorizations.clear();
        self.collection_active = false;
        *self.policy.write().unwrap() = privacy::snapshot(&self.config.privacy, false);
        self.library.cancel_scans();
        self.playing = false;
        self.clear();
        self.view = None;
        self.command(Command::Clear);
        self.dialog = Dialog::None;
        self.system_unlock = SystemUnlock::Ready;
        self.pin.clear();
        self.pin_confirm.clear();
        self.rename.clear();
        self.move_target.clear();
        self.move_session = None;
        self.move_capture = None;
        self.move_pending = None;
        self.rename_session = None;
        self.rename_pending = None;
        self.grid_rotation_pending = None;
        self.grid_crop_pending = None;
        self.grid_info_path = None;
        self.grid_info_detail_path = None;
        self.grid_open_with = false;
        if let Some(id) = self.grid_open_with_popup.take() {
            egui::Popup::close_id(&self.ctx, id);
        }
        self.grid_open_with_armed = false;
        self.grid_open_with_pos = None;
        self.grid_open_with_return_focus = None;
        self.grid_open_with_action = None;
        self.grid_open_with_identity = None;
        if let Some(worker) = &self.grid_prepare {
            worker.cancel();
        }
        self.new_private.clear();
        self.browse_clear();
        self.operation_generation += 1;
        self.status = tr("protected-folders-locked").into();
    }
    fn star(&mut self) {
        if self.busy {
            self.photo_action_wait();
            return;
        }
        let Some(p) = self
            .path
            .clone()
            .filter(|p| self.displayed_path.as_ref() == Some(p) && self.allowed(p))
        else {
            return;
        };
        let value = !self.favorites.contains(&p);
        if !self.set_photo_favorite(&p, value) {
            return;
        }
        if !value
            && self.gallery.context == crate::gallery::Context::Favorites
            && !self.gallery.remove_favorite_from_source(&p)
            && let Some(query) = self.favorite_query()
        {
            self.gallery.reorder_favorite_database(query);
        }
        if !self.config.reduce_motion {
            self.feedback = Some(Feedback {
                kind: if value {
                    motion::FeedbackKind::FavoriteAdded
                } else {
                    motion::FeedbackKind::FavoriteRemoved
                },
                started: Instant::now(),
                frame: None,
                backdrop: None,
            });
            self.ctx.request_repaint();
        }
        let _ = self
            .library
            .tx
            .send((self.generation, Command::Star(p, value)));
    }
    fn rotate(&mut self, cw: bool) {
        let Some(p) = self
            .path
            .clone()
            .filter(|p| self.displayed_path.as_ref() == Some(p) && self.allowed(p))
        else {
            return;
        };
        if self.busy || self.photo_in_flight || self.delete_pending || self.rotation.is_some() {
            return;
        }
        let Some(photo) = self.photo.clone() else {
            return;
        };
        if !photo.rotate_supported {
            self.status = tr("the-image-cannot-be-rewritten-in-its-original-format").into();
            return;
        }
        self.sidecar_notice = None;
        if let Some(texture) = self.texture.clone() {
            self.finish_transition();
            self.playing = false;
            self.rotation = Some(RotationAnimation {
                frame: PreviousFrame {
                    texture,
                    original: photo.original,
                    path: p.clone(),
                    fit: self.fit,
                    zoom: self.zoom,
                    pan: self.pan,
                },
                clockwise: cw,
                started: Instant::now(),
                reload_started: false,
            });
        }
        self.busy = true;
        let policy = self.policy.clone();
        let mode = self.config.exif_rotation;
        let send = self.send.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = crate::crop_edits::rotate_preserving_crop(
                &p,
                cw,
                &photo.source_identity,
                photo.source_original,
                photo.source_orientation,
                photo.applied_crop,
                &policy,
                mode,
            )
            .map_err(|error| error.to_string());
            let _ = send.send(Event::Rotated(p, result));
            ctx.request_repaint();
        });
    }
    fn drain(&mut self) {
        while let Some(result) = self.settings_writer.poll() {
            if let Err(error) = result {
                crate::support_log::record(crate::support_log::Level::Error, "Settings", || {
                    "Settings write failed".into()
                });
                self.status = trf("could-not-save-settings", &[("error", (error).to_string())]);
            }
        }
        use crate::deletion::Event as DeleteEvent;
        while let Ok(event) = self.deletion.rx.try_recv() {
            match event {
                DeleteEvent::ConfirmPermanent {
                    request,
                    restored_id,
                } => {
                    let path = &request.path;
                    if let Some(id) = restored_id {
                        self.delete_notices.retain(|notice| notice.id != id);
                        self.gallery.restore_deleted(path);
                        if self.allowed(path) {
                            self.command(Command::UndoDeleteKeepingSelection(
                                path.clone(),
                                self.deletion_roots(),
                            ));
                            self.refresh_source_progress();
                        } else {
                            self.deferred_restores.push(path.clone());
                        }
                    } else {
                        self.delete_pending = false;
                        self.busy = false;
                        self.delete_capture = None;
                        self.end_delete_timing("permanent_confirmation_required");
                        if self.displayed_path.as_ref() == Some(path) && self.animation.is_none() {
                            self.animation = Some(crate::animation::Stream::start(
                                path.clone(),
                                self.policy.clone(),
                                self.ctx.clone(),
                            ));
                            self.animation_due = Instant::now();
                        }
                    }
                    if self.allowed(path) {
                        self.delete_confirmations.push_back(request);
                    }
                }
                DeleteEvent::Staged {
                    id,
                    path,
                    permanent,
                    recycle_unavailable,
                    expires,
                } => {
                    let mut delete_timing = self.take_delete_timing(|phase| {
                        matches!(phase, DeletePhase::Staging(source) if same_folder(source, &path))
                    });
                    if let Some(timing) = &mut delete_timing {
                        timing.mark("file_staged", format_args!("staged={id}"));
                    }
                    self.delete_pending = false;
                    self.gallery.set_removal_direction(self.delete_direction);
                    self.gallery.stage_deleted(&path);
                    if let Some(frame) = self.delete_capture.take().filter(|f| {
                        f.path == path && self.allowed(&path) && !self.config.reduce_motion
                    }) {
                        self.feedback = Some(Feedback {
                            kind: motion::FeedbackKind::Discard,
                            started: Instant::now(),
                            frame: Some(frame),
                            backdrop: None,
                        });
                    }
                    self.delete_notices.push(DeleteNotice {
                        id,
                        path: path.clone(),
                        permanent,
                        recycle_unavailable,
                        expires,
                    });
                    if self.path.as_ref() == Some(&path) {
                        self.clear();
                    } else if self.displayed_path.as_ref() == Some(&path) {
                        // A newer load may already be in flight; discard only the old display.
                        self.finish_transition();
                        self.animation = None;
                        self.displayed_path = None;
                        self.displayed_pixels = None;
                        self.photo = None;
                        self.texture = None;
                    }
                    self.command(Command::StageDeleteDirected {
                        path,
                        roots: self.deletion_roots(),
                        direction: self.delete_direction,
                    });
                    if let Some(mut timing) = delete_timing {
                        if self.busy {
                            timing.mark(
                                "selection_queued",
                                format_args!("library={}", self.generation),
                            );
                            self.delete_timing =
                                Some((timing, DeletePhase::Selecting(self.generation)));
                        } else {
                            timing.mark("selection_queue_failed", "");
                        }
                    }
                    self.refresh_source_progress();
                }
                DeleteEvent::Restored { id, path } => {
                    self.delete_pending = false;
                    self.delete_notices.retain(|n| n.id != id);
                    self.gallery.restore_deleted(&path);
                    let return_to_photo = self.undo_generation.take() == Some(self.generation);
                    self.restore_feedback_path =
                        (return_to_photo && self.allowed(&path)).then(|| path.clone());
                    if self.allowed(&path) {
                        let command = if return_to_photo {
                            Command::UndoDelete(path, self.deletion_roots())
                        } else {
                            Command::UndoDeleteKeepingSelection(path, self.deletion_roots())
                        };
                        self.command(command);
                        self.refresh_source_progress();
                        self.status = tr("photo-restored").into();
                    } else {
                        self.deferred_restores.push(path);
                    }
                }
                DeleteEvent::Committed { id, path } => {
                    self.delete_notices.retain(|n| n.id != id);
                    self.remove_deleted_favorite(&path);
                    let previous = self.generation;
                    self.command(Command::CommitDelete(path.clone(), self.deletion_roots()));
                    if let Some(mut timing) = self.take_delete_timing(
                        |phase| matches!(phase, DeletePhase::Selecting(generation) if *generation == previous),
                    ) {
                        if self.busy {
                            timing.mark("selection_replaced_by_delete_commit", format_args!("staged={id} previous_library={previous} library={}", self.generation));
                            self.delete_timing = Some((timing, DeletePhase::Selecting(self.generation)));
                        } else {
                            timing.mark("selection_queue_failed", "");
                        }
                    }
                    // Keep the tombstone for this session: non-active catalog
                    // maintenance may still be pending on an offline source.
                    self.refresh_source_progress();
                }
                DeleteEvent::Error {
                    id,
                    path,
                    message,
                    restored,
                } => {
                    if let Some(mut timing) = self.take_delete_timing(|phase| {
                        matches!(phase, DeletePhase::Staging(source) if same_folder(source, &path))
                    }) {
                        timing.mark("staging_failed", "");
                    }
                    crate::support_log::record(crate::support_log::Level::Error, "Files", || {
                        "Photo deletion or undo failed".into()
                    });
                    self.delete_pending = false;
                    self.busy = false;
                    self.delete_capture = None;
                    if self.displayed_path.as_ref() == Some(&path) && self.animation.is_none() {
                        self.animation = Some(crate::animation::Stream::start(
                            path.clone(),
                            self.policy.clone(),
                            self.ctx.clone(),
                        ));
                        self.animation_due = Instant::now();
                    }
                    if restored {
                        self.gallery.restore_deleted(&path);
                    }
                    if let Some(id) = id {
                        self.delete_notices.retain(|n| n.id != id);
                    }
                    if restored {
                        if self.allowed(&path) {
                            self.command(Command::UndoDelete(path.clone(), self.deletion_roots()));
                            self.refresh_source_progress();
                        } else {
                            self.deferred_restores.push(path.clone());
                        }
                    }
                    self.status = if self.allowed(&path) {
                        message
                    } else {
                        tr("the-operation-on-the-protected-file-was-not").into()
                    };
                }
            }
        }
        let mut restored = Vec::new();
        self.deferred_restores.retain(|path| {
            if privacy::allows_ui(&self.policy, path, &self.ctx) {
                restored.push(path.clone());
                false
            } else {
                true
            }
        });
        for path in restored {
            self.command(Command::UndoDelete(path, self.deletion_roots()));
            self.refresh_source_progress();
        }
        while let Ok(e) = self.events.try_recv() {
            let failed_operation = match &e {
                Event::CropFinished(_, Err(_)) => Some(("Editing", "Crop operation failed")),
                Event::Rotated(_, Err(_)) | Event::GridRotated { result: Err(_), .. } => {
                    Some(("Editing", "Rotation failed"))
                }
                Event::PhotoRenamed { result: Err(_), .. } => Some(("Files", "Rename failed")),
                Event::PhotoMovedAway { result: Err(_), .. } => Some(("Files", "Move failed")),
                Event::OpenWithInvoked(_, Err(_)) => {
                    Some(("Files", "Opening in another app failed"))
                }
                Event::Copied(Err(_)) => Some(("Clipboard", "Copy failed")),
                _ => None,
            };
            if let Some((area, message)) = failed_operation {
                crate::support_log::record(crate::support_log::Level::Error, area, || {
                    message.into()
                });
            }
            match e {
                #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
                Event::LogFolderOpenFailed(error) => {
                    self.status = trf("could-not-open-the-log-folder", &[("error", error)]);
                }
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                Event::DefaultAppUpdated(result) => {
                    self.default_app_pending = false;
                    self.default_app_result = Some(result);
                }
                Event::DroppedPaths(id, generation, operation, collection, crop_serial, path) => {
                    let current_id = self.ctx.data(|data| {
                        data.get_temp::<u64>(egui::Id::unique("drop-generation"))
                            .unwrap_or(0)
                    });
                    if id == current_id
                        && generation == self.generation
                        && operation == self.operation_generation
                        && collection == self.collection_session
                        && crop_serial == self.crop_serial
                        && self.dialog == Dialog::None
                        && self.crop_session.is_none()
                    {
                        if let Some((path, folder)) = path {
                            if folder {
                                self.content_requested = true;
                                self.open_folder_from_tree(path, false);
                            } else {
                                self.open(path);
                            }
                        } else {
                            self.status = tr("the-dropped-file-is-not-a-supported-image").into();
                        }
                    }
                }
                Event::CropHints(token, hints) => {
                    if self
                        .crop_session
                        .as_ref()
                        .is_some_and(|s| s.token == token && self.allowed(&s.path))
                        && let Some(state) =
                            self.crop_session.as_mut().and_then(|s| s.state.as_mut())
                    {
                        state.set_edge_hints(hints.vertical, hints.horizontal);
                    }
                }
                Event::CropFinished(token, result) => {
                    if !self
                        .crop_session
                        .as_ref()
                        .is_some_and(|s| s.token == token && self.allowed(&s.path))
                    {
                        continue;
                    }
                    match result {
                        Ok(CropCompletion::OverwriteChecked) => {
                            if let Some(session) = &mut self.crop_session {
                                session.saving = false;
                                session.checking_overwrite = false;
                                if let Some(state) = &mut session.state {
                                    state.open_confirmation();
                                }
                            }
                        }
                        Ok(completion @ (CropCompletion::Saved | CropCompletion::Reset)) => {
                            self.cancel_crop(true);
                            self.fit = true;
                            self.pan = Vec2::ZERO;
                            self.crop_notice =
                                Some(if matches!(completion, CropCompletion::Reset) {
                                    tr("crop-removed-showing-the-entire-original").into()
                                } else {
                                    tr("crop-saved-without-changing-the-original-image").into()
                                });
                        }
                        Ok(CropCompletion::Overwritten(warnings)) => {
                            self.cancel_crop(true);
                            self.fit = true;
                            self.pan = Vec2::ZERO;
                            self.crop_notice = Some(trf(
                                "the-original-was-cropped",
                                &[("a", (warnings.join(" ")).to_string())],
                            ));
                        }
                        Ok(CropCompletion::Exported(path, warnings)) => {
                            self.cancel_crop(false);
                            self.open(path);
                            self.crop_notice = Some(trf(
                                "cropped-copy-saved",
                                &[("a", (warnings.join(" ")).to_string())],
                            ));
                        }
                        Ok(CropCompletion::Cancelled) => {
                            if let Some(session) = &mut self.crop_session {
                                session.saving = false;
                                session.checking_overwrite = false;
                            }
                        }
                        Err(error) => {
                            if let Some(session) = &mut self.crop_session {
                                session.saving = false;
                                session.message = Some(if session.checking_overwrite {
                                    trf(
                                        "could-not-permanently-crop-this-file-you-can",
                                        &[("error", (error).to_string())],
                                    )
                                } else {
                                    error
                                });
                                session.checking_overwrite = false;
                            }
                        }
                    }
                }
                Event::OpenWithListed(path, result) => {
                    if self.open_with_path.as_ref() == Some(&path) && self.allowed(&path) {
                        self.open_with_loading = false;
                        match result {
                            Ok(mut handlers) => {
                                crate::open_with::sort_recent_handlers(
                                    &mut handlers,
                                    &self.config.open_with_recent,
                                );
                                self.open_with_entries = handlers
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, handler)| {
                                        let texture = handler.icon.as_ref().map(|image| {
                                            self.ctx.load_texture(
                                                format!("open-with-{i}"),
                                                image.clone(),
                                                egui::TextureOptions::LINEAR,
                                            )
                                        });
                                        OpenWithEntry { handler, texture }
                                    })
                                    .collect()
                            }
                            Err(error) => self.open_with_error = Some(error),
                        }
                    }
                }
                Event::OpenWithInvoked(_, Err(error)) => {
                    self.status = trf(
                        "could-not-open-in-the-application",
                        &[("error", (error).to_string())],
                    )
                }
                Event::OpenWithInvoked(id, Ok(())) => {
                    self.config.remember_open_with(id);
                    self.open_with_path = None;
                    self.save();
                }
                #[cfg(any(windows, target_os = "macos"))]
                Event::SharePrepared(path, anchor, result) => {
                    self.share_pending = false;
                    if self.shareable_photo() != Some(&path) || !self.allowed(&path) {
                        continue;
                    }
                    if result
                        .and_then(|file| self.show_share(file, anchor))
                        .is_err()
                    {
                        crate::support_log::record(
                            crate::support_log::Level::Warn,
                            "Files",
                            || "The system share picker failed".into(),
                        );
                        self.status = tr("share-photo-failed").into();
                    }
                }
                Event::Copied(result) => {
                    self.copy_pending = false;
                    self.status = match result {
                        Ok(()) => tr("image-copied-to-the-clipboard").into(),
                        Err(e) => trf("copy-failed", &[("e", (e).to_string())]),
                    };
                }
                Event::SourceOrders(orders) => {
                    self.resolving_source_orders = false;
                    for (root, order, descending) in orders {
                        if self.allowed(&root)
                            && let Some(source) =
                                self.config.slideshow_sources.iter_mut().find(|s| {
                                    same_folder(&s.root, &root) && s.order == SlideshowOrder::Stored
                                })
                        {
                            source.order = order;
                            source.descending = descending;
                        }
                    }
                    self.save();
                }
                Event::Listing(token, result)
                    if token == self.browse_generation && self.dialog == Dialog::Browse =>
                {
                    self.browse_loading = false;
                    match result {
                        BrowseResult::Directory(path, entries) => {
                            self.browse_input = display_path(&path);
                            self.browse_path = Some(path);
                            self.browse_entries = entries;
                        }
                        BrowseResult::Image(path) => {
                            if !self.browse_folder {
                                self.browse_clear();
                                self.dialog = Dialog::None;
                                self.open(path)
                            } else {
                                self.status = tr("choose-a-folder").into();
                            }
                        }
                        BrowseResult::Error => {
                            self.browse_input = self
                                .browse_path
                                .as_ref()
                                .map(|p| display_path(p))
                                .unwrap_or_default();
                            self.status = tr("the-folder-or-file-is-unavailable").into();
                        }
                    }
                }
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                Event::ImagePicked(token, operation, result) => {
                    self.native_browse_pending = false;
                    if token != self.browse_generation || operation != self.operation_generation {
                        continue;
                    }
                    match result {
                        Ok(Some(path)) if crate::files::is_image(&path) => self.open(path),
                        Ok(Some(_)) => self.status = tr("the-folder-or-file-is-unavailable").into(),
                        Ok(None) => {}
                        Err(error) => self.status = error,
                    }
                }
                Event::FolderPicked(token, operation, catalog, result) => {
                    self.native_browse_pending = false;
                    if token != self.browse_generation || operation != self.operation_generation {
                        continue;
                    }
                    match result {
                        Ok(Some(p)) if self.allowed(&p) => {
                            if catalog {
                                self.add_source(p);
                            } else {
                                self.open_target(p, true);
                            }
                        }
                        Ok(Some(_)) => {
                            self.status = tr("the-folder-is-locked-or-unavailable").into()
                        }
                        Ok(None) => {}
                        Err(e) => self.status = e,
                    }
                }
                Event::MoveCollisionPrepared(id, result) => {
                    self.apply_move_collision(id, result);
                }
                Event::MoveCollisionByteMatch(id, identical) => {
                    self.apply_move_collision_byte_match(id, identical);
                }
                Event::MoveCollisionOriginals(id, result) => {
                    self.apply_move_collision_originals(id, result);
                }
                Event::MoveFolderPicked(id, result) => {
                    self.apply_move_picker_result(id, result);
                }
                Event::MoveDestinationUsed(folder) => {
                    Settings::remember(&mut self.config.move_folders, folder);
                    self.save();
                }
                Event::RecoveredMoves(result) => match result {
                    Ok(outcome) if outcome.restored > 0 || outcome.retained > 0 => {
                        for path in &outcome.restored_paths {
                            self.gallery.invalidate_photo_thumbnail(path);
                        }
                        // The gallery already records the requested root before
                        // the first asynchronous folder listing creates a View.
                        if self.ui_collection == crate::gallery::Context::Folder
                            && self
                                .view
                                .as_ref()
                                .is_none_or(|view| !view.catalog && !view.mixed)
                            && let Some(root) = self.gallery.folder_root()
                            && outcome
                                .restored_paths
                                .iter()
                                .any(|path| path.starts_with(&root))
                        {
                            self.recovery_refresh_pending = Some((self.collection_session, root));
                        }
                        self.status = trf(
                            "moves-recovered-backups-to-check",
                            &[
                                (
                                    "a",
                                    (crate::number_format::integer(outcome.restored as u64))
                                        .to_string(),
                                ),
                                (
                                    "b",
                                    (crate::number_format::integer(outcome.retained as u64))
                                        .to_string(),
                                ),
                            ],
                        );
                    }
                    Err(_) => self.status = tr("could-not-check-the-move-backups").into(),
                    Ok(_) => {}
                },
                Event::PrivateFolderPicked(token, epoch, result) => {
                    self.apply_private_folder_picker(token, epoch, result)
                }
                #[cfg(unix)]
                Event::PrivateLocationsConfirmed {
                    profile,
                    roots,
                    confirmed,
                } => {
                    if profile == self.settings_path
                        && roots.iter().map(|p| p.as_os_str()).eq(self
                            .config
                            .privacy
                            .protected_folders
                            .iter()
                            .map(|p| p.as_os_str()))
                    {
                        let mut changed = false;
                        for location in confirmed {
                            changed |= self.config.privacy.mark_canonical_location(location);
                        }
                        if changed {
                            // Keep in-flight startup and navigation authorizations
                            // valid. Use confirmations at the next policy refresh.
                            self.save();
                        }
                    }
                }
                Event::PrivateFolderValidated(token, epoch, lane, input, result) => {
                    self.private_validation_lanes.remove(&lane);
                    if token == self.operation_generation
                        && self.unlocked
                        && self
                            .policy
                            .read()
                            .is_ok_and(|p| p.unlocked && p.epoch == epoch)
                    {
                        match result {
                            Ok(path) => {
                                if self.config.privacy.add_validated_directory(path) {
                                    self.sync_unlocked_privacy_policy();
                                    self.save();
                                }
                                if self.new_private == input {
                                    self.new_private.clear();
                                }
                            }
                            Err(error) if self.new_private == input => {
                                self.private_error = Some(error)
                            }
                            Err(_) => {}
                        }
                    }
                }
                Event::PhotoMovedAway {
                    move_id,
                    operation,
                    photo_request,
                    origin_session,
                    origin_root,
                    origin_context,
                    origin_mixed,
                    roots,
                    direction,
                    source,
                    result,
                    undo,
                } => {
                    let pending_move = self.move_pending == Some(move_id);
                    if pending_move {
                        self.move_pending = None;
                        self.move_session = None;
                    }
                    let same_album = operation == self.operation_generation
                        && origin_session == self.collection_session
                        && origin_context == self.ui_collection
                        && origin_mixed == self.collection_active
                        && (origin_mixed
                            || self
                                .view
                                .as_ref()
                                .map(|view| &view.root)
                                .filter(|root| !root.as_os_str().is_empty())
                                == origin_root.as_ref());
                    let current = same_album
                        && photo_request == self.photo_request
                        && self.path.as_ref() == Some(&source)
                        && self.displayed_path.as_ref() == Some(&source);
                    if current || (pending_move && same_album && !self.photo_in_flight) {
                        self.busy = false;
                    }
                    let capture =
                        if self.move_capture.as_ref().is_some_and(|(token, frame)| {
                            *token == operation && frame.path == source
                        }) {
                            self.move_capture.take().map(|(_, frame)| frame)
                        } else {
                            None
                        };
                    match result {
                        Ok(destination) if destination == source => {
                            if current {
                                self.status = tr("the-photo-is-already-in-this-folder").into();
                            }
                        }
                        Ok(destination) => {
                            self.gallery.invalidate_photo_thumbnail(&destination);
                            let undoable = undo.is_some();
                            if let Some(receipt) = undo {
                                self.move_undo.push(MoveUndo {
                                    id: move_id,
                                    receipt,
                                    roots: roots.clone(),
                                    origin_session,
                                    expires: Instant::now() + MOVE_UNDO_WINDOW,
                                    staged: same_album,
                                    source_was_favorite: self
                                        .favorites
                                        .iter()
                                        .any(|path| same_folder(path, &source)),
                                    destination_was_favorite: self
                                        .favorites
                                        .iter()
                                        .any(|path| same_folder(path, &destination)),
                                });
                            }
                            self.relocate_favorite(&source, &destination);
                            self.save();
                            if same_album {
                                self.gallery.set_removal_direction(direction);
                                self.gallery.stage_deleted(&source);
                                if current {
                                    let frame = capture.filter(|_| {
                                        self.allowed(&source) && !self.config.reduce_motion
                                    });
                                    self.clear();
                                    if let Some(frame) = frame {
                                        self.feedback = Some(Feedback {
                                            kind: motion::FeedbackKind::Discard,
                                            started: Instant::now(),
                                            frame: Some(frame),
                                            backdrop: None,
                                        });
                                    }
                                }
                                self.command(if undoable {
                                    Command::StageDeleteDirected {
                                        path: source,
                                        roots,
                                        direction,
                                    }
                                } else {
                                    Command::RemoveMoved {
                                        path: source,
                                        roots,
                                        direction,
                                    }
                                });
                                self.refresh_source_progress();
                            } else {
                                let _ = self.library.tx.send((
                                    self.generation,
                                    Command::CommitMovedMaintenance {
                                        path: source,
                                        roots,
                                    },
                                ));
                            }
                        }
                        Err(error) if current => self.status = error,
                        Err(_) => {}
                    }
                }
                Event::MoveUndone(undo, result) => {
                    self.move_undo_worker.take();
                    match result {
                        Ok(()) => {
                            let MoveUndo {
                                receipt,
                                roots,
                                source_was_favorite,
                                destination_was_favorite,
                                ..
                            } = *undo;
                            let return_to_photo = self.undo_generation.take()
                                == Some(self.generation)
                                && self.allowed(&receipt.original);
                            self.gallery.restore_deleted(&receipt.original);
                            self.gallery
                                .invalidate_photo_thumbnail(&receipt.destination);
                            if self
                                .favorites
                                .iter()
                                .any(|p| same_folder(p, &receipt.destination))
                            {
                                let removed: Vec<_> = self
                                    .favorites
                                    .iter()
                                    .filter(|p| {
                                        !destination_was_favorite
                                            && same_folder(p, &receipt.destination)
                                    })
                                    .cloned()
                                    .collect();
                                let restore = source_was_favorite || !destination_was_favorite;
                                let added = if restore
                                    && !self
                                        .favorites
                                        .iter()
                                        .any(|p| same_folder(p, &receipt.original))
                                {
                                    std::slice::from_ref(&receipt.original)
                                } else {
                                    &[]
                                };
                                self.edit_favorites(&removed, added);
                            }
                            self.save();
                            if return_to_photo {
                                self.restore_feedback_path = Some(receipt.original.clone());
                                self.command(Command::UndoDelete(receipt.original.clone(), roots));
                            } else {
                                self.command(Command::UndoDeleteKeepingSelection(
                                    receipt.original.clone(),
                                    roots,
                                ));
                            }
                            self.refresh_source_progress();
                            self.status = tr("move-undone").into();
                            std::thread::spawn(move || drop(receipt));
                        }
                        Err(error) => {
                            self.undo_generation = None;
                            self.status = if self.allowed(&undo.receipt.original)
                                && self.allowed(&undo.receipt.destination)
                            {
                                trf("could-not-undo-the-move", &[("error", (error).to_string())])
                            } else {
                                tr("could-not-undo-the-move-file-unavailable").into()
                            };
                            self.move_undo.push(*undo);
                        }
                    }
                }
                Event::GridRotated {
                    id,
                    operation,
                    origin_session,
                    source,
                    result,
                } => {
                    let pending = self.grid_rotation_pending == Some(id);
                    if pending {
                        self.grid_rotation_pending = None;
                    }
                    if pending
                        && operation == self.operation_generation
                        && origin_session == self.collection_session
                    {
                        if !self.photo_in_flight {
                            self.busy = false;
                        }
                        match result {
                            Ok(()) => {
                                self.gallery.invalidate_photo_thumbnail(&source);
                                if self.path.as_ref() == Some(&source) && self.allowed(&source) {
                                    self.reload_cropped_photo(source);
                                }
                            }
                            Err(error) => self.status = error,
                        }
                    }
                }
                Event::PhotoRenamed {
                    rename_id,
                    operation,
                    photo_request,
                    origin_session,
                    origin_root,
                    origin_context,
                    origin_mixed,
                    roots,
                    source,
                    result,
                } => {
                    let pending = self.rename_pending == Some(rename_id);
                    if pending {
                        self.rename_pending = None;
                        self.ctx.data_mut(|data| {
                            data.remove::<Instant>(
                                egui::Id::unique("rename-panel").with(("started", rename_id)),
                            )
                        });
                    }
                    let same_album = operation == self.operation_generation
                        && origin_session == self.collection_session
                        && origin_context == self.ui_collection
                        && origin_mixed == self.collection_active
                        && (origin_mixed
                            || self
                                .view
                                .as_ref()
                                .map(|view| &view.root)
                                .filter(|root| !root.as_os_str().is_empty())
                                == origin_root.as_ref());
                    let current = same_album
                        && photo_request == self.photo_request
                        && self.path.as_ref() == Some(&source)
                        && self.displayed_path.as_ref() == Some(&source);
                    if current || (pending && same_album && !self.photo_in_flight) {
                        self.busy = false;
                    }
                    let active_rename = pending
                        && same_album
                        && self.dialog == Dialog::Rename
                        && self.rename_session.as_ref().is_some_and(|session| {
                            session.id == rename_id && session.source == source
                        });
                    if active_rename && result.is_ok() {
                        self.dialog = Dialog::None;
                        self.rename_session = None;
                    }
                    match result {
                        Ok(destination) if destination == source => {}
                        Ok(destination) => {
                            self.relocate_favorite(&source, &destination);
                            if same_album {
                                self.gallery.prepare_rename_reselect(&source, &destination);
                                if current {
                                    self.clear();
                                }
                                self.command(Command::Relocate(source, destination));
                            } else {
                                let _ = self.library.tx.send((
                                    self.generation,
                                    Command::RelocateMaintenance {
                                        old: source,
                                        new: destination,
                                        roots,
                                    },
                                ));
                            }
                        }
                        Err(error) if active_rename => {
                            self.ctx.data_mut(|data| {
                                data.insert_temp(
                                    egui::Id::unique("rename-panel").with(("error", rename_id)),
                                    error,
                                )
                            });
                        }
                        Err(_) => {}
                    }
                }
                Event::Rotated(path, r) => {
                    self.busy = false;
                    if self.path.as_ref() == Some(&path) && self.allowed(&path) {
                        match r {
                            Ok(()) => {
                                if let Some(rotation) = &mut self.rotation {
                                    rotation.reload_started = true;
                                }
                            }
                            Err(error) => {
                                self.rotation = None;
                                let message = trf("rotation", &[("error", error)]);
                                self.status = message.clone();
                                self.crop_notice = Some(message.clone());
                                self.sidecar_notice =
                                    Some((message, Instant::now() + Duration::from_secs(8)));
                            }
                        }
                        // Source JPEG may already be rotated even if publishing
                        // its companion failed. Never retain stale pixels/crop data.
                        self.reload_cropped_photo(path);
                    }
                }
                Event::Unlocked(token, ok) if token == self.operation_generation => {
                    self.busy = false;
                    if ok {
                        self.complete_unlock();
                    } else {
                        self.attempts += 1;
                        self.retry_at = Instant::now()
                            + Duration::from_secs((self.attempts as u64 * 2).min(30));
                        self.status = tr("unlock-was-not-confirmed").into();
                        if self.dialog.is_unlock() {
                            self.ctx.data_mut(|data| {
                                data.insert_temp(
                                    egui::Id::unique("unlock-dialog-error"),
                                    tr("unlock-was-not-confirmed-2").to_owned(),
                                )
                            });
                        }
                        self.pin.clear();
                    }
                }
                Event::SystemUnlockFinished(token, verified) => {
                    self.finish_system_unlock(token, verified)
                }
                Event::LockedPhotoChecked { request, private }
                    if self.private_canvas == PrivateCanvas::Checking(request)
                        && !self.unlocked =>
                {
                    self.private_canvas = if private {
                        PrivateCanvas::Hidden
                    } else {
                        PrivateCanvas::None
                    };
                }
                _ => {}
            }
        }
        while self.library.maintenance_refresh_rx.try_recv().is_ok() {
            self.maintenance_refresh_pending = Some(self.collection_session);
        }
        while self.library.maintenance_warning_rx.try_recv().is_ok() {
            self.status = tr("could-not-finish-updating-an-index-after-deletion").into();
        }
        while let Ok((token, rows)) = self.library.source_progress_rx.try_recv() {
            if token == self.source_progress_token {
                self.merge_source_progress(rows);
            }
        }
        self.poll_source_indexes();
        while let Ok(r) = self.library.rx.try_recv() {
            self.pending_shuffles.retain(|(_, id)| *id != r.id);
            if r.id != self.generation {
                continue;
            }
            self.pending_explicit_photo = None;
            let mut delete_timing = self.take_delete_timing(
                |phase| matches!(phase, DeletePhase::Selecting(id) if *id == r.id),
            );
            self.busy = false;
            if self.planned_navigation == Some(r.id) {
                self.planned_navigation = None;
            }
            match r.result {
                Ok(mut v) => {
                    if let Some(pending) = self.pending_wrap.take()
                        && pending.generation == r.id
                        && !v.mixed
                        && v.root == pending.root
                        && v.total == pending.total
                        && v.position == pending.target
                        && v.path.as_ref().is_some_and(|path| path != &pending.from)
                    {
                        self.ready_wrap = v.path.clone().map(|path| (path, pending.direction));
                    }
                    if let Some(warning) = v.playback_warning.take() {
                        self.status = warning.clone();
                        self.planned_warning = Some(warning);
                    }
                    self.merge_source_progress(v.source_progress.clone());
                    let path = v.path.clone();
                    if let Some(timing) = &mut delete_timing {
                        timing.mark(
                            "selection_ready",
                            format_args!("library={} replacement={}", r.id, path.is_some()),
                        );
                    }
                    let next = v.next.clone();
                    if self.gallery.context == crate::gallery::Context::Folder
                        && !v.catalog
                        && !v.mixed
                        && !v.root.as_os_str().is_empty()
                    {
                        self.gallery
                            .set_folder_options(Some(v.root.clone()), self.config.folder_recursive);
                    }
                    self.view = Some(v);
                    if self.gallery_dirty {
                        self.gallery_dirty = false;
                        // The same-album mutation has already staged the neighboring
                        // grid position. Keep that selection through the source refresh.
                        self.refresh_gallery_source(self.gallery.context, true);
                    }
                    if let Some(p) = path {
                        if needs_photo_request(
                            self.path.as_ref(),
                            &p,
                            self.photo.is_some(),
                            self.photo_in_flight,
                        ) {
                            self.request(p, next)
                        } else if self.photo_in_flight {
                            self.pending_prefetch = next;
                        } else {
                            let _ = self.media.tx.send(media::Command::Prefetch(next));
                        }
                    } else if self.pending_private_open.is_none()
                        && self.pending_private_folder.is_none()
                    {
                        let private_canvas = self.private_canvas;
                        self.clear();
                        self.private_canvas = private_canvas;
                        self.status = tr("no-available-images").into();
                    }
                    if let Some(mut timing) = delete_timing {
                        if self.photo.is_some() {
                            timing.mark("selection_kept_existing_view", "");
                        } else if self.photo_in_flight {
                            timing
                                .mark("media_queued", format_args!("media={}", self.photo_request));
                            self.delete_timing =
                                Some((timing, DeletePhase::Loading(self.photo_request)));
                        } else if self.path.is_some() {
                            timing.mark("media_queue_failed", "");
                        } else {
                            timing.mark("no_replacement", "");
                        }
                    }
                }
                Err(e) => {
                    if let Some(mut timing) = delete_timing {
                        timing.mark("selection_failed", format_args!("library={}", r.id));
                    }
                    self.playing = false;
                    crate::support_log::record(crate::support_log::Level::Error, "Library", || {
                        "Collection request failed".into()
                    });
                    if self.gallery_dirty {
                        self.gallery_dirty = false;
                        self.gallery_reset(self.gallery.context);
                    }
                    self.status = e;
                }
            }
        }
        while let Ok(r) = self.media.rx.try_recv() {
            if r.id != self.photo_request {
                continue;
            }
            let mut delete_timing = self.take_delete_timing(
                |phase| matches!(phase, DeletePhase::Loading(id) if *id == r.id),
            );
            if let Some(timing) = &mut delete_timing {
                timing.mark(
                    "media_reply",
                    format_args!("media={} decoded={}", r.id, r.photo.is_ok()),
                );
            }
            let authorized = r
                .authorization
                .as_ref()
                .is_some_and(|proof| privacy::accept_authorized(&self.policy, proof, &r.path));
            if !authorized {
                if let Some(mut timing) = delete_timing {
                    timing.mark("media_not_authorized", "");
                }
                let pending = self.pending_private_open.take();
                self.clear();
                self.busy = false;
                self.status = tr("the-item-is-locked-or-unavailable").into();
                if self.config.privacy.pin_hash.is_some() && !self.unlocked {
                    self.pending_private_open = pending;
                    if !self.dialog.is_unlock() {
                        self.dialog = Dialog::Unlock;
                    }
                }
                continue;
            }
            if let Some(proof) = r.authorization {
                self.media_authorizations.push_back(proof);
                while self.media_authorizations.len() > 8 {
                    self.media_authorizations.pop_front();
                }
            }
            self.pending_private_open = None;
            self.close_on_startup_unlock_cancel = false;
            self.photo_in_flight = false;
            let quality_upgrade = std::mem::take(&mut self.quality_in_flight);
            let preserve_pan = self.preserve_pan_request.take() == Some(r.id);
            if let Some(started) = self.loading_started
                && started.elapsed() >= Duration::from_millis(500)
            {
                crate::support_log::record(crate::support_log::Level::Warn, "Media", || {
                    format!(
                        "Result accepted after {} ms (request {})",
                        started.elapsed().as_millis(),
                        r.id
                    )
                });
            }
            let delayed = self
                .loading_started
                .is_some_and(|started| started.elapsed() >= Duration::from_millis(150));
            self.loading_started = None;
            if r.photo.is_ok() && !self.pending_prefetch.is_empty() {
                let _ = self.media.tx.send(media::Command::Prefetch(std::mem::take(
                    &mut self.pending_prefetch,
                )));
            } else {
                self.pending_prefetch.clear();
            }
            crate::startup_profile::mark_request("media_ready_accepted", r.id);
            self.busy = false;
            match r.photo {
                Ok(p) => {
                    self.photo_load_error = None;
                    self.path = Some(r.path.clone());
                    let changed = self.displayed_path.as_ref() != Some(&r.path);
                    let previous = if changed {
                        self.pending_previous.take().filter(|_| !delayed)
                    } else {
                        None
                    };
                    let restore_backdrop = if self.restore_feedback_path.as_ref() == Some(&r.path) {
                        previous.clone()
                    } else {
                        None
                    };
                    let opening = previous.is_none();
                    let animate = changed
                        && if opening {
                            self.config.animate_opening
                        } else {
                            self.config.transition_style != TransitionStyle::None
                        };
                    if !(quality_upgrade && !changed) {
                        self.transition = animate.then(|| ImageTransition {
                            elapsed: Duration::ZERO,
                            queued_frame: self.ctx.cumulative_frame_nr(),
                            last_frame: None,
                            last_visible_at: None,
                            style: self.config.transition_style,
                            opening,
                            direction: self.navigation_direction,
                            previous,
                        });
                    }
                    self.displayed_path = Some(r.path.clone());
                    self.texture = Some({
                        let _s = crate::startup_profile::span_request("texture_register_cpu", r.id);
                        self.ctx.load_texture(
                            "photo",
                            p.pixels.clone(),
                            egui::TextureOptions::LINEAR,
                        )
                    });
                    if let Some(mut timing) = delete_timing.take() {
                        timing.mark("texture_registered", format_args!("media={}", r.id));
                        self.delete_timing = Some((timing, DeletePhase::Drawing(r.path.clone())));
                    }
                    self.crop_original_ready(&r.path, &p);
                    if let Some(message) = &p.sidecar_warning {
                        self.sidecar_notice =
                            Some((message.clone(), Instant::now() + Duration::from_secs(8)));
                    }
                    self.status = self
                        .crop_notice
                        .take()
                        .or_else(|| p.sidecar_warning.clone())
                        .unwrap_or_else(|| self.planned_warning.take().unwrap_or_default());
                    self.displayed_pixels = Some(p.pixels.clone());
                    self.photo = Some(p);
                    if let Some((path, direction)) = self.ready_wrap.take()
                        && path == r.path
                    {
                        self.show_navigation_notice(direction, false);
                    }
                    if self
                        .restore_feedback_path
                        .take()
                        .is_some_and(|path| path == r.path)
                        && !self.config.reduce_motion
                    {
                        self.feedback = Some(Feedback {
                            kind: motion::FeedbackKind::Restore,
                            started: Instant::now(),
                            frame: None,
                            backdrop: restore_backdrop,
                        });
                        self.transition = None;
                    }
                    if !quality_upgrade {
                        self.animation = self.crop_session.is_none().then(|| {
                            crate::animation::Stream::start(
                                r.path.clone(),
                                self.policy.clone(),
                                self.ctx.clone(),
                            )
                        });
                        self.animation_due = Instant::now();
                        self.animation_count = 0;
                        if !preserve_pan {
                            self.pan = Vec2::ZERO;
                        }
                        self.slideshow_at = Instant::now();
                    }
                }
                Err(e) if quality_upgrade => {
                    self.status = e;
                }
                Err(e) => {
                    self.photo_load_error = Some(r.path.clone());
                    self.pending_previous = None;
                    self.feedback = None;
                    self.restore_feedback_path = None;
                    let crop_failed = self
                        .crop_session
                        .as_ref()
                        .is_some_and(|s| s.state.is_none());
                    self.photo = None;
                    self.finish_transition();
                    self.displayed_path = None;
                    self.displayed_pixels = None;
                    self.texture = None;
                    self.status = e.clone();
                    if crop_failed {
                        self.cancel_crop(true);
                        self.crop_notice = Some(e);
                    }
                    self.slideshow_at = Instant::now();
                }
            }
            if let Some(mut timing) = delete_timing {
                timing.mark("media_failed", "");
            }
        }
        if let Some((path, operation, identity)) = self.grid_crop_pending.clone() {
            if operation != self.operation_generation {
                self.grid_crop_pending = None;
            } else if !self.busy
                && !self.photo_in_flight
                && self.move_pending.is_none()
                && self.rename_pending.is_none()
                && self.grid_rotation_pending.is_none()
                && !self.delete_pending
                && !self.gallery.expanded
                && self.gallery_open_queued.is_none()
            {
                self.grid_crop_pending = None;
                if self.path.as_ref() == Some(&path) && self.displayed_path.as_ref() == Some(&path)
                {
                    if self
                        .photo
                        .as_ref()
                        .is_some_and(|photo| photo.source_identity == identity)
                    {
                        self.begin_crop();
                    } else {
                        self.status = tr("the-photo-changed-the-crop-tool-did-not").into();
                    }
                }
            }
        }
        if self.move_pending.is_some()
            || self.rename_pending.is_some()
            || self.grid_rotation_pending.is_some()
            || self.delete_pending
        {
            self.busy = true;
        }
        if self
            .maintenance_refresh_pending
            .is_some_and(|session| session != self.collection_session)
        {
            self.maintenance_refresh_pending = None;
        }
        if self.maintenance_refresh_pending.is_some()
            && !self.busy
            && !self.photo_in_flight
            && !self.delete_pending
            && self.dialog == Dialog::None
            && !self.gallery.expanded
        {
            self.maintenance_refresh_pending = None;
            self.command(Command::RefreshCurrent);
        }
        if self
            .recovery_refresh_pending
            .as_ref()
            .is_some_and(|(session, _)| *session != self.collection_session)
        {
            self.recovery_refresh_pending = None;
        }
        if !self.busy
            && !self.photo_in_flight
            && !self.delete_pending
            && self.dialog == Dialog::None
            && let Some((_, root)) = self.recovery_refresh_pending.take()
        {
            self.command(Command::OpenFolder {
                root,
                current: self.path.clone(),
                recursive: self.config.folder_recursive,
                sort: self.sort,
                descending: self.descending,
            });
        }
        if !self.busy && !self.photo_in_flight {
            self.loading_started = None;
        }
    }
    fn can_step(&self, d: i64) -> bool {
        let Some(view) = &self.view else { return false };
        if view.total == 0 {
            return false;
        }
        let repeat = if view.catalog || view.mixed {
            self.config.slideshow_repeat
        } else {
            self.config.folder_repeat
        };
        if repeat {
            return true;
        }
        if view.mixed {
            if d > 0 {
                !view.forward_end
            } else {
                !view.backward_end
            }
        } else if d > 0 {
            view.position + 1 < view.total
        } else {
            view.position > 0
        }
    }
    fn show_navigation_notice(&mut self, direction: i64, boundary: bool) {
        let now = Instant::now();
        let color = self.playback_feedback_color();
        let started = self
            .wrap_feedback
            .as_ref()
            .filter(|effect| {
                effect.interval_text.is_none()
                    && effect.direction == direction
                    && effect.boundary == boundary
            })
            .and_then(|effect| {
                let age = now.saturating_duration_since(effect.started);
                (age < motion::NAVIGATION_NOTICE_DURATION).then(|| {
                    if age < Duration::from_millis(180) {
                        effect.started
                    } else {
                        now - Duration::from_millis(180)
                    }
                })
            })
            .unwrap_or(now);
        self.wrap_feedback = Some(WrapFeedback {
            started,
            direction,
            color,
            boundary,
            interval_text: None,
        });
        self.ctx.request_repaint();
    }
    fn adjust_playback_interval(&mut self, delta: f32) {
        let old = self.config.slideshow_seconds;
        let current = if old.is_finite() {
            old.clamp(0.5, 60.0)
        } else {
            4.0
        };
        let next = (current + delta).clamp(0.5, 60.0);
        if old == next {
            return;
        }
        self.config.slideshow_seconds = next;
        self.slideshow_at = Instant::now();
        self.save();
        let now = Instant::now();
        let started = self
            .wrap_feedback
            .as_ref()
            .filter(|effect| effect.interval_text.is_some())
            .and_then(|effect| {
                let age = now.saturating_duration_since(effect.started);
                (age < motion::NAVIGATION_NOTICE_DURATION).then(|| {
                    if age < Duration::from_millis(180) {
                        effect.started
                    } else {
                        now - Duration::from_millis(180)
                    }
                })
            })
            .unwrap_or(now);
        self.wrap_feedback = Some(WrapFeedback {
            started,
            direction: 0,
            boundary: false,
            color: self.playback_feedback_color(),
            interval_text: Some(trf(
                "s-per-photo",
                &[("a", (crate::number_format::one_decimal(next)).to_string())],
            )),
        });
        self.ctx.request_repaint();
    }
    fn navigate(&mut self, d: i64) {
        self.smooth_zoom = None;
        self.scale_animation = None;
        self.ready_wrap = None;
        self.restore_feedback_path = None;
        self.navigation_direction = if d < 0 { -1 } else { 1 };
        self.slideshow_at = Instant::now();
        if self.view.as_ref().is_some_and(|v| v.total > 0) && !self.can_step(d) {
            if d > 0 {
                self.playing = false;
            }
            self.show_navigation_notice(d, true);
            return;
        }
        let wrap = self.view.as_ref().and_then(|v| {
            if self.busy || v.mixed || v.total <= 1 || !matches!(d, -1 | 1) {
                return None;
            }
            let from = v.path.clone()?;
            if self.path.as_ref() != Some(&from) {
                return None;
            }
            let target = boundary_wrap_target(v.position, v.total, d)?;
            Some((v.root.clone(), from, target, v.total))
        });
        self.pending_wrap = None;
        if self.view.as_ref().is_some_and(|v| v.total > 0) {
            self.command(Command::Step(d));
            if self.busy
                && let Some((root, from, target, total)) = wrap
            {
                self.pending_wrap = Some(PendingWrap {
                    generation: self.generation,
                    root,
                    from,
                    target,
                    total,
                    direction: d,
                });
            }
        }
    }
    fn photo_action_wait(&mut self) {
        self.status = tr("wait-for-the-photo-to-load").into();
        self.photo_action_notice = Some(Instant::now());
        self.ctx.request_repaint();
    }
    fn paint_photo_action_notice(&mut self, ui: &egui::Ui, viewport: egui::Rect) {
        let Some(started) = self.photo_action_notice else {
            return;
        };
        if started.elapsed() >= Duration::from_millis(1400) {
            self.photo_action_notice = None;
            return;
        }
        self.ctx.request_repaint_after(Duration::from_millis(100));
        ui.painter().with_clip_rect(viewport).text(
            viewport.center(),
            egui::Align2::CENTER_CENTER,
            tr("wait-for-the-photo-to-load"),
            egui::FontId::proportional(18.0),
            self.playback_feedback_color(),
        );
    }
    fn deletion_roots(&self) -> Vec<PathBuf> {
        // Path access checks can involve slow network I/O. The library worker
        // must recheck the current privacy policy before touching these roots.
        self.config
            .slideshow_sources
            .iter()
            .map(|s| s.root.clone())
            .collect()
    }
    fn delete_photo(&mut self) {
        if !crate::deletion::available()
            || self.busy
            || self.delete_pending
            || self.move_undo_worker.is_some()
            || self.transition.is_some()
            || self.path != self.displayed_path
        {
            return;
        }
        if self.photo.is_none() {
            return;
        }
        if let Some(path) = self.path.clone().filter(|p| self.allowed(p)) {
            self.begin_delete_timing(&path, "detail");
            if self
                .deletion
                .tx
                .send(crate::deletion::Command::DeleteExpected {
                    path: path.clone(),
                    permanent: self.config.delete_permanently,
                    expected: self.photo.as_ref().unwrap().source_identity.clone(),
                })
                .is_err()
            {
                self.end_delete_timing("staging_queue_failed");
                return;
            }
            self.delete_direction = i64::from(self.navigation_direction);
            self.delete_capture =
                self.texture
                    .as_ref()
                    .zip(self.photo.as_ref())
                    .map(|(texture, photo)| PreviousFrame {
                        texture: texture.clone(),
                        original: photo.original,
                        path,
                        fit: self.fit,
                        zoom: self.zoom,
                        pan: self.pan,
                    });
            self.animation = None;
            self.delete_pending = true;
            self.busy = true;
        }
    }

    fn process_delete_confirmation(&mut self) {
        if self.dialog != Dialog::None
            || self.crop_session.is_some()
            || self.busy
            || self.delete_pending
        {
            return;
        }
        while let Some(request) = self.delete_confirmations.front() {
            if !self.allowed(&request.path) {
                self.delete_confirmations.pop_front();
                continue;
            }
            if self.config.delete_permanently
                || request
                    .source
                    .as_ref()
                    .is_some_and(|source| self.config.permanent_delete_sources.contains(source))
            {
                self.finish_delete_confirmation(true);
            } else {
                self.dialog = Dialog::ConfirmPermanentDelete;
                self.remember_delete_source = false;
            }
            break;
        }
    }

    fn finish_delete_confirmation(&mut self, delete: bool) {
        let remember = std::mem::take(&mut self.remember_delete_source);
        if self.dialog == Dialog::ConfirmPermanentDelete {
            self.dialog = Dialog::None;
        }
        let Some(request) = self.delete_confirmations.pop_front() else {
            return;
        };
        if !delete || !self.allowed(&request.path) {
            return;
        }
        let source = remember.then(|| request.source.clone()).flatten();
        self.begin_delete_timing(&request.path, "confirmed_permanent");
        if self
            .deletion
            .tx
            .send(crate::deletion::Command::ConfirmPermanent(request))
            .is_err()
        {
            self.end_delete_timing("staging_queue_failed");
            return;
        }
        if let Some(source) = source
            && !self.config.permanent_delete_sources.contains(&source)
        {
            self.config.permanent_delete_sources.push(source);
            self.save();
        }
        self.delete_direction = i64::from(self.navigation_direction);
        self.delete_pending = true;
        self.busy = true;
    }

    fn take_delete_timing(
        &mut self,
        matches_phase: impl FnOnce(&DeletePhase) -> bool,
    ) -> Option<crate::support_log::DeleteTiming> {
        if self
            .delete_timing
            .as_ref()
            .is_some_and(|(_, phase)| matches_phase(phase))
        {
            self.delete_timing.take().map(|(timing, _)| timing)
        } else {
            None
        }
    }

    fn end_delete_timing(&mut self, reason: &'static str) {
        if let Some((mut timing, _)) = self.delete_timing.take() {
            timing.mark(reason, "");
        }
    }

    fn begin_delete_timing(&mut self, source: &Path, origin: &'static str) {
        self.end_delete_timing("superseded_by_new_delete");
        self.delete_timing = crate::support_log::DeleteTiming::start(origin)
            .map(|timing| (timing, DeletePhase::Staging(source.to_owned())));
    }
    #[cfg(any(windows, target_os = "macos"))]
    fn can_share(&self) -> bool {
        #[cfg(windows)]
        {
            self.share_sheet
                .get_or_init(|| crate::photo_share::ShareSheet::for_window(self.hwnd))
                .is_some()
        }
        #[cfg(target_os = "macos")]
        {
            self.native_dialog_window.is_some()
        }
    }

    #[cfg(any(windows, target_os = "macos"))]
    fn show_share(
        &mut self,
        file: crate::photo_share::PreparedFile,
        anchor: egui::Rect,
    ) -> anyhow::Result<()> {
        #[cfg(windows)]
        {
            let _ = anchor;
            let sheet = self
                .share_sheet
                .get_mut()
                .and_then(Option::as_mut)
                .ok_or_else(|| anyhow::anyhow!("Share picker unavailable"))?;
            sheet.show(file, self.policy.clone())?;
            Ok(())
        }
        #[cfg(target_os = "macos")]
        self.share_sheet.show(
            file,
            &self.policy,
            self.native_dialog_window.as_deref(),
            anchor,
            self.ctx.viewport_rect(),
        )
    }

    #[cfg(any(windows, target_os = "macos"))]
    fn shareable_photo(&self) -> Option<&PathBuf> {
        (can_target_displayed(self.busy, self.path.as_ref(), self.displayed_path.as_ref())
            && !self.gallery.expanded
            && self.transition.is_none()
            && !self.delete_pending)
            .then_some(self.displayed_path.as_ref())
            .flatten()
    }

    #[cfg(any(windows, target_os = "macos"))]
    fn share_photo(&mut self, anchor: egui::Rect) {
        if self.share_pending {
            return;
        }
        let Some(path) = self
            .shareable_photo()
            .filter(|path| self.allowed(path))
            .cloned()
        else {
            return;
        };
        self.share_pending = true;
        let (send, ctx, policy) = (self.send.clone(), self.ctx.clone(), self.policy.clone());
        std::thread::spawn(move || {
            let result = crate::photo_share::prepare(&path, &policy);
            let _ = send.send(Event::SharePrepared(path, anchor, result));
            ctx.request_repaint();
        });
    }

    fn copy_photo(&mut self) {
        if self.copy_pending
            || !can_target_displayed(self.busy, self.path.as_ref(), self.displayed_path.as_ref())
        {
            return;
        }
        let Some(path) = self.displayed_path.clone().filter(|p| self.allowed(p)) else {
            return;
        };
        let Some(pixels) = self.displayed_pixels.clone() else {
            return;
        };
        self.copy_pending = true;
        let include_original_file = self
            .photo
            .as_ref()
            .is_some_and(|photo| photo.applied_crop.is_none());
        let policy = self.policy.clone();
        let hwnd = self.hwnd;
        let send = self.send.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result =
                crate::clipboard::copy_image(&pixels, &path, hwnd, &policy, include_original_file)
                    .map_err(|e| e.to_string());
            let _ = send.send(Event::Copied(result));
            ctx.request_repaint();
        });
    }
    fn delete_snackbar(&mut self, ctx: &egui::Context) -> Option<egui::Rect> {
        use crate::shortcuts;

        let now = Instant::now();
        let layer =
            egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("delete-snackbar"));
        // Clear a previous animation transform even when privacy hides the notice immediately.
        ctx.set_transform_layer(layer, egui::emath::TSTransform::IDENTITY);
        self.delete_notices.retain(|n| n.expires > now);
        let expired: Vec<_> = self
            .move_undo
            .extract_if(.., |notice| notice.expires <= now)
            .collect();
        if !expired.is_empty() {
            for notice in &expired {
                self.commit_move_undo(notice);
            }
            std::thread::spawn(move || drop(expired));
        }
        let active = self.latest_undo_notice(now);
        if self
            .snackbar_visual
            .as_ref()
            .is_some_and(|v| !self.undo_notice_allowed(&v.notice))
        {
            self.snackbar_visual = None;
        }
        if let Some(notice) = active {
            if self
                .snackbar_visual
                .as_ref()
                .is_none_or(|v| v.notice.key() != notice.key() || v.hiding)
            {
                self.snackbar_visual = Some(SnackbarVisual {
                    notice,
                    started: now,
                    hiding: false,
                    from_visibility: 0.0,
                });
            }
        } else if let Some(visual) = &mut self.snackbar_visual
            && !visual.hiding
        {
            visual.from_visibility = visual.sample(now, self.config.reduce_motion).alpha;
            visual.started = now;
            visual.hiding = true;
        }
        let visual = self.snackbar_visual.as_ref()?;
        let sample = visual.sample(now, self.config.reduce_motion);
        if visual.hiding && sample.finished {
            self.snackbar_visual = None;
            return None;
        }
        let hiding = visual.hiding;
        let notice = visual.notice.clone();
        let message = if let UndoNotice::Move { destination, .. } = &notice
            && let Some(file) = destination.file_name()
        {
            trf(
                "photo-moved-with-name",
                &[("name", file.to_string_lossy().into_owned())],
            )
        } else {
            notice.label().to_owned()
        };
        let undo_shortcut =
            shortcuts::bindings(&self.config.shortcuts, &shortcuts::Action::UndoDelete)
                .iter()
                .map(shortcuts::Binding::display)
                .collect::<Vec<_>>()
                .join(" / ");
        let seconds = notice
            .expires()
            .saturating_duration_since(now)
            .as_secs_f64()
            .ceil() as u64;
        let mut undo = false;
        let snackbar = egui::Area::new(egui::Id::unique("delete-snackbar"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_TOP, [0.0, 16.0])
            .show(ctx, |ui| {
                ui.set_opacity(sample.alpha);
                ui.set_max_width((ctx.content_rect().width() - 32.0).max(160.0));
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    let undo_text = trf("undo-s", &[("seconds", (seconds).to_string())]);
                    let button_width = ui
                        .painter()
                        .layout_no_wrap(
                            undo_text.clone(),
                            egui::TextStyle::Button.resolve(ui.style()),
                            ui.visuals().text_color(),
                        )
                        .size()
                        .x
                        + 2.0 * ui.spacing().button_padding.x;
                    ui.horizontal_centered(|ui| {
                        let _label_rect = ui
                            .scope(|ui| {
                                ui.set_max_width(
                                    (ui.available_width()
                                        - button_width
                                        - ui.spacing().item_spacing.x)
                                        .max(40.0),
                                );
                                ui.add(egui::Label::new(&message).wrap()).rect
                            })
                            .inner;
                        let button = ui.add_enabled(
                            !self.delete_pending && self.move_undo_worker.is_none() && !hiding,
                            egui::Button::new(undo_text),
                        );
                        let button = if undo_shortcut.is_empty() {
                            button
                        } else {
                            button.on_hover_text(&undo_shortcut)
                        };
                        undo = button.clicked();
                        #[cfg(test)]
                        ctx.data_mut(|data| {
                            data.insert_temp(
                                egui::Id::unique("test-delete-snackbar-items"),
                                (_label_rect, button.rect),
                            )
                        });
                    });
                });
            });
        let center = snackbar.response.rect.center();
        ctx.set_transform_layer(
            snackbar.response.layer_id,
            egui::emath::TSTransform {
                scaling: sample.scale,
                translation: center.to_vec2() * (1.0 - sample.scale),
            },
        );
        if undo {
            self.request_undo(notice);
        }
        if sample.finished {
            ctx.request_repaint_after(Duration::from_millis(250));
        } else {
            ctx.request_repaint();
        }
        Some(snackbar.response.rect)
    }

    fn undo_notice_allowed(&self, notice: &UndoNotice) -> bool {
        match notice {
            UndoNotice::Delete(notice) => self.allowed(&notice.path),
            UndoNotice::Move {
                original,
                destination,
                ..
            } => self.allowed(original) && self.allowed(destination),
        }
    }

    fn latest_undo_notice(&self, now: Instant) -> Option<UndoNotice> {
        let deletion = self
            .delete_notices
            .iter()
            .rev()
            .find(|n| n.expires > now && self.allowed(&n.path));
        let moved = self
            .move_undo
            .iter()
            .filter(|n| {
                n.expires > now
                    && self.allowed(&n.receipt.original)
                    && self.allowed(&n.receipt.destination)
            })
            .max_by_key(|notice| notice.expires);
        if let Some(moved) = moved
            && deletion.is_none_or(|deleted| {
                moved.expires - MOVE_UNDO_WINDOW
                    >= deleted.expires
                        - Duration::from_secs(if deleted.recycle_unavailable { 30 } else { 10 })
            })
        {
            return Some(UndoNotice::Move {
                id: moved.id,
                original: moved.receipt.original.clone(),
                destination: moved.receipt.destination.clone(),
                expires: moved.expires,
            });
        }
        deletion.cloned().map(UndoNotice::Delete)
    }

    fn request_undo(&mut self, notice: UndoNotice) {
        if self.delete_pending
            || self.move_pending.is_some()
            || self.move_undo_worker.is_some()
            || notice.expires() <= Instant::now()
            || !self.undo_notice_allowed(&notice)
        {
            return;
        }
        match notice {
            UndoNotice::Delete(notice) => {
                if self
                    .deletion
                    .tx
                    .send(crate::deletion::Command::Undo(notice.id))
                    .is_ok()
                {
                    self.delete_pending = true;
                    self.undo_generation = Some(self.generation);
                }
            }
            UndoNotice::Move { id, .. } => {
                let Some(index) = self.move_undo.iter().position(|n| n.id == id) else {
                    return;
                };
                let mut undo = self.move_undo.remove(index);
                self.undo_generation =
                    (undo.origin_session == self.collection_session).then_some(self.generation);
                let policy = self.policy.clone();
                let sender = self.send.clone();
                let ctx = self.ctx.clone();
                self.move_undo_worker = Some(std::thread::spawn(move || {
                    let result = undo
                        .receipt
                        .undo(&policy)
                        .map_err(|error| error.to_string());
                    let _ = sender.send(Event::MoveUndone(Box::new(undo), result));
                    ctx.request_repaint();
                }));
            }
        }
    }

    fn commit_move_undo(&self, undo: &MoveUndo) {
        if undo.staged {
            // Commit only the staged index row. Its result must not displace
            // a newer selection or switch collections.
            let _ = self.library.tx.send((
                u64::MAX,
                Command::CommitDelete(undo.receipt.original.clone(), undo.roots.clone()),
            ));
        }
    }
    fn rename_dialog(&mut self) {
        if self.busy || self.path != self.displayed_path {
            self.photo_action_wait();
            return;
        }
        if let (Some(path), Some(photo)) = (self.displayed_path.clone(), self.photo.as_ref()) {
            self.open_rename_for_target(path, photo.source_identity.clone(), MoveOrigin::Detail);
        }
    }
    fn open_rename_for_target(
        &mut self,
        source: PathBuf,
        identity: crate::crop::SourceIdentity,
        origin: MoveOrigin,
    ) {
        let foreign_decode = matches!(origin, MoveOrigin::Grid { .. } | MoveOrigin::Strip { .. })
            && self.photo_in_flight
            && self.path.as_ref() != Some(&source);
        if self.move_pending.is_some()
            || self.rename_pending.is_some()
            || self.grid_rotation_pending.is_some()
            || self.delete_pending
            || (self.busy && !foreign_decode)
            || (self.photo_in_flight && !foreign_decode)
        {
            return;
        }
        self.rename_serial = self.rename_serial.wrapping_add(1);
        self.rename = source
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        self.rename_session = Some(RenameSession {
            id: self.rename_serial,
            source,
            identity,
            origin,
            gallery_context: self.gallery.context,
            photo_request: self.photo_request,
            operation: self.operation_generation,
        });
        self.dialog = Dialog::Rename;
    }
    fn rename_session_current(&self) -> bool {
        self.rename_session.as_ref().is_some_and(|session| {
            let target = match session.origin {
                MoveOrigin::Detail => {
                    self.photo_request == session.photo_request
                        && self.path.as_ref() == Some(&session.source)
                        && self.displayed_path.as_ref() == Some(&session.source)
                        && self
                            .photo
                            .as_ref()
                            .is_some_and(|photo| photo.source_identity == session.identity)
                }
                MoveOrigin::Grid { generation, index } => {
                    self.gallery.expanded
                        && self.gallery.selection == Some(index)
                        && self.gallery.contains_photo_target(
                            generation,
                            session.gallery_context,
                            index,
                            &session.source,
                        )
                }
                MoveOrigin::Strip { generation, index } => {
                    !self.gallery.expanded
                        && self.gallery.contains_photo_target(
                            generation,
                            session.gallery_context,
                            index,
                            &session.source,
                        )
                }
            };
            let foreign_decode = matches!(
                session.origin,
                MoveOrigin::Grid { .. } | MoveOrigin::Strip { .. }
            ) && self.photo_in_flight
                && self.path.as_ref() != Some(&session.source);
            self.dialog == Dialog::Rename
                && self.operation_generation == session.operation
                && target
                && self.move_pending.is_none()
                && self.rename_pending.is_none()
                && self.grid_rotation_pending.is_none()
                && !self.delete_pending
                && (!self.busy || foreign_decode)
                && (!self.photo_in_flight || foreign_decode)
        })
    }
    fn submit_rename(&mut self) {
        if !self.rename_session_current() || self.rename.trim().is_empty() {
            return;
        }
        let session = self.rename_session.as_ref().unwrap().clone();
        if !self.allowed(&session.source) {
            self.ctx.data_mut(|data| {
                data.insert_temp(
                    egui::Id::unique("rename-panel").with(("error", session.id)),
                    tr("the-photo-is-unavailable").to_owned(),
                )
            });
            return;
        }
        let name = self.rename.clone();
        let photo_request = self.photo_request;
        let origin_session = self.collection_session;
        let origin_root = self
            .view
            .as_ref()
            .map(|view| view.root.clone())
            .filter(|root| !root.as_os_str().is_empty());
        let origin_context = self.ui_collection;
        let origin_mixed = self.collection_active;
        let mut roots = self.deletion_roots();
        if let Some(root) = &origin_root
            && !roots.contains(root)
        {
            roots.push(root.clone());
        }
        let send = self.send.clone();
        let ctx = self.ctx.clone();
        let policy = self.policy.clone();
        self.rename_pending = Some(session.id);
        self.ctx.data_mut(|data| {
            let id = egui::Id::unique("rename-panel");
            data.remove::<String>(id.with(("error", session.id)));
            data.insert_temp(id.with(("started", session.id)), Instant::now());
        });
        self.busy = true;
        std::thread::spawn(move || {
            let result = crate::files::rename_photo_authorized_expected(
                &session.source,
                &name,
                &policy,
                &session.identity,
            )
            .map_err(|error| error.to_string());
            let _ = send.send(Event::PhotoRenamed {
                rename_id: session.id,
                operation: session.operation,
                photo_request,
                origin_session,
                origin_root,
                origin_context,
                origin_mixed,
                roots,
                source: session.source,
                result,
            });
            ctx.request_repaint();
        });
    }
    fn move_dialog(&mut self) {
        if self.busy || self.path.is_none() || self.path != self.displayed_path {
            self.photo_action_wait();
        } else if let (Some(source), Some(photo)) =
            (self.displayed_path.clone(), self.photo.as_ref())
        {
            self.open_move_for_target(source, photo.source_identity.clone(), MoveOrigin::Detail);
        }
    }
    fn open_move_for_target(
        &mut self,
        source: PathBuf,
        identity: crate::crop::SourceIdentity,
        origin: MoveOrigin,
    ) {
        let foreign_decode = matches!(origin, MoveOrigin::Grid { .. } | MoveOrigin::Strip { .. })
            && self.photo_in_flight
            && self.path.as_ref() != Some(&source);
        if self.move_pending.is_some()
            || self.move_undo_worker.is_some()
            || self.rename_pending.is_some()
            || self.grid_rotation_pending.is_some()
            || self.delete_pending
            || (self.busy && !foreign_decode)
            || (self.photo_in_flight && !foreign_decode)
        {
            return;
        }
        self.move_serial = self.move_serial.wrapping_add(1);
        self.move_target.clear();
        self.move_session = Some(MoveSession {
            id: self.move_serial,
            source,
            identity,
            photo_request: self.photo_request,
            operation: self.operation_generation,
            picker_pending: false,
            show_favorites: false,
            focus_recent: true,
            notice: None,
            origin,
            gallery_context: self.gallery.context,
            collision: None,
        });
        self.dialog = Dialog::Move;
    }
    // A changed maximized state is saved immediately. Position and size edits
    // are collected here and included in the final settings write.
    fn update_window_geometry(&mut self, ctx: &egui::Context) -> bool {
        if self.config.fullscreen || !self.config.remember_window_position {
            return false;
        }
        let (maximized, position, inner_rect) = ctx.input(|i| {
            let viewport = i.viewport();
            if viewport.fullscreen != Some(false) || viewport.minimized == Some(true) {
                return (None, None, None);
            }
            (
                viewport.maximized,
                viewport.outer_rect.zip(viewport.native_pixels_per_point),
                viewport.inner_rect,
            )
        });
        let Some(maximized) = maximized else {
            return false;
        };
        if !maximized {
            // egui points include interface zoom; the OS uses its own logical points.
            // Keep the last normal geometry while maximized or fullscreen.
            let zoom = ctx.zoom_factor();
            // Some compositors expose the drawable size but no global window coordinates.
            let size = inner_rect.unwrap_or_else(|| ctx.viewport_rect()).size() * zoom;
            if size.x.is_finite() && size.y.is_finite() && size.x > 0.0 && size.y > 0.0 {
                self.config.window_inner_size = Some([size.x, size.y]);
            }
            if let Some((rect, scale)) = position {
                let origin = rect.min * zoom;
                self.config.window_position = Some(crate::settings::WindowPosition {
                    logical: [origin.x, origin.y],
                    scale,
                });
            }
        }
        let changed = self.config.window_maximized != maximized;
        self.config.window_maximized = maximized;
        changed
    }

    fn set_fullscreen(&mut self, ctx: &egui::Context, fullscreen: bool) {
        self.config.fullscreen = fullscreen;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(fullscreen));
        self.save();
    }
    fn update_keyboard_pan(&mut self, ctx: &egui::Context) {
        use crate::shortcuts::{self, Action};
        if self.keyboard_pan.is_some()
            && ctx.input(|input| {
                input.pointer.any_pressed()
                    || input
                        .events
                        .iter()
                        .any(|event| matches!(event, egui::Event::MouseWheel { .. }))
            })
        {
            self.keyboard_pan = None;
        }
        let eligible = self.dialog == Dialog::None
            && !self.gallery.expanded
            && self.crop_session.is_none()
            && !egui::Popup::is_any_open(ctx)
            && !ctx.egui_wants_keyboard_input()
            && ctx.input(|i| i.focused)
            && self.texture.is_some()
            && self.photo.is_some()
            && self.path.is_some()
            && self.path == self.displayed_path;
        if !eligible {
            self.keyboard_pan = None;
            return;
        }
        let has_press = ctx.input(|input| {
            input.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::Key {
                        pressed: true,
                        repeat: false,
                        ..
                    }
                )
            })
        });
        let native_pending = shortcuts::native_pending(ctx);
        if self.keyboard_pan.is_none() && !has_press && !native_pending {
            return;
        }
        let events = if has_press {
            ctx.input(|i| i.events.clone())
        } else {
            Vec::new()
        };
        let mut pressed = Vec::new();
        let mut native_steps = Vec::new();
        if native_pending {
            for (action, direction) in [
                (Action::PanLeft, egui::vec2(-1.0, 0.0)),
                (Action::PanRight, egui::vec2(1.0, 0.0)),
                (Action::PanUp, egui::vec2(0.0, -1.0)),
                (Action::PanDown, egui::vec2(0.0, 1.0)),
            ] {
                let bindings = shortcuts::bindings(&self.config.shortcuts, &action);
                while let Some(binding) = shortcuts::take_native_matching(ctx, &bindings) {
                    native_steps.push(direction * if binding.shift { 64.0 } else { 8.0 });
                }
            }
        }
        for event in &events {
            let egui::Event::Key {
                key,
                modifiers,
                pressed: true,
                repeat: false,
                ..
            } = event
            else {
                continue;
            };
            for (action, direction) in [
                (Action::PanLeft, egui::vec2(-1.0, 0.0)),
                (Action::PanRight, egui::vec2(1.0, 0.0)),
                (Action::PanUp, egui::vec2(0.0, -1.0)),
                (Action::PanDown, egui::vec2(0.0, 1.0)),
            ] {
                if shortcuts::bindings(&self.config.shortcuts, &action)
                    .iter()
                    .any(|binding| shortcuts::binding_matches_event(binding, event))
                {
                    let fast = modifiers.shift;
                    pressed.push((
                        HeldPanKey {
                            key: *key,
                            modifiers: *modifiers,
                            direction,
                            speed: if fast { 1920.0 } else { 240.0 },
                        },
                        if fast { 64.0 } else { 8.0 },
                    ));
                    break;
                }
            }
        }
        if !pressed.is_empty() || !native_steps.is_empty() {
            self.smooth_zoom = None;
            self.interrupt_scale_animation(Instant::now());
            let consumed: Vec<_> = pressed
                .iter()
                .map(|(held, _)| (held.key, held.modifiers))
                .collect();
            ctx.input_mut(|input| input.events.retain(|event| {
                !matches!(event, egui::Event::Key { key, modifiers, pressed: true, .. } if consumed.contains(&(*key, *modifiers)))
            }));
            self.finish_transition();
            self.hide_cursor_for_detail();
            let now = ctx.input(|i| i.time);
            let path = self.path.clone().unwrap();
            let pan = self.pan;
            let state = self.keyboard_pan.get_or_insert_with(|| KeyboardPan {
                path,
                target: pan,
                velocity: Vec2::ZERO,
                last_time: now,
                held: Vec::new(),
                hold_time: 0.0,
            });
            if state.held.is_empty() && !pressed.is_empty() {
                state.hold_time = 0.0;
            }
            for step in native_steps {
                state.target += step;
            }
            for (key, step) in pressed {
                state.target += key.direction * step;
                state.held.retain(|old| old.key != key.key);
                state.held.push(key);
            }
        }
        let Some(state) = self.keyboard_pan.as_mut() else {
            return;
        };
        ctx.input_mut(|input| {
            input.events.retain(|event| {
            !matches!(event, egui::Event::Key { key, modifiers, pressed: true, repeat: true, .. }
                if state.held.iter().any(|held| held.key == *key && held.modifiers == *modifiers))
        })
        });
        if self.path.as_ref() != Some(&state.path) {
            self.keyboard_pan = None;
            return;
        }
        let (now, keys_down, modifiers) = ctx.input(|i| (i.time, i.keys_down.clone(), i.modifiers));
        let dt = ((now - state.last_time).max(0.0) as f32).min(0.05);
        state.last_time = now;
        let was_held = !state.held.is_empty();
        state
            .held
            .retain(|held| keys_down.contains(&held.key) && held.modifiers == modifiers);
        if was_held && state.held.is_empty() && state.hold_time >= 0.12 {
            let remaining = state.target - self.pan;
            let limit = state.velocity.length() * 0.08;
            if remaining.length() > limit {
                state.target = self.pan + remaining.normalized() * limit;
            }
            state.hold_time = 0.0;
        }
        let mut direction = Vec2::ZERO;
        let mut speed = 0.0_f32;
        for held in &state.held {
            direction += held.direction;
            speed = speed.max(held.speed);
        }
        if direction != Vec2::ZERO {
            state.target += direction.normalized() * speed * dt;
            state.hold_time += dt;
        }
        if self.config.reduce_motion {
            self.pan = state.target;
            state.velocity = Vec2::ZERO;
        } else {
            let omega = 18.0;
            let displacement = self.pan - state.target;
            let combined = state.velocity + displacement * omega;
            let decay = (-omega * dt).exp();
            self.pan = state.target + (displacement + combined * dt) * decay;
            state.velocity = (state.velocity - combined * (omega * dt)) * decay;
        }
        let settled = state.held.is_empty()
            && (self.pan - state.target).length_sq() < 0.0001
            && state.velocity.length_sq() < 0.0001;
        if settled {
            self.pan = state.target;
            self.keyboard_pan = None;
        } else {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }
    fn association_onboarding_visible(&self) -> bool {
        self.association_prompt_active
            && self.photo.is_none()
            && !self.gallery.expanded
            && empty_canvas_state(self.content_requested, self.busy, self.photo_in_flight)
                == EmptyCanvas::Welcome
    }
    fn complete_association_onboarding(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => {
                self.association_prompt_active = false;
                self.association_prompt_error = None;
                self.config.association_prompt_seen = true;
                self.save();
            }
            Err(error) => {
                self.association_prompt_error = Some(trf(
                    "could-not-open-settings",
                    &[("error", (error).to_string())],
                ));
            }
        }
    }
    fn keyboard(&mut self, ctx: &egui::Context) {
        use crate::shortcuts::{self, Action};
        shortcuts::publish(ctx, &self.config.shortcuts);
        if let Some(recovery) = self.settings_recovery {
            if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                if recovery == crate::settings::SettingsRecovery::Backup {
                    self.settings_recovery = None;
                } else {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            return;
        }
        if self.dialog == Dialog::Settings && panels::shortcut_reset_handles_keys(ctx) {
            return;
        }
        self.update_keyboard_pan(ctx);
        if panels::capture_shortcut_input(ctx, &self.config) {
            return;
        }
        // An open popup owns Escape and its other input until it has closed.
        if egui::Popup::is_any_open(ctx) {
            return;
        }
        if self.dialog == Dialog::ConfirmPermanentDelete {
            if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
                || shortcuts::consume(ctx, &self.config.shortcuts, Action::Close, false)
            {
                self.finish_delete_confirmation(false);
            }
            return;
        }
        if self.dialog.is_unlock() {
            if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
                || (!ctx.text_edit_focused()
                    && shortcuts::consume(ctx, &self.config.shortcuts, Action::Close, false))
            {
                self.dismiss_unlock_dialog();
            }
            return;
        }
        // Every dialog closes before the viewer, even while an input has focus.
        if self.dialog != Dialog::None
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            if self.dialog == Dialog::Move {
                if !self.cancel_move_collision() {
                    self.close_move_panel();
                }
                return;
            }
            if matches!(self.dialog, Dialog::PhotoInfo | Dialog::Formats) {
                self.close_photo_info();
            } else if self.dialog == Dialog::Browse {
                self.close_browse();
            } else {
                if self.dialog == Dialog::Settings {
                    self.reset_privacy_form();
                }
                self.dialog = Dialog::None;
                self.move_session = None;
                self.rename_session = None;
            }
            return;
        }
        if self.dialog == Dialog::Move && self.collision_zoom_keys(ctx) {
            return;
        }
        if panels::route_panel_keys(ctx, self.dialog) {
            return;
        }
        if self.dialog == Dialog::Move
            && crate::keyboard_navigation::route(ctx, crate::keyboard_navigation::MOVE)
        {
            self.ui_keyboard_focus = true;
            return;
        }
        if matches!(self.dialog, Dialog::None | Dialog::PhotoInfo)
            && self.crop_session.is_none()
            && !egui::Popup::is_any_open(ctx)
        {
            self.gallery.handle_tree_keys(ctx);
            self.gallery.route_tree_spatial_exit(ctx);
            if self
                .gallery
                .route_region_cycle(ctx, chrome::header_has_focus(ctx))
            {
                self.ui_keyboard_focus = true;
                return;
            }
            if self
                .gallery
                .route_region_tab(ctx, chrome::header_has_focus(ctx))
            {
                return;
            }
            if self.gallery.route_header_keys(ctx) {
                return;
            }
        }
        // The overwrite confirmation owns keyboard input until it is dismissed.
        if let Some(state) = self
            .crop_session
            .as_mut()
            .and_then(|session| session.state.as_mut())
            && state.confirmation_open()
        {
            if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
                || shortcuts::consume(ctx, &self.config.shortcuts, Action::Close, false)
            {
                state.dismiss_confirmation();
            }
            return;
        }
        // Escape cancels cropping even if a crop control has text focus.
        if self.dialog == Dialog::None
            && self.crop_session.is_some()
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.cancel_crop(true);
            return;
        }
        // The drawer handles only vertical navigation in its single-line fields.
        if self.dialog == Dialog::None
            && self.crop_session.is_some()
            && crate::keyboard_navigation::route(ctx, crate::keyboard_navigation::CROP)
        {
            self.ui_keyboard_focus = true;
            return;
        }
        if matches!(self.dialog, Dialog::None | Dialog::PhotoInfo)
            && self.crop_session.is_none()
            && !self.gallery.expanded
        {
            if crate::keyboard_navigation::pane_ids(ctx, crate::keyboard_navigation::PHOTO, 0)
                .is_empty()
                && ctx.input(|input| input.key_pressed(egui::Key::F6))
                && crate::keyboard_navigation::take_pane_cycle(ctx).is_some()
            {
                self.focus_controls_from_keyboard(ctx);
                return;
            }
            if crate::keyboard_navigation::route(ctx, crate::keyboard_navigation::PHOTO) {
                self.ui_keyboard_focus = true;
                return;
            }
            if crate::keyboard_navigation::take_pane_cycle(ctx).is_some() {
                self.focus_controls_from_keyboard(ctx);
                return;
            }
        }
        // Text entry still owns typing (including Backspace) before global actions.
        if ctx.text_edit_focused() {
            return;
        }
        macro_rules! key {
            ($action:ident) => {
                shortcuts::consume(ctx, &self.config.shortcuts, Action::$action, false)
            };
        }
        macro_rules! repeated {
            ($action:ident) => {
                shortcuts::consume(ctx, &self.config.shortcuts, Action::$action, true)
            };
        }
        if matches!(
            self.dialog,
            Dialog::None | Dialog::Slideshow | Dialog::PhotoInfo
        ) && !self.gallery.expanded
            && self.crop_session.is_none()
        {
            while repeated!(PlaybackFaster) {
                self.adjust_playback_interval(-0.5);
            }
            while repeated!(PlaybackSlower) {
                self.adjust_playback_interval(0.5);
            }
        }
        if self.config.privacy.pin_hash.is_some() && key!(Lock) {
            self.lock();
            return;
        }
        if key!(Fullscreen) {
            self.set_fullscreen(ctx, !self.config.fullscreen);
        }
        if key!(Close) {
            if self.dialog == Dialog::Move {
                if !self.cancel_move_collision() {
                    self.close_move_panel();
                }
            } else if self.dialog != Dialog::None {
                if self.dialog == Dialog::Settings {
                    self.reset_privacy_form();
                }
                self.dialog = Dialog::None;
                self.move_session = None;
                self.rename_session = None;
                self.pin.clear();
                ctx.data_mut(|data| data.remove::<String>(egui::Id::unique("unlock-dialog-error")));
            } else if self.crop_session.is_some() {
                self.cancel_crop(true);
            } else {
                self.save();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        }
        if self.crop_session.is_some() {
            if key!(Crop) {
                self.cancel_crop(true);
            } else {
                self.crop_keyboard(ctx);
            }
            return;
        }
        if key!(OpenFolder) {
            self.pick(true, false);
            return;
        }
        if key!(OpenImage) {
            self.pick(false, false);
            return;
        }
        if key!(Settings) {
            self.dialog = Dialog::Settings;
            return;
        }
        if key!(PhotoInfo) && matches!(self.dialog, Dialog::None | Dialog::PhotoInfo) {
            if self.dialog == Dialog::PhotoInfo {
                self.close_photo_info();
            } else {
                self.dialog = Dialog::PhotoInfo;
            }
            return;
        }
        if key!(Help) {
            self.dialog = Dialog::Help;
            return;
        }
        if self.dialog == Dialog::None
            && self.ui_collection == crate::gallery::Context::Folder
            && key!(FolderPanel)
        {
            let was_expanded = self.gallery.expanded;
            self.overlay = true;
            self.gallery.toggle_folder_tree(ctx, &self.policy);
            if !was_expanded && self.gallery.expanded {
                self.gallery_expand();
            }
            if self.gallery.has_open_folder_tree() {
                self.gallery.request_tree_focus(ctx);
            }
            return;
        }
        // Gallery switches modes even if a header control owns keyboard focus.
        if matches!(
            self.dialog,
            Dialog::None | Dialog::Slideshow | Dialog::PhotoInfo
        ) && key!(Gallery)
        {
            if self.gallery.expanded {
                self.cancel_grid_selection();
                self.gallery.expanded = false;
            } else {
                self.gallery_expand();
            }
            return;
        }
        // Backspace is a detail-only fallback; explicit bindings own that key.
        // Activate (Enter by default) acts on the photo only when no widget has focus.
        if matches!(self.dialog, Dialog::None | Dialog::PhotoInfo)
            && !self.gallery.expanded
            && (self.path.is_some() || self.private_canvas == PrivateCanvas::Hidden)
            && ((!shortcuts::explicitly_claims(&self.config.shortcuts, "Backspace")
                && ctx.input_mut(|input| {
                    input.consume_key(egui::Modifiers::NONE, egui::Key::Backspace)
                }))
                || (ctx.memory(|memory| memory.focused().is_none()) && key!(Activate)))
        {
            self.gallery_expand();
            return;
        }
        if self.gallery.expanded
            && matches!(self.dialog, Dialog::None | Dialog::PhotoInfo)
            && !panels::has_focus(ctx, self.dialog)
        {
            if key!(GalleryNames) {
                self.gallery.restore_show_names(!self.gallery.show_names());
                return;
            }
            if self.gallery.context == crate::gallery::Context::Folder && key!(GalleryRecursive) {
                self.set_gallery_recursive(!self.config.folder_recursive);
                return;
            }
        }
        if self.gallery.has_tree_focus(ctx) {
            return;
        }
        // In the active-folder grid the parent shortcut opens the parent as the
        // new active folder. The drawer owns the same shortcut while it has focus.
        if self.dialog == Dialog::None
            && self.ui_collection == crate::gallery::Context::Folder
            && self.gallery.expanded
            && !ctx.text_edit_focused()
            && (self.gallery.has_item_focus() || self.private_canvas == PrivateCanvas::Hidden)
            && key!(ParentFolder)
        {
            if let Some(parent) = self
                .gallery
                .folder_root()
                .and_then(|root| {
                    root.parent()
                        .filter(|p| !p.as_os_str().is_empty())
                        .map(Path::to_path_buf)
                })
                .filter(|parent| self.allowed(parent))
            {
                self.open_folder_from_tree(parent, false);
            }
            return;
        }
        if !matches!(
            self.dialog,
            Dialog::None | Dialog::Slideshow | Dialog::PhotoInfo
        ) || ctx.text_edit_focused()
            || (self.ui_keyboard_focus
                || chrome::header_has_focus(ctx)
                || panels::has_focus(ctx, self.dialog))
                && ctx.egui_wants_keyboard_input()
                && !(self.gallery.expanded && self.gallery.owns_grid_input(ctx))
        {
            return;
        }
        if key!(SlideshowSettings) {
            self.dialog = Dialog::Slideshow;
            return;
        }
        if key!(UndoDelete)
            && let Some(notice) = self.latest_undo_notice(Instant::now())
        {
            self.request_undo(notice);
        }
        if self.gallery.expanded {
            while repeated!(ZoomIn) {
                self.gallery.zoom_grid(1.2);
            }
            while repeated!(ZoomOut) {
                self.gallery.zoom_grid(1.0 / 1.2);
            }
            let previous = self.gallery.selection;
            let selected = self.gallery.key_with_shortcuts(ctx, &self.config.shortcuts);
            if let (Some(previous), Some(current)) = (previous, self.gallery.selection)
                && current != previous
            {
                self.navigation_direction = if current < previous { -1 } else { 1 };
            }
            if let Some(item) = selected {
                self.request_gallery_select(item);
            }
            return;
        }
        if key!(Copy) {
            self.copy_photo();
        }
        if key!(Crop) {
            self.begin_crop();
            return;
        }
        if key!(Delete) {
            self.delete_photo();
        }
        if repeated!(Next)
            || ctx.input_mut(|input| {
                input.consume_key(egui::Modifiers::NONE, egui::Key::BrowserForward)
            })
        {
            self.navigate(1);
            self.hide_cursor_for_detail();
        }
        if repeated!(Previous)
            || ctx
                .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::BrowserBack))
        {
            self.navigate(-1);
            self.hide_cursor_for_detail();
        }
        if key!(First) {
            self.command(Command::Jump(0));
            self.hide_cursor_for_detail();
        }
        if key!(Last) {
            self.command(Command::Jump(u64::MAX));
            self.hide_cursor_for_detail();
        }
        if key!(Overlay) {
            self.set_pinned_controls(!self.overlay);
            if self.overlay {
                self.acknowledge_controls_hint();
            }
        }
        if key!(Favorite) {
            self.star();
        }
        if key!(RotateClockwise) {
            self.rotate(true);
        }
        if key!(RotateCounterclockwise) {
            self.rotate(false);
        }
        if key!(Rename) {
            self.rename_dialog();
        }
        if key!(Move) {
            self.move_dialog();
        }
        if key!(TogglePlayback) {
            self.user_set_playing(!self.playing);
        }
        let mut zoom_steps = Vec::new();
        while repeated!(ZoomIn) {
            zoom_steps.push(1.2);
        }
        while repeated!(ZoomOut) {
            zoom_steps.push(1.0 / 1.2);
        }
        if !zoom_steps.is_empty()
            && self.dialog == Dialog::None
            && self.texture.is_some()
            && self.photo.is_some()
        {
            for step in zoom_steps {
                self.adjust_detail_zoom(step, ctx.pixels_per_point());
            }
            self.finish_transition();
            self.fit = false;
        }
        if key!(Fit) {
            self.begin_scale_animation();
            self.keyboard_pan = None;
            self.finish_transition();
            self.fit = true;
            self.fit_between_visible_panels = false;
            self.pan = Vec2::ZERO;
        }
        if key!(ActualSize) {
            self.begin_scale_animation();
            self.keyboard_pan = None;
            self.finish_transition();
            self.fit = false;
            self.zoom = 1.0;
            self.pan = Vec2::ZERO;
        }
        if key!(CycleImageScale) {
            self.cycle_image_scale();
        }
    }
    fn tick_animation(&mut self) {
        let now = Instant::now();
        let mut ended = false;
        if let Some(stream) = &self.animation {
            for _ in 0..4 {
                if now < self.animation_due {
                    break;
                }
                match stream.rx.try_recv() {
                    Ok(frame) => {
                        if let Some(texture) = &mut self.texture {
                            self.displayed_pixels = Some(frame.pixels.clone());
                            texture.set(frame.pixels, egui::TextureOptions::LINEAR);
                        }
                        self.animation_due += frame.delay;
                        self.animation_count += 1;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        ended = true;
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                }
            }
            self.ctx.request_repaint_after(
                self.animation_due
                    .saturating_duration_since(now)
                    .max(Duration::from_millis(2)),
            );
        }
        if ended {
            self.animation = None;
        }
        if self.animation_count > 0
            && let Some(path) = std::env::var_os("LUMENVIEW_ANIMATION_METRICS")
        {
            let _=std::fs::write(path,serde_json::json!({"frames":self.animation_count,"running":self.animation.is_some()}).to_string());
        }
    }
    fn cancel_unlock(&mut self) {
        if !self.unlocked {
            self.privacy_session.revoke();
        }
        let photo = self.pending_private_open.take();
        let folder = self.pending_private_folder.take();
        if photo.is_some() || folder.is_some() {
            self.clear();
        }
        self.operation_generation = self.operation_generation.wrapping_add(1);
        self.busy = false;
    }
    fn dismiss_unlock_dialog(&mut self) {
        // Only a launch that was waiting for a specific private photo has
        // nowhere to return. Replacing a pending file is not a dismissal.
        let content_unlock = self.dialog == Dialog::Unlock
            && (self.pending_private_open.is_some() || self.pending_private_folder.is_some());
        let close_viewer = std::mem::take(&mut self.close_on_startup_unlock_cancel)
            && content_unlock
            && self.pending_private_open.is_some();
        self.cancel_unlock();
        self.finish_unlock_dialog();
        if close_viewer {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if content_unlock {
            self.private_canvas = PrivateCanvas::Hidden;
        }
    }

    fn finish_unlock_dialog(&mut self) {
        self.dialog = if self.dialog == Dialog::UnlockSettings {
            Dialog::Settings
        } else {
            Dialog::None
        };
        self.system_unlock = SystemUnlock::Ready;
        self.pin.clear();
        self.ctx
            .data_mut(|data| data.remove::<String>(egui::Id::unique("unlock-dialog-error")));
    }

    fn complete_unlock(&mut self) {
        self.privacy_session.authenticated(&self.config.privacy);
        self.unlocked = true;
        self.private_canvas = PrivateCanvas::None;
        *self.policy.write().unwrap() = privacy::snapshot(&self.config.privacy, true);
        self.finish_unlock_dialog();
        self.attempts = 0;
        self.retry_at = Instant::now();
        self.status = tr("protected-folders-unlocked").into();
        if self.gallery.expanded && self.gallery.context == crate::gallery::Context::Slideshow {
            self.gallery_reset(crate::gallery::Context::Slideshow);
            self.refresh_source_progress();
        }
        self.resume_private_open();
    }

    fn resume_private_open(&mut self) {
        if let Some(folder) = self.pending_private_folder.take() {
            self.open_folder_from_tree(folder.path, folder.keep_tree_focus);
        } else if let Some(path) = self.pending_private_open.take() {
            self.open(path);
        }
    }

    fn can_use_system_unlock(&self) -> bool {
        let enabled = (cfg!(windows) && self.hwnd != 0 && self.config.privacy.use_windows_hello)
            || (cfg!(target_os = "macos") && self.config.privacy.use_touch_id);
        enabled && !self.unlocked && self.config.privacy.pin_hash.is_some()
    }

    fn prepare_system_unlock(&mut self) -> Option<u64> {
        if !self.dialog.is_unlock()
            || !self.can_use_system_unlock()
            || self.privacy_session.restoring()
            || matches!(self.system_unlock, SystemUnlock::Pending(_))
        {
            return None;
        }
        let token = self.operation_generation;
        self.system_unlock = SystemUnlock::Pending(token);
        Some(token)
    }

    fn start_system_unlock(&mut self) {
        let Some(token) = self.prepare_system_unlock() else {
            return;
        };
        let send = self.send.clone();
        let ctx = self.ctx.clone();
        #[cfg(windows)]
        let hwnd = self.hwnd;
        #[cfg(target_os = "macos")]
        let reason = tr("touch-id-unlock-reason");
        std::thread::spawn(move || {
            #[cfg(windows)]
            let verified = match privacy::hello_verify(hwnd) {
                Ok(verified) => verified,
                Err(error) => {
                    crate::support_log::record(crate::support_log::Level::Warn, "Privacy", || {
                        format!("Windows Hello request failed: {error:#}")
                    });
                    false
                }
            };
            #[cfg(target_os = "macos")]
            let verified = privacy::touch_id_verify(reason);
            #[cfg(not(any(windows, target_os = "macos")))]
            let verified = false;
            let _ = send.send(Event::SystemUnlockFinished(token, verified));
            ctx.request_repaint();
        });
    }

    #[cfg(windows)]
    fn system_unlock_owner_visible(&self) -> bool {
        use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::IsWindowVisible};
        // Eframe shows the owner only after presenting its first frame.
        unsafe { IsWindowVisible(HWND(self.hwnd as *mut _)) }.as_bool()
    }

    #[cfg(target_os = "macos")]
    fn system_unlock_owner_visible(&self) -> bool {
        self.ui_frames > 1
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    fn system_unlock_owner_visible(&self) -> bool {
        false
    }

    fn finish_system_unlock(&mut self, token: u64, verified: bool) {
        // An old system prompt cannot unlock a newer request after cancellation
        // or after another window changed the rules for this profile.
        if self.system_unlock != SystemUnlock::Pending(token)
            || token != self.operation_generation
            || !self.dialog.is_unlock()
        {
            return;
        }
        if verified && self.can_use_system_unlock() {
            self.complete_unlock();
        } else {
            // The system verifier manages its own retries. Cancel or failure
            // leaves the pending photo and the separate app PIN limit intact.
            self.system_unlock = SystemUnlock::PinFallback;
        }
    }

    fn unlock(&mut self) {
        if self.busy
            || matches!(self.system_unlock, SystemUnlock::Pending(_))
            || Instant::now() < self.retry_at
        {
            return;
        }
        self.busy = true;
        self.ctx
            .data_mut(|data| data.remove::<String>(egui::Id::unique("unlock-dialog-error")));
        let pin = std::mem::take(&mut self.pin);
        let cfg = self.config.privacy.clone();
        let send = self.send.clone();
        let ctx = self.ctx.clone();
        let token = self.operation_generation;
        std::thread::spawn(move || {
            let _ = send.send(Event::Unlocked(token, privacy::verify_pin(&cfg, &pin)));
            ctx.request_repaint();
        });
    }
}
const MIN_VIEWER_SIZE: egui::Vec2 = egui::vec2(760.0, 520.0);

fn startup_window_size(config: &Settings) -> Option<egui::Vec2> {
    let [width, height] = config
        .window_inner_size
        .filter(|_| config.remember_window_position)?;
    (width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0)
        .then(|| egui::vec2(width, height).max(MIN_VIEWER_SIZE))
}

fn startup_window_position(config: &Settings) -> Option<egui::Pos2> {
    let saved = config
        .window_position
        .filter(|_| config.remember_window_position)?;
    let [x, y] = saved.logical;
    if !x.is_finite() || !y.is_finite() || !saved.scale.is_finite() || saved.scale <= 0.0 {
        return None;
    }
    #[cfg(windows)]
    {
        use windows::Win32::{
            Foundation::POINT,
            Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromPoint},
        };
        // Restore only if the saved title bar is still on a connected screen.
        let title = POINT {
            x: ((x + 120.0) * saved.scale).round() as i32,
            y: ((y + 16.0) * saved.scale).round() as i32,
        };
        if unsafe { MonitorFromPoint(title, MONITOR_DEFAULTTONULL) }.is_invalid() {
            return None;
        }
    }
    Some(egui::pos2(x, y))
}

impl eframe::App for Viewer {
    #[cfg(target_os = "macos")]
    fn on_exit(&mut self) {
        // AppKit Quit can terminate the process without returning from run_native.
        self.shutdown();
        self.privacy_session.finish();
        self.view_stats.finish();
        crate::startup_profile::finish();
        crate::support_log::finish();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        #[cfg(feature = "motion-benchmark")]
        let probe_clock = self
            .motion_probe
            .as_ref()
            .map(|_| crate::motion_probe::clock());
        if self.ui_frames == 0 {
            crate::startup_profile::mark("first_ui_begin");
        }
        let _frame_span = (self.ui_frames < 16 || !self.restore_marked)
            .then(|| crate::startup_profile::span_request("ui_frame", self.ui_frames));
        self.ui_frames = self.ui_frames.saturating_add(1);
        let ctx = ui.ctx().clone();
        self.update_cursor_visibility(&ctx);
        if self.update_window_geometry(&ctx) {
            self.save();
        }
        self.tick_private_session();
        self.drain();
        self.poll_updates(&ctx);
        #[cfg(target_os = "macos")]
        if !self.busy
            && self.settings_recovery.is_none()
            && self.dialog == Dialog::None
            && self.crop_session.is_none()
            && let Some(path) = crate::macos_open_files::take()
        {
            self.open(path);
        }
        if let Some((_, phase)) = &self.delete_timing {
            let departed = match phase {
                DeletePhase::Staging(_) => None,
                DeletePhase::Selecting(id) if *id != self.generation => {
                    Some("selection_superseded")
                }
                DeletePhase::Loading(id) if *id != self.photo_request => Some("media_superseded"),
                DeletePhase::Drawing(path) if self.displayed_path.as_ref() != Some(path) => {
                    Some("paint_superseded")
                }
                DeletePhase::Drawing(_) if self.gallery.expanded => {
                    Some("detail_hidden_by_gallery")
                }
                _ => None,
            };
            if let Some(reason) = departed {
                self.end_delete_timing(reason);
            }
        }
        self.tick_rotation();
        if self.gallery_open_pending && self.gallery.expanded && !self.busy && !self.gallery_dirty {
            self.gallery_expand();
        }
        while let Ok((generation, source, locked)) = self.library.gallery_folder_rx.try_recv() {
            if !self.gallery_open_pending
                && generation == self.gallery.generation
                && self.gallery.context == crate::gallery::Context::Folder
            {
                self.gallery.set_folder_snapshot(source, locked);
            }
        }
        // Background cache work begins only after the first photograph and its
        // opening transition are ready. It never registers hidden controls.
        let prewarm_strip = self.photo.is_some()
            && !self.photo_in_flight
            && self.transition.is_none()
            && self.crop_session.is_none()
            && !self.busy
            && !self.gallery_dirty;
        if (self.strip_controls_visible() || prewarm_strip || self.gallery_open_pending)
            && self.gallery.sync_policy(&self.policy)
        {
            self.grid_seed = None;
            if !self.gallery_open_pending {
                let context = if self.gallery.context == crate::gallery::Context::Playback {
                    crate::gallery::Context::Folder
                } else {
                    self.gallery.context
                };
                self.gallery_reset(context);
            }
        }
        if !self.gallery_open_pending
            && (self.strip_controls_visible() || prewarm_strip)
            && self.gallery_current != self.path
            && !(self.path.is_none() && self.busy)
        {
            self.grid_seed = None;
            let changed_folder = self.gallery_current.as_ref().and_then(|p| p.parent())
                != self.path.as_ref().and_then(|p| p.parent());
            // Moving between descendants keeps the same recursive source and
            // absolute indexes. Resetting it here would animate from offset zero.
            let same_recursive_root = self.config.folder_recursive
                && self.view.as_ref().is_some_and(|view| {
                    !view.catalog
                        && !view.mixed
                        && self
                            .gallery
                            .folder_root()
                            .as_ref()
                            .is_some_and(|root| same_folder(root, &view.root))
                        && self
                            .path
                            .as_ref()
                            .is_some_and(|path| path.starts_with(&view.root))
                });
            self.gallery_current = self.path.clone();
            if self.gallery.is_playback_grid() {
                // A different current photo invalidates the planner version and all old offsets.
                self.gallery_reset(crate::gallery::Context::Folder);
            } else if self.collection_active && !self.gallery.expanded {
                // Playback source is refreshed from the library actor below; preserve textures.
            } else if ((changed_folder && !same_recursive_root) || self.gallery.source.is_none())
                && self.gallery.context == crate::gallery::Context::Folder
            {
                self.gallery_reset(self.gallery.context);
            } else {
                self.gallery.set_current(self.path.as_ref());
            }
        }
        let playback_active = playback_preview_needed(
            self.strip_controls_visible()
                || (self.photo.is_some()
                    && !self.photo_in_flight
                    && self.transition.is_none()
                    && self.crop_session.is_none()),
            self.gallery.expanded,
            self.collection_active,
            self.view.as_ref().is_some_and(|v| v.catalog),
            self.view.as_ref().is_some_and(|v| v.mixed),
            self.gallery.context,
            self.gallery.is_playback_grid(),
        );
        if playback_active
            && !self.gallery_dirty
            && !self.busy
            && let (Some(path), Some(view)) = (&self.path, &self.view)
        {
            let radius = playback_preview_radius(ctx.content_rect().width());
            let key = (
                self.generation,
                path.clone(),
                view.root.clone(),
                view.position,
                radius,
            );
            if self.playback_request.as_ref() != Some(&key) {
                self.playback_request = Some(key);
                self.playback_request_id = self.playback_request_id.wrapping_add(1);
                self.gallery.begin_playback();
                let _ = self.library.tx.send((
                    self.playback_request_id,
                    Command::PlaybackPreview {
                        before: radius,
                        after: radius,
                    },
                ));
            }
        }
        while let Ok(reply) = self.library.playback_preview_rx.try_recv() {
            let current = self.view.as_ref().and_then(|v| {
                self.path.as_ref().map(|p| {
                    (
                        self.generation,
                        p.clone(),
                        v.root.clone(),
                        v.position,
                        playback_preview_radius(ctx.content_rect().width()),
                    )
                })
            });
            if playback_active
                && !self.gallery_dirty
                && !self.busy
                && reply.id == self.playback_request_id
                && reply.generation == self.library.preview_generation.load(Ordering::Acquire)
                && reply.policy.as_ref().is_some_and(|expected| {
                    self.policy
                        .read()
                        .is_ok_and(|current| privacy::same_policy(expected, &current))
                })
                && current.as_ref() == self.playback_request.as_ref()
            {
                // Keep the existing window until the new one is complete. Small
                // progressive prefixes would clamp the scroll offset on every step.
                if !accept_playback_preview(&self.gallery, reply.complete) {
                    continue;
                }
                match reply.result {
                    Ok(snapshot) => {
                        // The planner's actual weighted order, without advancing
                        // any source cursor. The decoder checks every hint again.
                        let neighbors = [1, -1]
                            .into_iter()
                            .filter_map(|offset| {
                                snapshot.photos.iter().find(|p| p.offset == offset)
                            })
                            .map(|p| p.path.clone())
                            .collect();
                        let _ = self.media.tx.send(media::Command::Prefetch(neighbors));
                        apply_playback_preview(
                            &mut self.gallery,
                            &mut self.grid_seed,
                            snapshot,
                            reply.version,
                        );
                    }
                    Err(error) => self.status = error,
                }
            } else if self
                .playback_request
                .as_ref()
                .is_some_and(|_| self.playback_request_id == reply.id)
            {
                self.playback_request = None;
            }
        }
        if !self.gallery_open_pending
            && !playback_active
            && self.gallery.is_playback()
            && !self.gallery.is_playback_grid()
        {
            self.playback_request = None;
            self.gallery_reset(self.gallery.context);
        }
        if prewarm_strip && !self.strip_controls_visible() && !self.gallery.expanded {
            self.gallery.prewarm_strip(
                &ctx,
                &self.policy,
                self.path.clone(),
                ctx.content_rect().width(),
            );
        }
        while let Ok(reply) = self.library.playback_grid_rx.try_recv() {
            // The serial identifies the request even if playback moves to a new anchor.
            if self.grid_inflight != Some(reply.id) {
                continue;
            }
            self.grid_inflight = None;
            if reply.origin != self.gallery.virtual_origin() {
                continue;
            }
            if self.gallery.is_playback_grid() && self.gallery.expanded {
                if self.busy {
                    // A reply arriving during a library command must not leave
                    // the grid waiting forever for that already finished request.
                    self.grid_continue = Some(reply.start);
                } else if self.gallery.playback_version() != Some(reply.version) {
                    self.gallery_reset(crate::gallery::Context::Playback);
                    ctx.request_repaint();
                } else if let Some(error) = reply.error {
                    self.grid_click = None;
                    self.grid_verifying = false;
                    self.gallery.grid_error(error);
                } else {
                    let terminal = !reply.pending || reply.truncated || reply.complete;
                    let verified_pick = if self.grid_verifying && terminal {
                        self.grid_click.take().filter(|item| {
                            item.playback.as_ref().is_some_and(|pick| {
                                reply.items.iter().any(|photo| photo == &pick.target)
                            })
                        })
                    } else {
                        None
                    };
                    let verification_failed =
                        self.grid_verifying && terminal && verified_pick.is_none();
                    if terminal {
                        self.grid_verifying = false;
                    }
                    let continuation = (reply.pending && !reply.truncated).then_some(reply.start);
                    self.gallery.accept_grid_page(reply);
                    if let Some(start) = continuation {
                        self.grid_continue = Some(start);
                        ctx.request_repaint();
                    } else if verification_failed {
                        self.status = tr("the-selection-changed-or-could-not-be-verified").into();
                    } else if let Some(item) = verified_pick {
                        self.gallery_open_queued = Some(item);
                    }
                }
            }
        }
        let visible = _frame
            .winit_window()
            .and_then(|window| window.is_visible())
            .unwrap_or(true);
        if self.ui_frames < 32 {
            crate::startup_profile::value("native_window_visible", f64::from(visible));
        }
        self.tick_transition(ctx.cumulative_frame_nr(), Instant::now(), visible);
        #[cfg(feature = "motion-benchmark")]
        let probe_frame =
            {
                if self.motion_probe.is_some()
                    && self.motion_alternate.is_none()
                    && let Some(pixels) = &self.displayed_pixels
                {
                    let mut alternate = (**pixels).clone();
                    for pixel in &mut alternate.pixels {
                        *pixel = Color32::from_rgba_unmultiplied(
                            255 - pixel.r(),
                            255 - pixel.g(),
                            255 - pixel.b(),
                            pixel.a(),
                        );
                    }
                    self.motion_alternate = Some(ctx.load_texture(
                        "motion-benchmark-alternate",
                        alternate,
                        egui::TextureOptions::LINEAR,
                    ));
                }
                let probe_frame = self.motion_probe.as_mut().zip(probe_clock).and_then(
                    |(p, (now, unix_us, qpc))| {
                        p.begin(
                            self.texture.is_some()
                                && self.photo.is_some()
                                && self.motion_alternate.is_some()
                                && !self.busy,
                            now,
                            unix_us,
                            qpc,
                        )
                    },
                );
                self.motion_workload =
                    probe_frame.map(|(_, elapsed, _, _, _)| crate::motion_probe::workload(elapsed));
                if self.motion_probe.as_ref().is_some_and(|p| p.active()) {
                    ctx.request_repaint();
                }
                probe_frame
            };
        if self.dialog != Dialog::Slideshow {
            if self.progress_dialog_open {
                self.source_progress_token = self.source_progress_token.wrapping_add(1);
            }
            self.progress_dialog_open = false;
        }
        self.resolve_source_orders();
        let media_foreground = self.media_keys.update_activation();
        let mut native_shortcuts = self.media_keys.take_native_shortcuts();
        if !media_foreground {
            native_shortcuts.clear();
        }
        crate::shortcuts::publish_native(&ctx, native_shortcuts);
        let recovery_open = self.settings_recovery.is_some();
        let shortcut_reset_open =
            self.dialog == Dialog::Settings && panels::shortcut_reset_pending(&ctx);
        self.keyboard(&ctx);
        while let Some(command) = self.media_keys.poll() {
            if !recovery_open && !shortcut_reset_open {
                self.handle_media_command(command, media_foreground);
            }
        }
        self.tick_animation();
        self.theme.update(
            &ctx,
            &self.config,
            self.transition.is_none()
                && (self.any_controls_visible()
                    || self.gallery.expanded
                    || !self.config.fullscreen
                    || self.path.is_none()
                    || self.dialog != Dialog::None),
        );
        let delta = (self.config.ui_zoom - self.ui_zoom) * 0.22;
        if delta.abs() > 0.001 {
            self.ui_zoom += delta;
            ctx.set_zoom_factor(self.ui_zoom);
            ctx.request_repaint();
        }
        // Lock invalidates the request generation and clears the texture synchronously.
        // Recheck paths when a result arrives, rather than issuing SMB metadata I/O each frame.
        let dropped = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_owned())
                .collect::<Vec<_>>()
        });
        if !dropped.is_empty() && !recovery_open && !shortcut_reset_open {
            let id = ctx.data_mut(|data| {
                let key = egui::Id::unique("drop-generation");
                let id = data.get_temp::<u64>(key).unwrap_or(0).wrapping_add(1);
                data.insert_temp(key, id);
                id
            });
            if self.dialog == Dialog::None && self.crop_session.is_none() {
                let send = self.send.clone();
                let repaint = ctx.clone();
                let generation = self.generation;
                let operation = self.operation_generation;
                let collection = self.collection_session;
                let crop_serial = self.crop_serial;
                std::thread::spawn(move || {
                    let path = first_usable_drop(dropped);
                    let _ = send.send(Event::DroppedPaths(
                        id,
                        generation,
                        operation,
                        collection,
                        crop_serial,
                        path,
                    ));
                    repaint.request_repaint();
                });
            } else {
                let message = tr("finish-or-close-the-current-dialog-or-crop");
                self.status = message.into();
                if let Some(crop) = self.crop_session.as_mut() {
                    crop.message = Some(message.into());
                }
            }
        }
        let canvas_rect = ui.max_rect();
        self.update_hover_panels(&ctx, canvas_rect);
        self.gallery.set_cache_preferences(
            self.config.thumbnail_cache_auto,
            self.config.thumbnail_cache_mib,
        );
        self.gallery
            .maintain_cache(&ctx, self.strip_controls_visible());
        let rect = if self.config.fullscreen {
            canvas_rect
        } else {
            egui::Rect::from_min_max(
                canvas_rect.min + egui::vec2(0.0, self.window_header_height(&ctx)),
                canvas_rect.max,
            )
        };
        let photo_viewport = if self.crop_session.is_some() {
            let control_height = ui.text_style_height(&egui::TextStyle::Button)
                + 2.0 * ui.spacing().button_padding.y;
            let panel_height =
                chrome::HEADER.max(control_height.max(ui.spacing().interact_size.y) + 12.0);
            let top = (if self.uses_floating_header() {
                12.0 + panel_height + 16.0
            } else {
                16.0
            })
            .min((rect.height() - 40.0).max(0.0));
            egui::Rect::from_min_max(
                rect.min + egui::vec2(16.0, top),
                rect.max - egui::vec2(16.0, 24.0),
            )
        } else {
            rect
        };
        self.photo_viewport = photo_viewport;
        let dock_height = ui.spacing().interact_size.y.max(
            ui.text_style_height(&egui::TextStyle::Button) + 2.0 * ui.spacing().button_padding.y,
        ) + 12.0;
        self.fit_viewport = self.fit_area_for_visible_panels(rect, dock_height);
        if let Some(animation) = &self.scale_animation {
            if self.config.reduce_motion
                || self.crop_session.is_some()
                || self.gallery.expanded
                || !ctx.input(|input| input.focused)
                || self.dialog != Dialog::None
                || self.path != self.displayed_path
                || self.displayed_path.as_ref() != Some(&animation.path)
                || animation.started.elapsed() >= Duration::from_millis(180)
            {
                self.scale_animation = None;
            } else {
                ctx.request_repaint_after(Duration::from_millis(16));
            }
        }
        if self.crop_session.is_some() {
            self.crop_navigation(ui, photo_viewport);
        }
        ui.painter().rect_filled(canvas_rect, 0, Color32::BLACK);
        let r = ui.allocate_rect(rect, egui::Sense::click_and_drag());
        let text_focused = ctx.text_edit_focused();
        let popup_open = egui::Popup::is_any_open(&ctx);
        let wheel_eligible = r.hovered()
            && self.photo.is_some()
            && !self.gallery.expanded
            && self.crop_session.is_none()
            && self.dialog == Dialog::None
            && !text_focused
            && !popup_open;
        let native_wheel = std::iter::from_fn(|| self.media_keys.poll_wheel()).collect::<Vec<_>>();
        crate::wheel_navigation::add_native_fallback(&ctx, wheel_eligible, native_wheel);
        ctx.input(|input| {
            for event in &input.events {
                if let egui::Event::MouseWheel { unit, delta, modifiers, .. } = event {
                    crate::input_trace::record(format_args!(
                        "egui wheel unit={unit:?} x={} y={} modifiers={modifiers:?} hovered={} contains_pointer={} photo={} expanded={} crop={} dialog_none={} text_focus={} popup={} eligible={} view_total={}",
                        delta.x, delta.y, r.hovered(), r.contains_pointer(), self.photo.is_some(),
                        self.gallery.expanded, self.crop_session.is_some(), self.dialog == Dialog::None,
                        text_focused, popup_open, wheel_eligible,
                        self.view.as_ref().map_or(0, |view| view.total),
                    ));
                }
            }
        });
        let horizontal_gesture = wheel_eligible
            && ctx.input(|i| {
                i.events.iter().any(|event| {
                    matches!(event,
                egui::Event::MouseWheel { delta, modifiers, .. }
                    if delta.x.abs() > delta.y.abs() && !modifiers.any())
                })
            });
        if let Some(direction) = crate::wheel_navigation::step(&ctx, wheel_eligible) {
            crate::input_trace::record(format_args!("wheel navigation direction={direction}"));
            self.navigate(i64::from(direction));
        }
        if horizontal_gesture {
            // One gesture has one purpose; a diagonal horizontal swipe must not
            // also zoom the new image through egui's precomputed smooth Y.
            ctx.input_mut(|input| input.smooth_scroll_delta = Vec2::ZERO);
        }
        if !self.gallery.expanded
            && self.crop_session.is_none()
            && self.dialog == Dialog::None
            && (r.dragged_by(egui::PointerButton::Primary)
                || r.dragged_by(egui::PointerButton::Middle)
                || r.hovered() && ctx.input(|i| i.smooth_scroll_delta.y) != 0.0)
        {
            self.finish_transition();
        }
        if !self.gallery.expanded && self.texture.is_some() && self.photo.is_some() {
            if wheel_eligible {
                let scroll = ctx.input(|i| i.smooth_scroll_delta.y);
                if scroll != 0.0 {
                    self.adjust_detail_zoom((scroll * 0.002).exp(), ctx.pixels_per_point());
                }
            }
            if (r.dragged_by(egui::PointerButton::Primary)
                || r.dragged_by(egui::PointerButton::Middle))
                && self.dialog == Dialog::None
                && !self.gallery.expanded
                && self.crop_session.is_none()
            {
                self.keyboard_pan = None;
                self.smooth_zoom = None;
                self.interrupt_scale_animation(Instant::now());
                self.pan += photo_drag_delta(&r);
            }
            self.tick_detail_zoom();
            self.request_high_quality_if_needed();
            let restoring = self.feedback.as_ref().is_some_and(|f| {
                f.kind == motion::FeedbackKind::Restore
                    && !motion::feedback_sample(
                        f.kind,
                        motion::elapsed_progress(
                            f.started.elapsed(),
                            motion::feedback_duration_ms(f.kind),
                        ),
                        self.config.reduce_motion,
                    )
                    .finished
            });
            let visible =
                !self.gallery.expanded && !restoring && self.paint_photo(ui, photo_viewport);
            if !self.first_drawn && visible {
                crate::startup_profile::mark("first_photo_paint_enqueued");
                crate::support_log::record(crate::support_log::Level::Info, "Startup", || {
                    format!(
                        "First photo queued for drawing after {} ms",
                        self.started.elapsed().as_millis()
                    )
                });
                self.first_drawn = true;
                ctx.request_repaint();
                self.first_photo_at = Some(Instant::now());
                if let Some(path) = std::env::var_os("LUMENVIEW_METRICS") {
                    let _=std::fs::write(path,serde_json::json!({"first_drawable_ms":self.started.elapsed().as_secs_f64()*1000.0,"position":self.view.as_ref().map(|v|v.position),"total":self.view.as_ref().map(|v|v.total)}).to_string());
                }
            }
            if visible {
                if self.delete_timing.as_ref().is_some_and(|(_, phase)| {
                    matches!(phase, DeletePhase::Drawing(path) if self.displayed_path.as_ref() == Some(path))
                }) {
                    self.end_delete_timing("photo_paint_enqueued");
                }
                self.note_photo_view();
            }
        } else if !self.gallery.expanded
            && self.paint_gallery_reveal(ui, photo_viewport) == Some(true)
        {
            // Keep the captured grid visible while the destination texture loads.
        } else if !self.gallery.expanded && self.paint_rotation(ui, photo_viewport) == Some(true) {
            // The rotation owns its source texture while the edited photo reloads.
        } else if !self.gallery.expanded && self.paint_pending_photo(ui, photo_viewport) {
            // Normal navigation can hold the previous photo briefly.
        } else if !self.gallery.expanded
            && self.ui_collection == crate::gallery::Context::Favorites
            && self.favorites.is_empty()
        {
            if crate::widgets::empty_favorites(ui, rect).clicked() {
                self.pick(true, false);
            }
        } else if !self.gallery.expanded && self.private_canvas == PrivateCanvas::Hidden {
            crate::widgets::paint_empty_message(ui, rect, tr("private-content"));
        } else if !self.gallery.expanded
            && empty_canvas_state(self.content_requested, self.busy, self.photo_in_flight)
                == EmptyCanvas::Loading
        {
            let started = *self.loading_started.get_or_insert_with(Instant::now);
            crate::loading_indicator::paint(
                ui,
                photo_viewport.center(),
                started.elapsed(),
                crate::loading_indicator::Style::Wave,
            );
        } else if !self.gallery.expanded
            && self.photo_load_error.is_some()
            && self.photo_load_error == self.path
        {
            if !self.show_missing_codec(ui, photo_viewport) {
                crate::widgets::paint_empty_message(
                    ui,
                    photo_viewport,
                    tr("could-not-display-photo"),
                );
            }
        } else if !self.gallery.expanded
            && empty_canvas_state(self.content_requested, self.busy, self.photo_in_flight)
                == EmptyCanvas::Welcome
        {
            self.loading_started = None;
            if self.association_prompt_active {
                egui::Area::new(egui::Id::unique("association-onboarding"))
                    .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                    .show(&ctx, |ui| {
                        let width = 500.0_f32.min((ctx.content_rect().width() - 32.0).max(1.0));
                        crate::widgets::dialog_frame(&ctx).show(ui, |ui| {
                            ui.set_width((width - 40.0).max(1.0));
                            ui.vertical_centered(|ui| {
                                crate::install_ui::brand_icon(ui, 48.0);
                                ui.add_space(12.0);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(tr("open-images-in-atomimageviewer"))
                                            .size(24.0)
                                            .strong(),
                                    )
                                    .wrap(),
                                );
                                ui.add_space(8.0);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(tr(
                                            "choose-this-app-as-the-default-image-viewer",
                                        ))
                                        .size(14.0)
                                        .color(ui.visuals().weak_text_color()),
                                    )
                                    .wrap(),
                                );
                                if let Some(error) = &self.association_prompt_error {
                                    ui.add_space(8.0);
                                    ui.colored_label(ui.visuals().error_fg_color, error);
                                }
                            });
                            crate::widgets::dialog_footer(ui, |ui| {
                                if ui
                                    .add(
                                        egui::Button::new(tr("skip"))
                                            .corner_radius(8)
                                            .min_size(egui::vec2(120.0, 38.0)),
                                    )
                                    .clicked()
                                {
                                    self.complete_association_onboarding(Ok(()));
                                }
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new(tr("set-in-windows"))
                                                .strong()
                                                .color(crate::theme::on_accent(&ctx)),
                                        )
                                        .fill(crate::theme::accent(&ctx))
                                        .corner_radius(8)
                                        .min_size(egui::vec2(178.0, 38.0)),
                                    )
                                    .clicked()
                                {
                                    self.complete_association_onboarding(
                                        crate::windows::register()
                                            .and_then(|()| crate::windows::open_default_apps())
                                            .map_err(|e| e.to_string()),
                                    );
                                }
                            });
                        });
                    });
            } else {
                self.welcome_content(&ctx);
            }
        }
        if self.gallery.expanded
            && self.gallery_dirty
            && self.busy
            && self.gallery.context != crate::gallery::Context::Folder
        {
            let started = *self.loading_started.get_or_insert_with(Instant::now);
            let top = canvas_rect.top()
                + if self.uses_floating_header() {
                    68.0
                } else {
                    chrome::HEADER
                };
            let mut center_x = canvas_rect.center().x;
            if self.dialog.has_side_panel() {
                let width = (if matches!(self.dialog, Dialog::Settings | Dialog::UnlockSettings) {
                    700.0_f32
                } else {
                    650.0_f32
                })
                .min((canvas_rect.width() - 16.0).max(1.0));
                let expected_left = canvas_rect.right() - width - 8.0;
                let panel_left = ctx
                    .memory(|memory| memory.area_rect(egui::Id::unique("viewer-side-panel")))
                    .filter(|panel| (panel.left() - expected_left).abs() < 1.0)
                    .map_or(expected_left, |panel| panel.left());
                let uncovered = panel_left - canvas_rect.left();
                if panel_left <= center_x && uncovered >= 120.0 {
                    center_x = canvas_rect.left() + uncovered * 0.5;
                }
            }
            let center = egui::pos2(center_x, (top + canvas_rect.bottom()) * 0.5);
            crate::loading_indicator::paint(
                ui,
                center,
                started.elapsed(),
                crate::loading_indicator::Style::Wave,
            );
        }
        if !self.busy && !self.photo_in_flight {
            self.loading_started = None;
        }
        self.paint_feedback(ui, photo_viewport);
        self.paint_playback_feedback(ui, photo_viewport);
        self.paint_wrap_feedback(ui, photo_viewport);
        self.paint_photo_action_notice(ui, photo_viewport);
        if self.photo.is_some()
            && self.crop_session.is_none()
            && !self.gallery.expanded
            && matches!(
                self.dialog,
                Dialog::None | Dialog::Slideshow | Dialog::Settings | Dialog::PhotoInfo
            )
            && !ctx.text_edit_focused()
            && let Some(direction) = photo_click_direction(&r)
        {
            self.navigate(direction);
        }
        if !self.uses_floating_header()
            && self.crop_session.is_some()
            && self.dialog == Dialog::None
        {
            self.native_header(&ctx, canvas_rect, false);
        }
        self.draw_crop_ui(ui, rect, photo_viewport);
        let snackbar = self.delete_snackbar(&ctx);
        let below_snackbar = snackbar.map_or(0.0, |notice| {
            notice.bottom() + 12.0 - ctx.content_rect().top()
        });
        if self.crop_session.is_none()
            && let Some((message, until)) = &self.sidecar_notice
            && *until > Instant::now()
        {
            let message = message.clone();
            ctx.request_repaint_after(until.saturating_duration_since(Instant::now()));
            egui::Area::new(egui::Id::unique("crop-sidecar-notice"))
                .order(egui::Order::Foreground)
                .anchor(
                    egui::Align2::CENTER_TOP,
                    [0.0, 118.0_f32.max(below_snackbar)],
                )
                .show(&ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_max_width((rect.width() - 40.0).clamp(100.0, 700.0));
                        ui.colored_label(Color32::LIGHT_RED, message);
                        if ui.small_button(tr("dismiss-notification")).clicked() {
                            self.sidecar_notice = None;
                        }
                    });
                });
        }
        if self.crop_session.is_none() && self.controls_painting() {
            self.toolbar(&ctx, canvas_rect, snackbar)
        } else if self.crop_session.is_none() && !self.association_onboarding_visible() {
            self.controls_restore_button(&ctx, below_snackbar);
        }
        if !self.uses_floating_header()
            && !self.controls_painting()
            && self.crop_session.is_none()
            && !self.gallery.expanded
            && self.dialog == Dialog::None
        {
            self.native_header(&ctx, canvas_rect, false);
        }
        self.show_photo_favorite(ui);
        if (self.gallery.expanded || self.content_requested && self.strip_controls_alpha() > 0.0)
            && self.crop_session.is_none()
            && matches!(
                self.dialog,
                Dialog::None
                    | Dialog::Slideshow
                    | Dialog::Settings
                    | Dialog::Unlock
                    | Dialog::UnlockSettings
                    | Dialog::PhotoInfo
                    | Dialog::Move
                    | Dialog::ConfirmPermanentDelete
            )
            && (self.gallery.expanded
                || !self.gallery_dirty
                || self.gallery.context == crate::gallery::Context::Folder)
        {
            self.gallery.grid_available =
                self.grid_seed.is_some() && self.view.as_ref().is_some_and(|v| v.mixed);
            let was_expanded = self.gallery.expanded;
            if self.gallery.context == crate::gallery::Context::Folder && !self.gallery_dirty {
                self.gallery.set_folder_options(
                    self.view
                        .as_ref()
                        .map(|v| v.root.clone())
                        .filter(|r| !r.as_os_str().is_empty()),
                    self.config.folder_recursive,
                );
            }
            self.gallery
                .set_favorite_folders(self.config.favorite_folders.clone());
            let favorites = self
                .favorites_snapshot
                .get_or_insert_with(|| Arc::new(self.favorites.iter().cloned().collect()))
                .clone();
            self.gallery.set_favorites(favorites);
            self.gallery.set_chrome_opacity(self.strip_controls_alpha());
            let (sort, descending) = if self.gallery.context == crate::gallery::Context::Favorites {
                self.favorite_order()
            } else {
                (self.sort, self.descending)
            };
            self.gallery.set_sort_options(sort, descending);
            self.gallery.set_sort_enabled(!self.collection_active);
            ctx.data_mut(|data| {
                data.insert_temp(
                    egui::Id::unique("gallery-scan-progress"),
                    self.library.progress.load(Ordering::Relaxed),
                );
                data.insert_temp(
                    egui::Id::unique("gallery-reading-exif"),
                    self.sort == Sort::Exif
                        && self.library.reading_folder_exif.load(Ordering::Acquire) > 0,
                );
            });
            let gallery_top = if self.uses_floating_header() {
                68.0
            } else if was_expanded {
                chrome::HEADER + ui.spacing().item_spacing.y
            } else {
                chrome::HEADER
            };
            let (item, context) = self.gallery.show(
                &ctx,
                &self.policy,
                self.path.clone(),
                self.config.reduce_motion,
                self.config.thumbnail_fill,
                egui::Rect::from_min_max(
                    canvas_rect.min + egui::vec2(0.0, gallery_top.min(canvas_rect.height())),
                    canvas_rect.max,
                ),
                self.config.glass_panels,
            );
            if std::mem::take(&mut self.gallery.slideshow_unlock_requested) {
                self.dialog = Dialog::Unlock;
            }
            if std::mem::take(&mut self.gallery.favorites_open_folder_requested) {
                self.pick(true, false);
            }
            self.process_grid_actions(&ctx);
            if let Some((sort, descending)) = self.gallery.take_sort_change() {
                if self.gallery.context == crate::gallery::Context::Favorites {
                    self.change_favorite_order(sort, descending);
                } else {
                    self.sort = sort;
                    self.descending = descending;
                    self.config.sort = format!("{sort:?}");
                    self.config.descending = descending;
                    self.save();
                    self.command(Command::Sort(sort, descending));
                }
            }
            if let Some(folders) = self.gallery.take_favorite_folders_change() {
                self.config.favorite_folders = folders;
                self.save();
            }
            if let Some(recursive) = self.gallery.take_recursive_change() {
                self.set_gallery_recursive(recursive);
            }
            if let Some(folder) = self.gallery.take_folder_choice() {
                self.open_folder_from_tree(folder.path, folder.keep_tree_focus);
            }
            if !was_expanded && self.gallery.expanded {
                self.playback_request = None;
                self.gallery_expand();
            }
            if was_expanded && !self.gallery.expanded {
                self.playback_request = None;
                self.cancel_grid_selection();
            }
            if self.gallery.expanded {
                self.playing = false;
            }
            if let Some(context) = context {
                if playback_active {
                    self.gallery.expanded = true;
                    self.playing = false;
                    self.playback_request = None;
                }
                self.gallery_reset(context);
            }
            if let Some(item) = item {
                self.request_gallery_select(item);
            }
            if let Some(item) = self.gallery_open_queued.take() {
                self.gallery_select(item);
            }
            if self.gallery.is_playback_grid()
                && !self.busy
                && self.grid_inflight.is_none()
                && let Some(start) = self
                    .grid_continue
                    .take()
                    .or_else(|| self.gallery.take_grid_demand())
            {
                self.grid_request_serial = self.grid_request_serial.wrapping_add(1);
                let id = self.grid_request_serial;
                self.grid_inflight = Some(id);
                let _ = self.library.tx.send((
                    id,
                    Command::PlaybackGrid {
                        start,
                        origin: self.gallery.virtual_origin(),
                        count: crate::gallery::PAGE_SIZE as usize,
                    },
                ));
            }
        }
        if self.grid_verifying && self.gallery.expanded {
            egui::Area::new(egui::Id::unique("planned-selection-verification"))
                .anchor(
                    egui::Align2::CENTER_TOP,
                    [0.0, 24.0_f32.max(below_snackbar)],
                )
                .show(&ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(tr("verifying-the-selected-photo"));
                            if ui.button(tr("cancel-selection")).clicked() {
                                self.cancel_grid_selection();
                            }
                        });
                    });
                });
        }
        if self
            .planned_navigation
            .is_some_and(|id| id == self.generation)
        {
            egui::Area::new(egui::Id::unique("planned-navigation-progress"))
                .anchor(
                    egui::Align2::CENTER_TOP,
                    [0.0, 24.0_f32.max(below_snackbar)],
                )
                .show(&ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(tr("jumping-in-the-playback-order"));
                            if ui.button(tr("cancel")).clicked() {
                                self.library.cancel_scans();
                            }
                        });
                    });
                });
        }
        if self.config.grid_show_names != self.gallery.show_names() {
            self.config.grid_show_names = self.gallery.show_names();
            self.save();
        }
        let grid_scale = self.gallery.grid_thumbnail_scale();
        if self.config.grid_thumbnail_scale != grid_scale {
            self.config.grid_thumbnail_scale = grid_scale;
            self.save();
        }
        let info_path = self.resolved_info_path();
        if self.dialog == Dialog::PhotoInfo {
            self.photo_info
                .get_or_insert_with(Default::default)
                .select_authorized(info_path, &ctx, self.policy.clone());
        } else {
            self.grid_info_path = None;
            self.grid_info_detail_path = None;
            if let Some(loader) = &mut self.photo_info {
                loader.select(None, &ctx);
            }
        }
        self.backdrop.update(
            &ctx,
            self.config.glass_panels && self.dialog.has_side_panel(),
        );
        if self.dialog.has_side_panel() && !self.overlay {
            // Edge hover overlays the photo. Only a pinned filmstrip reserves
            // space in a side panel, so its footer stays under the pointer.
            ctx.data_mut(|d| {
                d.remove::<(u64, egui::Rect)>(egui::Id::unique("settings-filmstrip-rect"));
            });
        }
        self.dialogs(&ctx);
        self.draw_grid_open_with(&ctx);
        raise_open_popups(&ctx);
        if let Some(recovery) = self.settings_recovery {
            let id = egui::Id::unique("settings-recovery-dialog");
            let width = 540.0_f32.min((ctx.content_rect().width() - 32.0).max(1.0));
            egui::Modal::new(id)
                .area(crate::widgets::centered_floating_area(
                    &ctx,
                    id,
                    egui::vec2(width, 260.0),
                ))
                .frame(crate::widgets::dialog_frame(&ctx))
                .show(&ctx, |ui| {
                    ui.set_width((width - 40.0).max(1.0));
                    let backup = recovery == crate::settings::SettingsRecovery::Backup;
                    if crate::widgets::dialog_header(ui, id, tr("settings-recovery")).clicked() {
                        if backup {
                            self.settings_recovery = None;
                        } else {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                    ui.add_space(12.0);
                    ui.label(tr(if backup {
                        "could-not-load-settings-used-the-latest-valid"
                    } else {
                        "could-not-recover-settings-no-photos"
                    }));
                    ui.label(tr("the-original-file-will-be-preserved-in-the"));
                    crate::widgets::dialog_footer(ui, |ui| {
                        let label = if backup {
                            "ok"
                        } else {
                            "start-with-default-settings"
                        };
                        if ui.button(tr(label)).clicked() {
                            self.settings_recovery = None;
                            if !backup {
                                self.deletion = crate::deletion::Worker::new(
                                    self.ctx.clone(),
                                    self.policy.clone(),
                                    self.settings_path.parent().unwrap().to_path_buf(),
                                );
                                self.start_profile_services();
                            }
                        }
                        if !backup && ui.button(tr("close")).clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                });
        }
        if snackbar.is_some() {
            // A full gallery is another foreground area; keep Undo above it as well.
            ctx.move_to_top(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique("delete-snackbar"),
            ));
        }
        if self.playing {
            let blocked = self.busy
                || self.delete_pending
                || self.transition.is_some()
                || (self.dialog != Dialog::None && self.dialog != Dialog::Slideshow);
            if blocked {
                self.slideshow_wait_blocked = true;
            } else {
                if std::mem::take(&mut self.slideshow_wait_blocked) {
                    self.slideshow_at = Instant::now();
                }
                // Settings from disk can contain values outside the UI's range.
                let seconds = self.config.slideshow_seconds.clamp(0.5, 60.0);
                let interval = Duration::from_secs_f32(seconds);
                if self.slideshow_at.elapsed() >= interval {
                    self.navigate(1);
                    self.slideshow_at = Instant::now();
                }
                if self.playing {
                    ctx.request_repaint_after(interval.saturating_sub(self.slideshow_at.elapsed()));
                }
            }
        } else {
            self.slideshow_wait_blocked = false;
        }
        if self.pending_views > 0 {
            let delay = Duration::from_millis(250);
            let elapsed = self
                .first_photo_at
                .map_or(Duration::ZERO, |at| at.elapsed());
            if elapsed >= delay {
                self.flush_view_statistics();
            } else {
                ctx.request_repaint_after(delay.saturating_sub(elapsed));
            }
        }
        if self.busy {
            // Workers request a repaint when results arrive. Keep a slower
            // safety poll on a software renderer for paths without a wakeup.
            ctx.request_repaint_after(Duration::from_millis(if self.software_renderer {
                100
            } else {
                30
            }));
        }
        #[cfg(feature = "motion-benchmark")]
        if let (Some(probe), Some((started, elapsed, phase, unix_us, qpc_ticks))) =
            (&mut self.motion_probe, probe_frame)
        {
            probe.end(started, elapsed, phase, unix_us, qpc_ticks);
            if probe.finished() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}
// Side panel and egui menus both use foreground Areas. The panel must sit above
// the gallery, but a popup anchored to the panel must remain above the panel.
fn raise_open_popups(ctx: &egui::Context) {
    if !egui::Popup::is_any_open(ctx) {
        return;
    }
    let layers = ctx.memory(|memory| {
        memory
            .layer_ids()
            .filter(|layer| layer.order == egui::Order::Foreground)
            .collect::<Vec<_>>()
    });
    for layer in layers {
        if egui::Popup::is_id_open(ctx, layer.id) {
            ctx.move_to_top(layer);
        }
    }
}
impl Drop for Viewer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl Viewer {
    fn shutdown(&mut self) {
        if std::mem::replace(&mut self.shutdown_started, true) {
            return;
        }
        #[cfg(all(target_os = "linux", not(test)))]
        crate::native_dialog::shutdown_linux_picker();
        self.end_delete_timing("viewer_closed");
        #[cfg(windows)]
        if self.hwnd != 0 {
            use windows::Win32::{
                Foundation::HWND,
                UI::WindowsAndMessaging::{SW_HIDE, ShowWindow},
            };
            // Hide only this viewer before waiting for its background workers.
            let _ = unsafe { ShowWindow(HWND(self.hwnd as *mut _), SW_HIDE) };
        }
        if self.unlocked {
            self.privacy_session.remember_at_close();
        }
        self.flush_view_statistics();
        if let Some(session) = &self.crop_session {
            session.cancel.store(true, Ordering::Release);
        }
        self.library.cancel_scans();
        // Keep the library worker alive until deletion commits or safe error
        // recovery have propagated their final index updates.
        self.deletion.shutdown();
        let roots = self.deletion_roots();
        let mut cleanup = false;
        while let Ok(event) = self.deletion.rx.try_recv() {
            use crate::deletion::Event as D;
            let command = match event {
                D::Restored { path, .. }
                | D::Error {
                    path,
                    restored: true,
                    ..
                } if self.allowed(&path) => Some(Command::UndoDelete(path, roots.clone())),
                D::ConfirmPermanent {
                    request,
                    restored_id: Some(_),
                } if self.allowed(&request.path) => {
                    Some(Command::UndoDelete(request.path, roots.clone()))
                }
                D::Committed { path, .. } => {
                    self.remove_deleted_favorite(&path);
                    self.allowed(&path)
                        .then(|| Command::CommitDelete(path, roots.clone()))
                }
                _ => None,
            };
            if let Some(command) = command {
                self.generation = self.generation.wrapping_add(1);
                let _ = self.library.tx.send((self.generation, command));
                cleanup = true;
            }
        }
        if cleanup {
            let token = self.source_progress_token.wrapping_add(1);
            let _ = self
                .library
                .tx
                .send((token, Command::ReadSourceProgress(vec![])));
            let deadline = Instant::now() + Duration::from_secs(5);
            while let Ok((received, _)) = self
                .library
                .source_progress_rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            {
                if received == token {
                    break;
                }
            }
        }
        if let Some(worker) = self.move_undo_worker.take() {
            let _ = worker.join();
            self.drain();
        }
        for undo in &self.move_undo {
            self.commit_move_undo(undo);
        }
        self.library.shutdown();
        self.save();
        self.settings_writer.flush();
        while let Some(result) = self.settings_writer.poll() {
            if let Err(error) = result {
                crate::support_log::record(crate::support_log::Level::Error, "Settings", || {
                    "Final settings write failed".into()
                });
                eprintln!(
                    "{}",
                    trf("could-not-save-settings", &[("error", (error).to_string())])
                );
            }
        }
        #[cfg(windows)]
        if let Some(package) = self.prepared_update.take()
            && let Err(error) = crate::installation::launch_update(package, self.update_restart)
        {
            eprintln!("{error}");
            crate::installation::report_update_error();
        }
    }
}

#[cfg(test)]
mod product_video_tests;
#[cfg(test)]
mod product_web_tests;
#[cfg(test)]
pub(crate) mod visual_tests;

#[cfg(test)]
mod tests {
    #[test]
    fn drop_selects_first_supported_photo_or_folder_without_opening_other_files() {
        let temp = tempfile::tempdir().unwrap();
        let unsupported = temp.path().join("notes.txt");
        let photo = temp.path().join("photo.jpg");
        let folder = temp.path().join("album");
        std::fs::write(&unsupported, b"text").unwrap();
        std::fs::write(&photo, b"test").unwrap();
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(
            super::first_usable_drop(vec![unsupported.clone(), photo.clone(), folder.clone()]),
            Some((photo, false))
        );
        assert_eq!(
            super::first_usable_drop(vec![unsupported.clone(), folder.clone()]),
            Some((folder, true))
        );
        assert_eq!(super::first_usable_drop(vec![unsupported]), None);
    }

    #[test]
    fn dropped_photo_and_folder_reach_open_and_stale_results_are_ignored() {
        for folder in [false, true] {
            let (temp, mut viewer, commands, _) = quality_fixture();
            let path = if folder {
                temp.path().join("album.jpg")
            } else {
                temp.path().join("photo.jpg")
            };
            if folder {
                std::fs::create_dir(&path).unwrap();
            } else {
                std::fs::write(&path, b"test").unwrap();
            }
            viewer
                .ctx
                .data_mut(|data| data.insert_temp(egui::Id::unique("drop-generation"), 1_u64));
            let event = Event::DroppedPaths(
                1,
                viewer.generation,
                viewer.operation_generation,
                viewer.collection_session,
                viewer.crop_serial,
                super::first_usable_drop(vec![path.clone()]),
            );
            viewer.send.send(event).unwrap();
            viewer.drain();
            assert!(viewer.content_requested);
            if folder {
                assert!(commands.try_recv().is_err());
                assert!(viewer.gallery.context == crate::gallery::Context::Folder);
            } else {
                assert!(
                    matches!(commands.try_recv(), Ok(media::Command::Load(request)) if request.path == path)
                );
            }
        }
        let (_temp, mut viewer, commands, _) = quality_fixture();
        viewer
            .ctx
            .data_mut(|data| data.insert_temp(egui::Id::unique("drop-generation"), 2_u64));
        viewer
            .send
            .send(Event::DroppedPaths(
                1,
                viewer.generation,
                viewer.operation_generation,
                viewer.collection_session,
                viewer.crop_serial,
                Some((PathBuf::from("old.jpg"), false)),
            ))
            .unwrap();
        viewer.drain();
        assert!(!viewer.content_requested);
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn repeated_boundary_notice_keeps_entrance_and_renews_visible_hold() {
        let (_temp, mut viewer, _commands, _ready) = quality_fixture();
        viewer.show_navigation_notice(1, true);
        let initial = Instant::now() - Duration::from_millis(50);
        viewer.wrap_feedback.as_mut().unwrap().started = initial;
        viewer.show_navigation_notice(1, true);
        assert_eq!(viewer.wrap_feedback.as_ref().unwrap().started, initial);
        viewer.wrap_feedback.as_mut().unwrap().started = Instant::now() - Duration::from_secs(1);
        viewer.show_navigation_notice(1, true);
        let age = viewer.wrap_feedback.as_ref().unwrap().started.elapsed();
        assert!(age >= Duration::from_millis(180) && age < Duration::from_millis(500));
        assert_eq!(motion::navigation_notice_sample(age, false).alpha, 1.0);
    }
    #[test]
    fn navigation_notice_layer_is_above_foreground_panels() {
        assert!(navigation_notice_layer().order > egui::Order::Foreground);
    }

    #[test]
    fn playback_interval_shortcuts_preserve_playback_and_zoom() {
        let (_temp, mut viewer, _, _) = quality_fixture();
        let ctx = viewer.ctx.clone();
        ctx.set_zoom_factor(1.25);
        let mut settle_zoom = ctx.run_ui(egui::RawInput::default(), |_| {});
        settle_zoom.textures_delta.clear();
        let original_ctx_zoom = ctx.zoom_factor();
        assert_eq!(original_ctx_zoom, 1.25);
        let press = |viewer: &mut Viewer, key, modifiers, repeat| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat,
                        modifiers,
                    }],
                    ..Default::default()
                },
                |ui| viewer.keyboard(ui.ctx()),
            );
            output.textures_delta.clear();
        };
        let ctrl = egui::Modifiers {
            ctrl: true,
            ..Default::default()
        };
        let ctrl_shift = egui::Modifiers {
            ctrl: true,
            shift: true,
            ..Default::default()
        };
        let original_zoom = viewer.zoom;
        viewer.playing = false;
        viewer.config.slideshow_seconds = 4.0;
        viewer.slideshow_at = Instant::now() - Duration::from_secs(10);
        press(&mut viewer, egui::Key::Plus, ctrl_shift, false);
        assert_eq!(viewer.config.slideshow_seconds, 3.5);
        assert_eq!(ctx.zoom_factor(), original_ctx_zoom);
        assert!(!viewer.playing && viewer.zoom == original_zoom);
        assert!(viewer.slideshow_at.elapsed() < Duration::from_secs(1));
        assert_eq!(
            viewer
                .wrap_feedback
                .as_ref()
                .unwrap()
                .interval_text
                .as_deref(),
            Some(format!("{} s na snímek", crate::number_format::one_decimal(3.5)).as_str())
        );
        press(&mut viewer, egui::Key::Minus, ctrl, true);
        assert_eq!(viewer.config.slideshow_seconds, 4.0);
        assert_eq!(ctx.zoom_factor(), original_ctx_zoom);
        viewer.dialog = Dialog::Slideshow;
        press(&mut viewer, egui::Key::Plus, ctrl, false);
        assert_eq!(viewer.config.slideshow_seconds, 3.5);
        assert_eq!(ctx.zoom_factor(), original_ctx_zoom);
        viewer.dialog = Dialog::None;
        viewer.config.slideshow_seconds = 4.0;
        viewer.playing = true;
        viewer.collection_active = true;
        viewer.view = Some(crate::library::View {
            playback_warning: None,
            source_progress: vec![],
            path: None,
            next: vec![],
            total: 2,
            collection_total: None,
            position: 0,
            root: PathBuf::new(),
            catalog: false,
            mixed: true,
            forward_end: false,
            backward_end: false,
        });
        press(&mut viewer, egui::Key::Plus, ctrl, true);
        assert_eq!(viewer.config.slideshow_seconds, 3.5);
        assert!(viewer.playing && viewer.collection_active && viewer.view.as_ref().unwrap().mixed);
        viewer.config.slideshow_seconds = 0.5;
        press(&mut viewer, egui::Key::Plus, ctrl, false);
        assert_eq!(viewer.config.slideshow_seconds, 0.5);
        viewer.config.slideshow_seconds = 60.0;
        press(&mut viewer, egui::Key::Minus, ctrl, false);
        assert_eq!(viewer.config.slideshow_seconds, 60.0);
        viewer.gallery.expanded = true;
        press(&mut viewer, egui::Key::Plus, ctrl, false);
        assert_eq!(viewer.config.slideshow_seconds, 60.0);
        viewer.gallery.expanded = false;
        viewer.dialog = Dialog::Settings;
        press(&mut viewer, egui::Key::Plus, ctrl, false);
        assert_eq!(viewer.config.slideshow_seconds, 60.0);
        assert_eq!(ctx.zoom_factor(), original_ctx_zoom);
        viewer.dialog = Dialog::PhotoInfo;
        viewer.config.slideshow_seconds = 4.0;
        press(&mut viewer, egui::Key::Plus, ctrl, false);
        assert_eq!(viewer.config.slideshow_seconds, 3.5);
        assert_eq!(ctx.zoom_factor(), original_ctx_zoom);
        viewer.lock();
        assert!(viewer.wrap_feedback.is_none());
    }

    #[test]
    fn playback_interval_custom_binding_and_text_focus() {
        use crate::shortcuts::{Action, Binding};
        let (_temp, mut viewer, _, _) = quality_fixture();
        viewer.config.shortcuts.insert(
            Action::PlaybackFaster,
            vec![Binding {
                key: "K".into(),
                ..Binding::default()
            }],
        );
        viewer.dialog = Dialog::Slideshow;
        let ctx = viewer.ctx.clone();
        let key = |viewer: &mut Viewer, key| {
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
                |ui| viewer.keyboard(ui.ctx()),
            );
            output.textures_delta.clear();
        };
        key(&mut viewer, egui::Key::K);
        assert_eq!(viewer.config.slideshow_seconds, 3.5);
        let id = egui::Id::unique("interval-test-text");
        ctx.memory_mut(|memory| memory.request_focus(id));
        let mut text = String::new();
        let mut output = ctx.run_ui(
            egui::RawInput {
                events: vec![
                    egui::Event::Key {
                        key: egui::Key::K,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::Text("k".into()),
                ],
                ..Default::default()
            },
            |ui| {
                ui.add(crate::widgets::text_input(
                    egui::TextEdit::singleline(&mut text).id(id),
                ));
                viewer.keyboard(ui.ctx());
            },
        );
        output.textures_delta.clear();
        assert_eq!(text, "k");
        assert_eq!(viewer.config.slideshow_seconds, 3.5);
    }

    #[test]
    fn wrap_feedback_requires_a_real_multi_photo_boundary() {
        use super::boundary_wrap_target;
        assert_eq!(boundary_wrap_target(4, 5, 1), Some(0));
        assert_eq!(boundary_wrap_target(0, 5, -1), Some(4));
        assert_eq!(boundary_wrap_target(2, 5, 1), None);
        assert_eq!(boundary_wrap_target(0, 1, 1), None);
        assert_eq!(boundary_wrap_target(0, 0, -1), None);
        assert_eq!(boundary_wrap_target(4, 5, 2), None);
    }

    #[test]
    fn photo_actions_cannot_target_previous_or_loading_photo() {
        use super::can_target_displayed;
        use std::path::PathBuf;
        let old = PathBuf::from("old.jpg");
        let next = PathBuf::from("next.jpg");
        assert!(!can_target_displayed(true, Some(&old), Some(&old)));
        assert!(!can_target_displayed(false, Some(&next), Some(&old)));
        assert!(!can_target_displayed(false, None, None));
        assert!(can_target_displayed(false, Some(&next), Some(&next)));
    }
    #[test]
    fn crop_help_only_promises_available_interactions() {
        use super::*;
        let mut state = crate::crop_ui::CropInteraction {
            dragging: false,
            focused: false,
            moving: false,
            snapped: false,
            fine: false,
        };
        let keys = |state: &crate::crop_ui::CropInteraction| {
            crop_help_rows(state)
                .into_iter()
                .map(|(key, _)| key)
                .collect::<Vec<_>>()
        };
        assert!(!keys(&state).contains(&"Alt"));
        assert!(!keys(&state).contains(&"Šipky"));
        state.dragging = true;
        assert!(keys(&state).contains(&"Alt"));
        assert!(
            !crop_help_rows(&state)
                .iter()
                .any(|(_, text)| text.starts_with("Podržení"))
        );
        state.snapped = true;
        assert!(
            crop_help_rows(&state)
                .iter()
                .any(|(_, text)| text.starts_with("Podržení"))
        );
        state.moving = true;
        assert!(
            !crop_help_rows(&state)
                .iter()
                .any(|(_, text)| text.starts_with("Podržení"))
        );
        state.focused = true;
        assert!(keys(&state).contains(&"Šipky"));
        assert!(keys(&state).contains(&"Shift"));
        assert!(!keys(&state).contains(&"mouse-left"));
        assert!(!keys(&state).contains(&"mouse-middle"));
    }
    #[test]
    fn viewing_statistics_ignore_repaints_gallery_and_quality_upgrades() {
        let (temp, mut viewer, _, _) = quality_fixture();
        let first = temp.path().join("first.jpg");
        let second = temp.path().join("second.jpg");
        set_fixture_photo(&mut viewer, first.clone());
        viewer.note_photo_view();
        viewer.note_photo_view();
        viewer.photo_request += 1;
        viewer.note_photo_view();
        assert_eq!(
            viewer.pending_views, 1,
            "repaints and HQ upgrades are one view"
        );
        viewer.gallery.expanded = true;
        set_fixture_photo(&mut viewer, second.clone());
        viewer.note_photo_view();
        assert_eq!(viewer.pending_views, 1, "gallery previews do not count");
        viewer.gallery.expanded = false;
        viewer.note_photo_view();
        set_fixture_photo(&mut viewer, first);
        viewer.note_photo_view();
        assert_eq!(
            viewer.pending_views, 3,
            "returning to a photo is a new view"
        );
        let main_settings = temp.path().join("settings.json");
        std::fs::write(&main_settings, b"main settings sentinel").unwrap();
        viewer.flush_view_statistics();
        let writer = std::mem::replace(
            &mut viewer.view_stats,
            crate::view_stats::ViewStats::new(temp.path().join("unused"), viewer.ctx.clone()),
        );
        drop(writer);
        let stats: serde_json::Value = serde_json::from_slice(
            &std::fs::read(temp.path().join("view-statistics.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(stats["total"], 3);
        assert_eq!(
            std::fs::read(main_settings).unwrap(),
            b"main settings sentinel"
        );
    }

    fn quality_fixture() -> (
        tempfile::TempDir,
        Viewer,
        std::sync::mpsc::Receiver<media::Command>,
        std::sync::mpsc::Sender<media::Ready>,
    ) {
        let temp = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let settings = Settings::default();
        let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
        let media = media::Worker::start(policy.clone());
        let mut viewer = Viewer::new_in_context(
            ctx,
            0,
            String::new(),
            None,
            false,
            settings,
            policy,
            media,
            temp.path().join("settings.json"),
        );
        let (tx, commands) = std::sync::mpsc::channel();
        viewer.media.tx = media::RequestSender::single_for_test(tx);
        let (ready, rx) = std::sync::mpsc::channel();
        viewer.media.rx = rx;
        (temp, viewer, commands, ready)
    }

    #[test]
    fn move_recovery_during_initial_listing_schedules_a_folder_rescan() {
        let (directory, mut viewer, _commands, _ready) = quality_fixture();
        let root = directory.path().to_path_buf();
        viewer.gallery.set_folder_options(Some(root.clone()), false);
        viewer.busy = true;
        assert!(viewer.view.is_none());
        viewer
            .send
            .send(Event::RecoveredMoves(Ok(crate::move_recovery::Outcome {
                restored: 1,
                restored_paths: vec![root.join("restored.jpg")],
                ..Default::default()
            })))
            .unwrap();
        viewer.drain();
        assert_eq!(
            viewer.recovery_refresh_pending,
            Some((viewer.collection_session, root))
        );

        let original_generation = viewer.generation;
        viewer.busy = false;
        viewer.drain();
        assert!(viewer.recovery_refresh_pending.is_none());
        assert_eq!(viewer.generation, original_generation + 1);
    }

    fn fixture_photo(reduced_preview: bool) -> Arc<media::Photo> {
        Arc::new(media::Photo {
            pixels: Arc::new(egui::ColorImage::new([2, 2], vec![Color32::WHITE; 4])),
            reduced_preview,
            original: [8000, 6000],
            source_original: [8000, 6000],
            source_orientation: 1,
            crop_supported: true,
            rotate_supported: true,
            source_identity: crate::crop::SourceIdentity {
                len: 1,
                modified_ns: None,
            },
            applied_crop: None,
            sidecar_warning: None,
            sidecar_present: false,
            editor_edit: None,
            metadata: Default::default(),
            elapsed_ms: 0.0,
        })
    }

    fn set_fixture_photo(viewer: &mut Viewer, path: PathBuf) {
        let photo = fixture_photo(true);
        viewer.texture = Some(viewer.ctx.load_texture(
            "fixture",
            photo.pixels.clone(),
            egui::TextureOptions::LINEAR,
        ));
        viewer.displayed_pixels = Some(photo.pixels.clone());
        viewer.photo = Some(photo);
        viewer.path = Some(path.clone());
        viewer.displayed_path = Some(path);
    }

    #[test]
    fn detail_favorite_star_reveals_near_photo_corner_and_toggles() {
        let (temp, mut viewer, _, _) = quality_fixture();
        let path = temp.path().join("photo.png");
        set_fixture_photo(&mut viewer, path.clone());
        viewer.config.reduce_motion = true;
        viewer.fit = true;
        let ctx = viewer.ctx.clone();
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        viewer.photo_viewport = bounds;
        let photo = viewer.current_scale_rect(Instant::now()).unwrap();
        let corner = photo.right_top() + egui::vec2(-18.0, 18.0);
        let bubble = egui::Rect::from_min_max(
            photo.right_top() + egui::vec2(-200.0, 8.0),
            photo.right_top() + egui::vec2(-5.0, 60.0),
        );
        let frame = |viewer: &mut Viewer, events, metadata: Option<egui::Rect>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let _canvas = ui.interact(
                        bounds,
                        egui::Id::unique("test-canvas"),
                        egui::Sense::click_and_drag(),
                    );
                    if let Some(rect) = metadata {
                        let pass = ctx.cumulative_pass_nr();
                        ctx.data_mut(|data| {
                            data.insert_temp(
                                egui::Id::unique("settings-metadata-rect"),
                                (pass, rect),
                            )
                        });
                    }
                    viewer.show_photo_favorite(ui);
                },
            );
            output.textures_delta.clear();
            output
                .shapes
                .into_iter()
                .find_map(|shape| match shape.shape {
                    egui::Shape::Mesh(mesh) => Some((mesh.vertices[0].pos, mesh.vertices[0].color)),
                    _ => None,
                })
        };
        let button = |pressed| egui::Event::PointerButton {
            pos: corner,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let far = egui::Event::PointerMoved(photo.center());
        assert_eq!(frame(&mut viewer, vec![far.clone()], None), None);
        assert_eq!(
            frame(&mut viewer, vec![egui::Event::PointerMoved(corner)], None),
            Some((corner, Color32::from_white_alpha(165)))
        );
        frame(&mut viewer, vec![button(true)], None);
        assert_eq!(
            frame(&mut viewer, vec![button(false)], None),
            Some((corner, Color32::from_rgb(255, 211, 45)))
        );
        assert!(viewer.favorites.contains(&path));
        let persisted = crate::photo_favorites::Store::open(&viewer.settings_path).unwrap();
        assert_eq!(persisted.paths().unwrap(), std::slice::from_ref(&path));
        assert_eq!(
            frame(&mut viewer, vec![far.clone()], Some(bubble)),
            Some((
                egui::pos2(corner.x, bubble.bottom() + 18.0),
                Color32::from_rgb(255, 211, 45)
            ))
        );
        frame(&mut viewer, vec![egui::Event::PointerMoved(corner)], None);
        frame(&mut viewer, vec![button(true)], None);
        frame(&mut viewer, vec![button(false)], None);
        assert!(!viewer.favorites.contains(&path));
        assert!(persisted.paths().unwrap().is_empty());
        assert_eq!(frame(&mut viewer, vec![far], None), None);
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn replaced_delete_target_keeps_photo_and_reports_error() {
        let (temp, mut viewer, _, _) = quality_fixture();
        let source = temp.path().join("photo.png");
        std::fs::write(&source, b"original").unwrap();
        set_fixture_photo(&mut viewer, source.clone());
        Arc::get_mut(viewer.photo.as_mut().unwrap())
            .unwrap()
            .source_identity = crate::crop::source_identity(&source).unwrap();
        std::fs::write(&source, b"different replacement").unwrap();
        viewer.delete_photo();
        let result = viewer
            .deletion
            .rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert!(matches!(&result, crate::deletion::Event::Error { .. }));
        let (tx, rx) = mpsc::channel();
        viewer.deletion.rx = rx;
        tx.send(result).unwrap();
        viewer.drain();
        assert_eq!(viewer.path.as_ref(), Some(&source));
        assert!(viewer.photo.is_some() && source.exists());
        assert!(viewer.status.contains("změnila"));
        assert!(!viewer.delete_pending);
    }

    #[test]
    fn grid_open_with_popup_uses_shared_keyboard_navigation() {
        use crate::gallery::photo_actions::{ActionKind, Origin, PhotoAction};
        let (temp, mut viewer, _, _) = quality_fixture();
        let target = temp.path().join("target.png");
        std::fs::write(&target, b"target").unwrap();
        let ctx = viewer.ctx.clone();
        viewer.gallery = crate::gallery::State::product_fixture(
            &ctx,
            viewer.policy.clone(),
            temp.path().to_path_buf(),
            vec![target.clone()],
            &std::collections::HashMap::new(),
            true,
            false,
        );
        viewer.gallery.selection = Some(0);
        let action = PhotoAction {
            item: crate::gallery::Item {
                index: 0,
                path: target.clone(),
                root: None,
                source_position: 0,
                playback: None,
            },
            kind: ActionKind::OpenWith,
            context: viewer.gallery.context,
            generation: viewer.gallery.generation,
            origin: Origin::Grid,
        };
        let identity = crate::crop::source_identity(&target).unwrap();
        viewer.open_with_path = Some(target);
        viewer.open_with_entries = (0..3)
            .map(|i| OpenWithEntry {
                handler: crate::open_with::Handler {
                    id: format!("fixture-{i}"),
                    name: format!("Application {i}"),
                    recommended: true,
                    icon: None,
                },
                texture: None,
            })
            .collect();
        viewer.open_with_loading = false;
        let frame = |viewer: &mut Viewer, key: Option<egui::Key>| {
            let events = key
                .into_iter()
                .flat_map(|key| {
                    [true, false].map(move |pressed| egui::Event::Key {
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
                        egui::vec2(900.0, 700.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| viewer.draw_grid_open_with(ui.ctx()),
            );
            output.textures_delta.clear();
        };
        for closing_key in [
            egui::Key::Escape,
            egui::Key::ArrowLeft,
            egui::Key::ArrowRight,
        ] {
            viewer.grid_open_with = true;
            viewer.grid_open_with_armed = true;
            viewer.grid_open_with_action = Some(action.clone());
            viewer.grid_open_with_identity = Some(identity.clone());
            frame(&mut viewer, None);
            frame(&mut viewer, None);
            frame(&mut viewer, None);
            assert!(egui::Popup::is_any_open(&ctx));
            let first = ctx.memory(|m| m.focused()).unwrap();
            frame(&mut viewer, Some(egui::Key::ArrowDown));
            let second = ctx.memory(|m| m.focused()).unwrap();
            assert_ne!(first, second);
            frame(&mut viewer, Some(egui::Key::ArrowUp));
            assert_eq!(ctx.memory(|m| m.focused()), Some(first));
            frame(&mut viewer, Some(closing_key));
            frame(&mut viewer, None);
            assert!(!egui::Popup::is_any_open(&ctx));
        }
    }

    #[test]
    fn prepared_grid_action_uses_target_and_rejects_stale_selection_or_privacy() {
        use crate::gallery::photo_actions::{ActionKind, Origin, PhotoAction};
        let (temp, mut viewer, _, _) = quality_fixture();
        let detail = temp.path().join("detail.png");
        let target = temp.path().join("target.png");
        std::fs::write(&detail, b"detail").unwrap();
        std::fs::write(&target, b"target").unwrap();
        set_fixture_photo(&mut viewer, detail.clone());
        let ctx = viewer.ctx.clone();
        viewer.gallery = crate::gallery::State::product_fixture(
            &ctx,
            viewer.policy.clone(),
            temp.path().to_path_buf(),
            vec![detail.clone(), target.clone()],
            &std::collections::HashMap::new(),
            true,
            false,
        );
        viewer.gallery.selection = Some(1);
        let identity = crate::crop::source_identity(&target).unwrap();
        let proof = privacy::authorize_worker(&viewer.policy, &target).unwrap();
        let make = |kind, origin| grid_actions::PreparedTarget {
            action: PhotoAction {
                item: crate::gallery::Item {
                    index: 1,
                    path: target.clone(),
                    root: Some(temp.path().to_path_buf()),
                    source_position: 1,
                    playback: None,
                },
                kind,
                context: viewer.gallery.context,
                generation: viewer.gallery.generation,
                origin,
            },
            identity: identity.clone(),
            crop_supported: true,
            rotate_supported: false,
            rotation: None,
            proof: proof.clone(),
        };
        let action = make(ActionKind::Move, Origin::Grid);
        let grid_info = make(ActionKind::Info, Origin::Grid);
        viewer.apply_grid_prepared(action);
        assert!(viewer.dialog == Dialog::Move);
        assert_eq!(viewer.move_session.as_ref().unwrap().source, target);
        assert_eq!(viewer.path.as_ref(), Some(&detail));
        viewer.dialog = Dialog::None;
        viewer.move_session = None;
        viewer.apply_grid_prepared(grid_info);
        assert_eq!(viewer.resolved_info_path().as_ref(), Some(&target));
        viewer.gallery.selection = Some(0);
        assert_eq!(viewer.resolved_info_path().as_ref(), Some(&detail));
        viewer.dialog = Dialog::None;
        let stale = grid_actions::PreparedTarget {
            action: PhotoAction {
                item: crate::gallery::Item {
                    index: 1,
                    path: target.clone(),
                    root: None,
                    source_position: 1,
                    playback: None,
                },
                kind: ActionKind::Favorite,
                context: viewer.gallery.context,
                generation: viewer.gallery.generation,
                origin: Origin::Grid,
            },
            identity: identity.clone(),
            crop_supported: true,
            rotate_supported: false,
            rotation: None,
            proof: proof.clone(),
        };
        let mut stale_move = grid_actions::PreparedTarget {
            action: stale.action.clone(),
            identity: identity.clone(),
            crop_supported: true,
            rotate_supported: false,
            rotation: None,
            proof: proof.clone(),
        };
        stale_move.action.kind = ActionKind::Move;
        viewer.apply_grid_prepared(stale_move);
        assert!(
            viewer.move_session.is_none(),
            "other actions still require selection"
        );
        viewer.apply_grid_prepared(stale);
        assert!(viewer.favorites.contains(&target));
        assert_eq!(
            viewer.gallery.selection,
            Some(0),
            "favoriting another card keeps selection"
        );
        viewer.favorites.retain(|path| path != &target);
        viewer.gallery.expanded = false;
        let strip_info = grid_actions::PreparedTarget {
            action: PhotoAction {
                item: crate::gallery::Item {
                    index: 1,
                    path: target.clone(),
                    root: None,
                    source_position: 1,
                    playback: None,
                },
                kind: ActionKind::Info,
                context: viewer.gallery.context,
                generation: viewer.gallery.generation,
                origin: Origin::Strip,
            },
            identity: identity.clone(),
            crop_supported: true,
            rotate_supported: false,
            rotation: None,
            proof: proof.clone(),
        };
        viewer.apply_grid_prepared(strip_info);
        assert_eq!(viewer.grid_info_path.as_ref(), Some(&target));
        assert_eq!(viewer.path.as_ref(), Some(&detail));
        viewer.path = Some(target.clone());
        viewer.displayed_path = Some(target.clone());
        assert_eq!(viewer.resolved_info_path().as_ref(), Some(&target));
        assert!(
            viewer.grid_info_path.is_none(),
            "strip override must clear when displayed photo changes"
        );
        *viewer.policy.write().unwrap() = privacy::snapshot(&viewer.config.privacy, true);
        let stale_proof = grid_actions::PreparedTarget {
            action: PhotoAction {
                item: crate::gallery::Item {
                    index: 1,
                    path: target.clone(),
                    root: None,
                    source_position: 1,
                    playback: None,
                },
                kind: ActionKind::Favorite,
                context: viewer.gallery.context,
                generation: viewer.gallery.generation,
                origin: Origin::Strip,
            },
            identity,
            crop_supported: true,
            rotate_supported: false,
            rotation: None,
            proof,
        };
        viewer.apply_grid_prepared(stale_proof);
        assert!(!viewer.favorites.contains(&target));
    }

    #[test]
    fn rename_conflict_stays_inline_and_retry_can_succeed() {
        let (temp, mut viewer, _, _) = quality_fixture();
        let source = temp.path().join("source.jpg");
        let existing = temp.path().join("existing.jpg");
        let target = temp.path().join("renamed.jpg");
        std::fs::write(&source, b"source").unwrap();
        std::fs::write(&existing, b"existing").unwrap();
        set_fixture_photo(&mut viewer, source.clone());
        Arc::get_mut(viewer.photo.as_mut().unwrap())
            .unwrap()
            .source_identity = crate::crop::source_identity(&source).unwrap();
        viewer.rename_dialog();
        let id = viewer.rename_session.as_ref().unwrap().id;
        viewer.rename = "existing.jpg".into();
        viewer.submit_rename();
        assert!(viewer.dialog == Dialog::Rename && viewer.rename_pending == Some(id));
        let event = viewer.events.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(&event, Event::PhotoRenamed { result: Err(_), .. }));
        viewer.send.send(event).unwrap();
        viewer.drain();
        assert!(viewer.dialog == Dialog::Rename && viewer.rename_session.is_some() && !viewer.busy);
        assert!(viewer.ctx.data(|d| {
            d.get_temp::<String>(egui::Id::unique("rename-panel").with(("error", id)))
                .is_some()
        }));
        assert_eq!(std::fs::read(&source).unwrap(), b"source");
        assert_eq!(std::fs::read(&existing).unwrap(), b"existing");
        viewer.rename = "renamed.jpg".into();
        viewer.submit_rename();
        let event = viewer.events.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(&event, Event::PhotoRenamed { result: Ok(_), .. }));
        viewer.send.send(event).unwrap();
        viewer.drain();
        assert!(viewer.dialog == Dialog::None && viewer.rename_session.is_none());
        assert_eq!(std::fs::read(target).unwrap(), b"source");
    }
    #[test]
    fn rename_error_after_escape_does_not_reopen_dialog() {
        let (temp, mut viewer, _, _) = quality_fixture();
        let source = temp.path().join("source.jpg");
        std::fs::write(&source, b"source").unwrap();
        std::fs::write(temp.path().join("existing.jpg"), b"existing").unwrap();
        set_fixture_photo(&mut viewer, source.clone());
        Arc::get_mut(viewer.photo.as_mut().unwrap())
            .unwrap()
            .source_identity = crate::crop::source_identity(&source).unwrap();
        viewer.rename_dialog();
        viewer.rename = "existing.jpg".into();
        viewer.submit_rename();
        let event = viewer.events.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(&event, Event::PhotoRenamed { result: Err(_), .. }));
        let ctx = viewer.ctx.clone();
        let mut out = ctx.run_ui(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| viewer.keyboard(ui.ctx()),
        );
        out.textures_delta.clear();
        assert!(viewer.dialog == Dialog::None && viewer.rename_session.is_none());
        viewer.send.send(event).unwrap();
        viewer.drain();
        assert!(viewer.dialog == Dialog::None && viewer.rename_session.is_none() && !viewer.busy);
        viewer.rename_dialog();
        assert!(viewer.dialog == Dialog::Rename && viewer.rename_session.is_some());
        assert_eq!(viewer.rename, "source.jpg");
        assert_eq!(std::fs::read(source).unwrap(), b"source");
    }

    #[test]
    fn grid_rename_uses_selected_file_and_keeps_detail() {
        let (temp, mut viewer, _, _) = quality_fixture();
        let root = temp.path().to_path_buf();
        let detail = root.join("detail.png");
        let selected = root.join("selected.png");
        let renamed = root.join("renamed.png");
        std::fs::write(&detail, b"detail").unwrap();
        std::fs::write(&selected, b"selected").unwrap();
        set_fixture_photo(&mut viewer, detail.clone());
        let ctx = viewer.ctx.clone();
        viewer.gallery = crate::gallery::State::product_fixture(
            &ctx,
            viewer.policy.clone(),
            root.clone(),
            vec![detail.clone(), selected.clone()],
            &std::collections::HashMap::new(),
            true,
            false,
        );
        viewer.gallery.selection = Some(1);
        viewer.view = Some(crate::library::View {
            playback_warning: None,
            source_progress: vec![],
            path: Some(detail.clone()),
            next: vec![],
            total: 2,
            collection_total: None,
            position: 0,
            root,
            catalog: false,
            mixed: false,
            forward_end: false,
            backward_end: false,
        });
        let (tx, rx) = mpsc::channel();
        viewer.library.tx = tx;
        let identity = crate::crop::source_identity(&selected).unwrap();
        let generation = viewer.gallery.generation;
        viewer.open_rename_for_target(
            selected.clone(),
            identity,
            MoveOrigin::Grid {
                generation,
                index: 1,
            },
        );
        assert!(viewer.dialog == Dialog::Rename);
        viewer.rename = "renamed.png".into();
        viewer.submit_rename();
        let event = viewer.events.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(&event, Event::PhotoRenamed { result: Ok(path), .. } if path == &renamed));
        viewer.send.send(event).unwrap();
        viewer.drain();
        assert_eq!(viewer.path.as_ref(), Some(&detail));
        assert!(viewer.gallery.expanded && renamed.exists() && !selected.exists());
        let (_, command) = rx.try_recv().unwrap();
        let Command::GalleryGuarded(command, _) = command else {
            panic!("guarded relocate")
        };
        assert!(
            matches!(*command, Command::Relocate(old, new) if old == selected && new == renamed)
        );
    }

    #[test]
    fn grid_move_target_does_not_require_decoded_photo() {
        let (temp, mut viewer, _, _) = quality_fixture();
        let source = temp.path().join("thumbnail.png");
        std::fs::write(&source, b"synthetic source bytes").unwrap();
        let identity = crate::crop::source_identity(&source).unwrap();
        let ctx = viewer.ctx.clone();
        viewer.gallery = crate::gallery::State::product_fixture(
            &ctx,
            viewer.policy.clone(),
            temp.path().to_path_buf(),
            vec![source.clone()],
            &std::collections::HashMap::new(),
            true,
            false,
        );
        let generation = viewer.gallery.generation;
        viewer.gallery.selection = Some(0);
        assert!(viewer.photo.is_none());
        viewer.open_move_for_target(
            source.clone(),
            identity,
            MoveOrigin::Grid {
                generation,
                index: 0,
            },
        );
        assert!(viewer.dialog == Dialog::Move);
        assert!(
            viewer
                .move_session
                .as_ref()
                .is_some_and(|s| s.source == source)
        );
        viewer.gallery.selection = Some(1);
        viewer.move_target = "destination".into();
        viewer.execute_move();
        assert!(!viewer.busy, "changed grid selection must prevent move");
    }

    #[test]
    fn grid_keyboard_move_restores_focus_on_escape_and_selects_neighbor_on_success() {
        for (approach, commit, moving_displayed) in [
            (egui::Key::ArrowRight, false, false),
            (egui::Key::ArrowRight, true, false),
            (egui::Key::ArrowLeft, true, false),
            (egui::Key::ArrowRight, true, true),
            (egui::Key::ArrowLeft, true, true),
        ] {
            let (temp, mut app, _media_commands, _media_ready) = quality_fixture();
            let root = temp.path().join("album");
            let destination = temp.path().join("destination");
            std::fs::create_dir(&root).unwrap();
            std::fs::create_dir(&destination).unwrap();
            let root = root.canonicalize().unwrap();
            let paths = ["a.jpg", "b.jpg", "c.jpg"].map(|name| root.join(name));
            for path in &paths {
                std::fs::write(path, b"fixture").unwrap();
            }
            let forward = approach == egui::Key::ArrowRight;
            let neighbor = &paths[if forward { 2 } else { 0 }];
            let start = &paths[if forward { 0 } else { 2 }];
            let displayed = if moving_displayed { &paths[1] } else { start };
            app.config.move_folders = vec![destination.clone()];
            app.config.reduce_motion = true;
            app.config.association_prompt_seen = true;
            set_fixture_photo(&mut app, displayed.clone());
            app.gallery.expanded = true;
            app.open_active_folder(root.clone(), Some(displayed.clone()));

            let ctx = app.ctx.clone();
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0));
            let frame = std::cell::RefCell::new(eframe::Frame::_new_kittest());
            let draw = |app: &mut Viewer, key: Option<egui::Key>| {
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
                        screen_rect: Some(screen),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        eframe::App::ui(app, ui, &mut frame.borrow_mut());
                    },
                );
                output.textures_delta.clear();
            };
            let wait_for = |app: &mut Viewer, ready: &dyn Fn(&Viewer) -> bool, message: &str| {
                let deadline = Instant::now() + Duration::from_secs(5);
                while !ready(app) && Instant::now() < deadline {
                    draw(app, None);
                    std::thread::yield_now();
                }
                assert!(
                    ready(app),
                    "{message}: {approach:?}, displayed={moving_displayed}, busy={}, gallery_dirty={}, selection={:?}, status={}",
                    app.busy,
                    app.gallery_dirty,
                    app.gallery.selection,
                    app.status,
                );
            };
            wait_for(
                &mut app,
                &|app| {
                    app.gallery.selected_path() == Some(displayed.as_path())
                        && app.gallery.has_item_focus()
                },
                "initial photo must have focus",
            );
            if moving_displayed {
                draw(
                    &mut app,
                    Some(if forward {
                        egui::Key::ArrowLeft
                    } else {
                        egui::Key::ArrowRight
                    }),
                );
                assert_eq!(app.gallery.selected_path(), Some(start.as_path()));
            }
            draw(&mut app, Some(approach));
            wait_for(
                &mut app,
                &|app| {
                    app.gallery.selected_path() == Some(paths[1].as_path())
                        && app.gallery.has_item_focus()
                },
                "navigation must reach the middle photo",
            );
            let grid_focus = ctx.memory(|m| m.focused()).unwrap();
            draw(&mut app, Some(egui::Key::M));
            wait_for(
                &mut app,
                &|app| app.dialog == Dialog::Move,
                "M must open the move dialog",
            );
            draw(&mut app, None);
            assert_ne!(ctx.memory(|m| m.focused()), Some(grid_focus));
            draw(
                &mut app,
                Some(if commit {
                    egui::Key::Num1
                } else {
                    egui::Key::Escape
                }),
            );
            if commit {
                let moved = destination.join("b.jpg");
                wait_for(
                    &mut app,
                    &|app| {
                        app.dialog == Dialog::None
                            && app.move_pending.is_none()
                            && !app.gallery_dirty
                            && app.gallery.selected_path().is_some()
                            && moved.is_file()
                    },
                    "move must finish and refresh the grid",
                );
                assert_eq!(std::fs::read(moved).unwrap(), b"fixture");
                assert!(!paths[1].exists());
                assert_eq!(
                    app.gallery.selected_path(),
                    Some(neighbor.as_path()),
                    "selection must continue in the direction of approach"
                );
                assert!(app.gallery.has_item_focus() && app.gallery.owns_grid_input(&ctx));
                assert_eq!(app.view.as_ref().unwrap().root, root);
            } else {
                assert!(app.dialog == Dialog::None && app.move_session.is_none());
                assert_eq!(app.gallery.selected_path(), Some(paths[1].as_path()));
                assert_eq!(ctx.memory(|m| m.focused()), Some(grid_focus));
                assert!(paths[1].is_file() && !destination.join("b.jpg").exists());
                draw(&mut app, Some(egui::Key::ArrowRight));
                assert_eq!(app.gallery.selected_path(), Some(paths[2].as_path()));
            }
        }
    }

    #[test]
    fn successful_move_preserves_album_and_requests_directional_neighbor() {
        for direction in [-1, 1] {
            let (temp, mut viewer, _, _) = quality_fixture();
            let source_root = temp.path().join("album");
            let destination_root = temp.path().join("destination");
            std::fs::create_dir(&source_root).unwrap();
            std::fs::create_dir(&destination_root).unwrap();
            let source = source_root.join("photo.png");
            let destination = destination_root.join("photo.png");
            std::fs::write(&source, b"synthetic").unwrap();
            set_fixture_photo(&mut viewer, source.clone());
            assert!(viewer.set_photo_favorite(&source, true));
            viewer.sort = Sort::Path;
            viewer.descending = true;
            viewer.ui_collection = crate::gallery::Context::Folder;
            viewer.view = Some(crate::library::View {
                playback_warning: None,
                source_progress: vec![],
                path: Some(source.clone()),
                next: vec![],
                total: 3,
                collection_total: None,
                position: 1,
                root: source_root.clone(),
                catalog: false,
                mixed: false,
                forward_end: false,
                backward_end: false,
            });
            let (tx, rx) = mpsc::channel();
            viewer.library.tx = tx;
            let token = viewer.operation_generation;
            let photo_request = viewer.photo_request;
            viewer.move_capture = Some((
                token,
                PreviousFrame {
                    texture: viewer.texture.as_ref().unwrap().clone(),
                    original: viewer.photo.as_ref().unwrap().original,
                    path: source.clone(),
                    fit: viewer.fit,
                    zoom: viewer.zoom,
                    pan: viewer.pan,
                },
            ));
            std::fs::rename(&source, &destination).unwrap();
            viewer
                .send
                .send(Event::PhotoMovedAway {
                    move_id: 1,
                    operation: token,
                    photo_request,
                    origin_session: viewer.collection_session,
                    origin_root: Some(source_root.clone()),
                    origin_context: viewer.ui_collection,
                    origin_mixed: viewer.collection_active,
                    roots: vec![],
                    direction,
                    source: source.clone(),
                    result: Ok(destination.clone()),
                    undo: None,
                })
                .unwrap();
            viewer.drain();
            assert_eq!(viewer.view.as_ref().unwrap().root, source_root);
            assert!(viewer.ui_collection == crate::gallery::Context::Folder);
            assert!(viewer.sort == Sort::Path && viewer.descending);
            assert_eq!(viewer.favorites, vec![destination]);
            assert!(viewer.path.is_none());
            assert!(
                viewer
                    .feedback
                    .as_ref()
                    .is_some_and(|f| f.kind == motion::FeedbackKind::Discard)
            );
            let (_, command) = rx.try_recv().unwrap();
            let Command::GalleryGuarded(command, _) = command else {
                panic!("guarded command expected")
            };
            assert!(
                matches!(*command, Command::RemoveMoved { path, direction: actual, .. } if path == source && actual == direction)
            );
        }
    }

    #[test]
    fn delayed_move_keeps_new_photo_and_never_navigates_new_album() {
        for same_album in [true, false] {
            let (temp, mut viewer, _, _) = quality_fixture();
            let album = temp.path().join("album");
            let source = album.join("old.png");
            let next = album.join("next.png");
            let destination = temp.path().join("destination.png");
            set_fixture_photo(&mut viewer, source.clone());
            viewer.view = Some(crate::library::View {
                playback_warning: None,
                source_progress: vec![],
                path: Some(source.clone()),
                next: vec![],
                total: 3,
                collection_total: None,
                position: 0,
                root: album.clone(),
                catalog: false,
                mixed: false,
                forward_end: false,
                backward_end: false,
            });
            let operation = viewer.operation_generation;
            let photo_request = viewer.photo_request;
            let origin_session = viewer.collection_session;
            let origin_context = viewer.ui_collection;
            let origin_mixed = viewer.collection_active;
            set_fixture_photo(&mut viewer, next.clone());
            viewer.photo_request += 1;
            if !same_album {
                viewer.collection_session += 1;
            }
            let (tx, rx) = mpsc::channel();
            viewer.library.tx = tx;
            viewer
                .send
                .send(Event::PhotoMovedAway {
                    move_id: 1,
                    operation,
                    photo_request,
                    origin_session,
                    origin_root: Some(album.clone()),
                    origin_context,
                    origin_mixed,
                    roots: vec![album.clone()],
                    direction: 1,
                    source: source.clone(),
                    result: Ok(destination),
                    undo: None,
                })
                .unwrap();
            viewer.drain();
            assert_eq!(viewer.path.as_ref(), Some(&next));
            assert!(
                viewer
                    .feedback
                    .as_ref()
                    .is_none_or(|f| f.kind != motion::FeedbackKind::Discard)
            );
            let (_, command) = rx.try_recv().unwrap();
            if same_album {
                let Command::GalleryGuarded(command, _) = command else {
                    panic!("guarded command")
                };
                assert!(matches!(*command, Command::RemoveMoved { path, .. } if path == source));
            } else {
                assert!(
                    matches!(command, Command::CommitMovedMaintenance { path, roots } if path == source && roots == vec![album])
                );
            }
        }
    }

    #[test]
    fn association_onboarding_does_not_consume_controls_hint() {
        let (_temp, mut viewer, _, _) = quality_fixture();
        viewer.config.controls_hint_learned = false;
        viewer.association_prompt_active = true;
        viewer.photo = None;
        viewer.content_requested = false;
        viewer.busy = false;
        viewer.photo_in_flight = false;
        viewer.gallery.expanded = false;
        assert!(viewer.association_onboarding_visible());
        viewer.acknowledge_controls_hint();
        assert!(!viewer.config.controls_hint_learned);
        viewer.association_prompt_active = false;
        viewer.acknowledge_controls_hint();
        assert!(viewer.config.controls_hint_learned);
    }

    #[test]
    fn failed_association_handoff_keeps_onboarding_available() {
        let (_temp, mut viewer, _, _) = quality_fixture();
        viewer.config.association_prompt_seen = false;
        viewer.association_prompt_active = true;
        viewer.complete_association_onboarding(Err("Test systémového nastavení".into()));
        assert!(!viewer.config.association_prompt_seen);
        assert!(viewer.association_prompt_active);
        assert!(
            viewer
                .association_prompt_error
                .as_deref()
                .is_some_and(|text| text.contains("Test systémového nastavení"))
        );
        viewer.complete_association_onboarding(Ok(()));
        assert!(viewer.config.association_prompt_seen);
        assert!(!viewer.association_prompt_active);
        assert!(viewer.association_prompt_error.is_none());
    }

    #[test]
    fn collision_distinguishes_identical_jpeg_from_jpeg_with_added_metadata() {
        for identical in [true, false] {
            let (temp, mut viewer, _, _) = quality_fixture();
            let source = temp.path().join("photo.jpg");
            let destination = temp.path().join("destination");
            std::fs::create_dir(&destination).unwrap();
            image::RgbImage::from_pixel(2, 2, image::Rgb([10, 20, 30]))
                .save(&source)
                .unwrap();
            let mut target = std::fs::read(&source).unwrap();
            if !identical {
                // Insert a JPEG comment segment after SOI without changing image data.
                target.splice(2..2, [0xff, 0xfe, 0, 5, b'a', b'i', b'v']);
            }
            std::fs::write(destination.join("photo.jpg"), target).unwrap();
            set_fixture_photo(&mut viewer, source.clone());
            Arc::get_mut(viewer.photo.as_mut().unwrap())
                .unwrap()
                .source_identity = crate::crop::source_identity(&source).unwrap();
            viewer.move_dialog();
            viewer.move_target = display_path(&destination);
            viewer.execute_move();
            let mut observed_byte_match = None;
            loop {
                match viewer.events.recv_timeout(Duration::from_secs(5)).unwrap() {
                    Event::MoveCollisionPrepared(id, result) => {
                        assert!(result.is_ok());
                        viewer.apply_move_collision(id, result);
                    }
                    Event::MoveCollisionByteMatch(id, matches) => {
                        observed_byte_match = Some(matches);
                        viewer.apply_move_collision_byte_match(id, matches);
                    }
                    Event::MoveCollisionOriginals(id, result) => {
                        assert_eq!(result.as_ref().unwrap().2, !identical);
                        viewer.apply_move_collision_originals(id, result);
                        break;
                    }
                    _ => panic!("unexpected event"),
                }
            }
            assert_eq!(observed_byte_match, Some(identical));
            let expected = if identical {
                "(shodné soubory)"
            } else {
                "(shodný obraz)"
            };
            assert!(
                viewer
                    .move_session
                    .as_ref()
                    .unwrap()
                    .collision
                    .as_ref()
                    .unwrap()
                    .comparison_title()
                    .ends_with(expected)
            );
        }
    }

    #[test]
    fn collision_rename_enter_moves_to_suggested_name_and_escape_is_layered() {
        let (temp, mut viewer, _, _) = quality_fixture();
        let source = temp.path().join("photo.png");
        let destination = temp.path().join("destination");
        std::fs::create_dir(&destination).unwrap();
        image::RgbaImage::from_pixel(2, 2, image::Rgba([10, 20, 30, 255]))
            .save(&source)
            .unwrap();
        image::RgbaImage::from_pixel(2, 2, image::Rgba([40, 50, 60, 255]))
            .save(destination.join("photo.png"))
            .unwrap();
        set_fixture_photo(&mut viewer, source.clone());
        Arc::get_mut(viewer.photo.as_mut().unwrap())
            .unwrap()
            .source_identity = crate::crop::source_identity(&source).unwrap();
        viewer.move_dialog();
        viewer.move_target = display_path(&destination);
        viewer.execute_move();
        let event = viewer.events.recv_timeout(Duration::from_secs(5)).unwrap();
        let Event::MoveCollisionPrepared(id, result) = event else {
            panic!("collision expected")
        };
        viewer.apply_move_collision(id, result);
        let ctx = viewer.ctx.clone();
        let frame = |viewer: &mut Viewer, key: Option<egui::Key>| {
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
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 700.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    viewer.keyboard(ui.ctx());
                    if viewer.dialog == Dialog::Move {
                        viewer.move_panel(ui.ctx());
                    }
                },
            );
            output.textures_delta.clear();
        };
        frame(&mut viewer, Some(egui::Key::Plus));
        assert_eq!(
            viewer
                .move_session
                .as_ref()
                .unwrap()
                .collision
                .as_ref()
                .unwrap()
                .zoom,
            1.25
        );
        frame(&mut viewer, Some(egui::Key::Minus));
        assert_eq!(
            viewer
                .move_session
                .as_ref()
                .unwrap()
                .collision
                .as_ref()
                .unwrap()
                .zoom,
            1.0
        );
        viewer
            .move_session
            .as_mut()
            .unwrap()
            .collision
            .as_mut()
            .unwrap()
            .rename = true;
        frame(&mut viewer, Some(egui::Key::Escape));
        assert!(viewer.move_session.as_ref().unwrap().collision.is_some());
        frame(&mut viewer, Some(egui::Key::Escape));
        assert!(viewer.move_session.as_ref().unwrap().collision.is_none());
        assert!(viewer.dialog == Dialog::Move);
        // Reopen comparison and submit its prefilled name via focused Enter.
        viewer.execute_move();
        loop {
            match viewer.events.recv_timeout(Duration::from_secs(5)).unwrap() {
                Event::MoveCollisionPrepared(id, result) => {
                    viewer.apply_move_collision(id, result);
                    break;
                }
                Event::MoveCollisionOriginals(_, _) | Event::MoveCollisionByteMatch(_, _) => {}
                _ => panic!("unexpected event"),
            }
        }
        viewer
            .move_session
            .as_mut()
            .unwrap()
            .collision
            .as_mut()
            .unwrap()
            .rename = true;
        frame(&mut viewer, None);
        ctx.memory_mut(|m| m.request_focus(egui::Id::unique("move-collision-name")));
        frame(&mut viewer, None);
        frame(&mut viewer, Some(egui::Key::Enter));
        loop {
            match viewer.events.recv_timeout(Duration::from_secs(5)).unwrap() {
                Event::PhotoMovedAway { result, .. } => {
                    assert_eq!(result.unwrap(), destination.join("photo(1).png"));
                    break;
                }
                Event::MoveCollisionOriginals(_, _)
                | Event::MoveCollisionByteMatch(_, _)
                | Event::MoveDestinationUsed(_) => {}
                _ => panic!("unexpected event"),
            }
        }
        assert!(!source.exists());
        assert!(destination.join("photo.png").exists());
        assert!(destination.join("photo(1).png").exists());
    }

    #[test]
    fn failed_move_keeps_photo_and_album_without_discard() {
        let (temp, mut viewer, _, _) = quality_fixture();
        let source = temp.path().join("photo.png");
        let destination = temp.path().join("destination");
        std::fs::create_dir(&destination).unwrap();
        image::RgbaImage::from_pixel(2, 2, image::Rgba([10, 20, 30, 255]))
            .save(&source)
            .unwrap();
        std::fs::write(destination.join("photo.png"), b"existing").unwrap();
        set_fixture_photo(&mut viewer, source.clone());
        Arc::get_mut(viewer.photo.as_mut().unwrap())
            .unwrap()
            .source_identity = crate::crop::source_identity(&source).unwrap();
        viewer.move_dialog();
        viewer.move_target = display_path(&destination);
        viewer.execute_move();
        let event = viewer.events.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(&event, Event::MoveCollisionPrepared(_, Ok(_))));
        viewer.send.send(event).unwrap();
        viewer.drain();
        assert!(
            viewer
                .move_session
                .as_ref()
                .is_some_and(|s| s.collision.is_some())
        );
        assert_eq!(viewer.path.as_ref(), Some(&source));
        assert!(viewer.photo.is_some() && source.exists());
        assert!(
            viewer
                .feedback
                .as_ref()
                .is_none_or(|f| f.kind != motion::FeedbackKind::Discard)
        );
        assert_eq!(
            std::fs::read(destination.join("photo.png")).unwrap(),
            b"existing"
        );
    }

    #[test]
    fn move_rejects_source_replaced_after_panel_opened() {
        let (temp, mut viewer, _, _) = quality_fixture();
        let source = temp.path().join("photo.png");
        let destination = temp.path().join("destination");
        std::fs::create_dir(&destination).unwrap();
        std::fs::write(&source, b"first").unwrap();
        set_fixture_photo(&mut viewer, source.clone());
        Arc::get_mut(viewer.photo.as_mut().unwrap())
            .unwrap()
            .source_identity = crate::crop::source_identity(&source).unwrap();
        viewer.move_dialog();
        viewer.move_target = display_path(&destination);
        std::fs::write(&source, b"replacement with a different size").unwrap();
        viewer.execute_move();
        let event = viewer.events.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(
            event,
            Event::PhotoMovedAway { result: Err(_), .. }
        ));
        assert_eq!(
            std::fs::read(&source).unwrap(),
            b"replacement with a different size"
        );
        assert!(!destination.join("photo.png").exists());
    }

    #[test]
    fn move_recent_remove_and_digit_quick_move() {
        let (temp, mut viewer, _, _) = quality_fixture();
        let source = temp.path().join("photo.png");
        let first = temp.path().join("first");
        let second = temp.path().join("second");
        std::fs::create_dir(&first).unwrap();
        std::fs::create_dir(&second).unwrap();
        image::RgbaImage::from_pixel(2, 2, image::Rgba([20, 30, 40, 255]))
            .save(&source)
            .unwrap();
        set_fixture_photo(&mut viewer, source.clone());
        Arc::get_mut(viewer.photo.as_mut().unwrap())
            .unwrap()
            .source_identity = crate::crop::source_identity(&source).unwrap();
        viewer.config.move_folders = vec![first.clone(), second.clone()];
        viewer.move_dialog();
        assert!(!viewer.move_session.as_ref().unwrap().show_favorites);
        let ctx = viewer.ctx.clone();
        let run = |viewer: &mut Viewer, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 700.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| viewer.move_panel(ui.ctx()),
            );
            output.textures_delta.clear();
        };
        run(&mut viewer, vec![]);
        run(&mut viewer, vec![]);
        let target_id = egui::Id::unique("move-target-input");
        ctx.memory_mut(|memory| memory.request_focus(target_id));
        for key in [egui::Key::F, egui::Key::R] {
            run(
                &mut viewer,
                vec![
                    egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::Text(if key == egui::Key::F { "f" } else { "r" }.into()),
                ],
            );
            assert!(!viewer.move_session.as_ref().unwrap().show_favorites);
            run(
                &mut viewer,
                vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        assert_eq!(viewer.move_target, "fr");
        let recent_tab =
            crate::keyboard_navigation::pane_ids(&ctx, crate::keyboard_navigation::MOVE, 2)[0];
        crate::keyboard_navigation::focus(&ctx, recent_tab);
        assert_ne!(ctx.memory(|memory| memory.focused()), Some(target_id));
        for (key, favorites) in [(egui::Key::F, true), (egui::Key::R, false)] {
            run(
                &mut viewer,
                vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            assert_eq!(
                viewer.move_session.as_ref().unwrap().show_favorites,
                favorites
            );
            run(
                &mut viewer,
                vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        run(&mut viewer, vec![]);
        let rect = ctx
            .data(|data| {
                data.get_temp::<egui::Rect>(egui::Id::unique(("test-remove-recent", &first)))
            })
            .unwrap();
        for pressed in [true, false] {
            run(
                &mut viewer,
                vec![
                    egui::Event::PointerMoved(rect.center()),
                    egui::Event::PointerButton {
                        pos: rect.center(),
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert!(!viewer.config.move_folders.contains(&first));
        assert!(first.exists() && source.exists() && !viewer.busy);
        run(
            &mut viewer,
            vec![egui::Event::Key {
                key: egui::Key::Num1,
                physical_key: Some(egui::Key::Num1),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(
            viewer.busy,
            "digit invokes the same move worker as confirmation"
        );
        let event = viewer.events.recv_timeout(Duration::from_secs(5)).unwrap();
        let result = match event {
            Event::MoveDestinationUsed(path) => {
                assert_eq!(path, second);
                match viewer.events.recv_timeout(Duration::from_secs(5)).unwrap() {
                    Event::PhotoMovedAway { result, .. } => result,
                    _ => panic!("expected PhotoMovedAway after MoveDestinationUsed"),
                }
            }
            Event::PhotoMovedAway { result, .. } => result,
            _ => panic!("unexpected event before PhotoMovedAway"),
        };
        assert_eq!(result.unwrap(), second.join("photo.png"));
        assert!(second.join("photo.png").exists());
    }

    #[test]
    fn clicking_move_favorite_starts_move_and_offers_undo() {
        let (temp, mut viewer, _, _) = quality_fixture();
        let source = temp.path().join("photo.png");
        let destination = temp.path().join("favorite");
        std::fs::create_dir(&destination).unwrap();
        image::RgbaImage::from_pixel(2, 2, image::Rgba([20, 30, 40, 255]))
            .save(&source)
            .unwrap();
        set_fixture_photo(&mut viewer, source.clone());
        Arc::get_mut(viewer.photo.as_mut().unwrap())
            .unwrap()
            .source_identity = crate::crop::source_identity(&source).unwrap();
        viewer.config.favorite_folders.push(destination.clone());
        viewer.move_dialog();
        assert!(
            !viewer.move_session.as_ref().unwrap().show_favorites,
            "recent destinations are the default"
        );
        let ctx = viewer.ctx.clone();
        let run = |viewer: &mut Viewer, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 700.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| viewer.move_panel(ui.ctx()),
            );
            output.textures_delta.clear();
        };
        run(&mut viewer, vec![]);
        run(&mut viewer, vec![]);
        let tabs = crate::keyboard_navigation::pane_ids(&ctx, crate::keyboard_navigation::MOVE, 2);
        assert_eq!(tabs.len(), 2);
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(tabs[0]));
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        run(&mut viewer, vec![key(egui::Key::ArrowRight)]);
        assert!(viewer.move_session.as_ref().unwrap().show_favorites);
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(tabs[1]));
        run(&mut viewer, vec![key(egui::Key::ArrowDown)]);
        let rows = crate::keyboard_navigation::pane_ids(&ctx, crate::keyboard_navigation::MOVE, 3);
        assert_eq!(ctx.memory(|memory| memory.focused()), rows.first().copied());
        assert!(source.exists() && !viewer.busy);
        let rect = ctx
            .data(|data| {
                data.get_temp::<egui::Rect>(egui::Id::unique((
                    "test-move-destination",
                    &destination,
                )))
            })
            .expect("favorite row");
        let number_position = egui::pos2(rect.left() + 12.0, rect.center().y);
        for pressed in [true, false] {
            run(
                &mut viewer,
                vec![
                    egui::Event::PointerMoved(number_position),
                    egui::Event::PointerButton {
                        pos: number_position,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(viewer.move_target, display_path(&destination));
        assert!(viewer.busy, "click starts the move worker");
        let deadline = Instant::now() + Duration::from_secs(5);
        while viewer.move_undo.is_empty() && Instant::now() < deadline {
            viewer.drain();
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            assert!(viewer.delete_snackbar(ui.ctx()).is_some());
        });
        output.textures_delta.clear();
        assert!(!source.exists());
        let destination_file = destination.join("photo.png");
        let original = std::fs::read(&destination_file).unwrap();
        let notice = viewer
            .latest_undo_notice(Instant::now())
            .expect("undo notice");
        assert!(matches!(notice, UndoNotice::Move { .. }));
        assert_eq!(notice.label(), "Fotka přesunuta");
        viewer.request_undo(notice);
        assert!(viewer.move_undo_worker.is_some());
        let deadline = Instant::now() + Duration::from_secs(5);
        while viewer.move_undo_worker.is_some() && Instant::now() < deadline {
            viewer.drain();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(viewer.move_undo_worker.is_none());
        assert_eq!(std::fs::read(&source).unwrap(), original);
        assert!(!destination_file.exists());
    }

    #[test]
    fn move_picker_result_is_session_source_and_privacy_guarded() {
        let (temp, mut viewer, _, _) = quality_fixture();
        let source = temp.path().join("photo.jpg");
        let destination = temp.path().join("target");
        std::fs::create_dir(&destination).unwrap();
        set_fixture_photo(&mut viewer, source);
        viewer.move_dialog();
        assert!(viewer.dialog == Dialog::Move);
        let first = viewer.move_session.as_ref().unwrap().id;
        viewer.execute_move();
        assert!(!viewer.busy, "empty target cannot start a move");
        let proof = privacy::authorize_worker(&viewer.policy, &destination).unwrap();
        viewer.apply_move_picker_result(first, Ok(Some((destination.clone(), proof.clone()))));
        assert_eq!(viewer.move_target, display_path(&destination));
        assert!(!viewer.busy, "picker selection never starts a move");
        viewer.apply_move_picker_result(first, Ok(None));
        assert_eq!(viewer.move_target, display_path(&destination));
        viewer.dialog = Dialog::None;
        viewer.move_session = None;
        viewer.move_dialog();
        let second = viewer.move_session.as_ref().unwrap().id;
        viewer.apply_move_picker_result(first, Ok(Some((destination.clone(), proof.clone()))));
        assert!(
            viewer.move_target.is_empty(),
            "old session must not update reopened panel"
        );
        viewer.photo_request += 1;
        viewer.apply_move_picker_result(second, Ok(Some((destination.clone(), proof.clone()))));
        assert!(
            viewer.move_target.is_empty(),
            "changed photo request must reject picker result"
        );
        viewer.dialog = Dialog::None;
        viewer.move_session = None;
        viewer.move_dialog();
        let third = viewer.move_session.as_ref().unwrap().id;
        *viewer.policy.write().unwrap() = privacy::snapshot(&viewer.config.privacy, true);
        viewer.apply_move_picker_result(third, Ok(Some((destination, proof))));
        assert!(
            viewer.move_target.is_empty(),
            "old privacy proof must fail closed"
        );
    }

    #[test]
    fn photo_capabilities_stay_visible_while_loading_but_cannot_edit_old_photo() {
        let (temp, mut viewer, commands, _ready) = quality_fixture();
        let old = temp.path().join("old.jpg");
        set_fixture_photo(&mut viewer, old);
        assert!(viewer.crop_supported() && viewer.rotate_supported());
        viewer.request(temp.path().join("next.gif"), vec![]);
        assert!(matches!(commands.try_recv(), Ok(media::Command::Load(_))));
        assert!(viewer.crop_supported() && viewer.rotate_supported());
        viewer.begin_crop();
        viewer.rotate(true);
        assert!(viewer.crop_session.is_none());
        assert!(viewer.rotation.is_none());
        viewer.clear();
        assert!(!viewer.crop_supported() && !viewer.rotate_supported());
        viewer.busy = false;
        set_fixture_photo(&mut viewer, temp.path().join("animated.gif"));
        let photo = Arc::get_mut(viewer.photo.as_mut().unwrap()).unwrap();
        photo.crop_supported = false;
        photo.rotate_supported = false;
        assert!(!viewer.crop_supported() && !viewer.rotate_supported());
        viewer.begin_crop();
        assert!(viewer.crop_session.is_none());
        assert!(viewer.status.contains("Ořez"));
        viewer.rotate(true);
        assert!(viewer.rotation.is_none());
        assert_eq!(
            viewer.status,
            tr("the-image-cannot-be-rewritten-in-its-original-format")
        );
    }

    #[test]
    fn cursor_hides_on_keyboard_navigation_and_restores_on_real_movement() {
        let (temp, mut viewer, _, _) = quality_fixture();
        set_fixture_photo(&mut viewer, temp.path().join("photo.jpg"));
        let ctx = viewer.ctx.clone();
        let run = |viewer: &mut Viewer, events: Vec<egui::Event>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    viewer.update_cursor_visibility(ui.ctx());
                    viewer.keyboard(ui.ctx());
                },
            );
            output.textures_delta.clear();
            output
        };
        let pos = egui::pos2(80.0, 90.0);
        let _ = run(&mut viewer, vec![egui::Event::PointerMoved(pos)]);
        let output = run(
            &mut viewer,
            vec![egui::Event::Key {
                key: egui::Key::ArrowRight,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(viewer.cursor_hidden());
        assert!(
            output
                .viewport_output
                .values()
                .flat_map(|v| &v.commands)
                .any(|c| matches!(c, egui::ViewportCommand::CursorVisible(false)))
        );
        let output = run(&mut viewer, vec![egui::Event::PointerMoved(pos)]);
        assert!(viewer.cursor_hidden());
        assert!(
            !output
                .viewport_output
                .values()
                .flat_map(|v| &v.commands)
                .any(|c| matches!(c, egui::ViewportCommand::CursorVisible(_)))
        );
        let output = run(
            &mut viewer,
            vec![egui::Event::PointerMoved(pos + egui::vec2(1.0, 0.0))],
        );
        assert!(!viewer.cursor_hidden());
        assert!(
            output
                .viewport_output
                .values()
                .flat_map(|v| &v.commands)
                .any(|c| matches!(c, egui::ViewportCommand::CursorVisible(true)))
        );
        viewer.gallery.expanded = true;
        let _ = run(
            &mut viewer,
            vec![egui::Event::Key {
                key: egui::Key::ArrowRight,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(!viewer.cursor_hidden());
    }

    #[test]
    fn cursor_restores_on_focus_loss_and_hides_on_user_play() {
        let (temp, mut viewer, _, _) = quality_fixture();
        set_fixture_photo(&mut viewer, temp.path().join("photo.jpg"));
        let ctx = viewer.ctx.clone();
        let mut output = ctx.run_ui(egui::RawInput::default(), |_ui| {
            viewer.user_set_playing(true)
        });
        output.textures_delta.clear();
        assert!(viewer.cursor_hidden());
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: false,
                events: vec![egui::Event::WindowFocused(false)],
                ..Default::default()
            },
            |ui| viewer.update_cursor_visibility(ui.ctx()),
        );
        output.textures_delta.clear();
        assert!(!viewer.cursor_hidden());
        assert!(
            output
                .viewport_output
                .values()
                .flat_map(|v| &v.commands)
                .any(|c| matches!(c, egui::ViewportCommand::CursorVisible(true)))
        );
    }

    #[test]
    fn crop_help_close_click_does_not_move_crop_or_photo() {
        let (temp, mut viewer, _, _) = quality_fixture();
        set_fixture_photo(&mut viewer, temp.path().join("photo.jpg"));
        viewer.begin_crop();
        viewer.photo_in_flight = false;
        viewer.crop_session.as_mut().unwrap().state = Some(crate::crop_ui::State::new());
        let ctx = viewer.ctx.clone();
        let mut frame = eframe::Frame::_new_kittest();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
        let mut run = |viewer: &mut Viewer, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| eframe::App::ui(viewer, ui, &mut frame),
            );
            output.textures_delta.clear();
        };
        run(&mut viewer, vec![]);
        run(&mut viewer, vec![]);
        let rect = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("test-crop-help-close")))
            .expect("close button");
        let help = ctx
            .memory(|m| m.area_rect(egui::Id::unique("crop-help")))
            .unwrap();
        assert!(
            help.height() < 200.0,
            "help panel should be compact: {help:?}"
        );
        let before = viewer
            .crop_session
            .as_ref()
            .unwrap()
            .state
            .as_ref()
            .unwrap()
            .test_bounds([8000, 6000]);
        let pan = viewer.pan;
        for pressed in [true, false] {
            run(
                &mut viewer,
                vec![
                    egui::Event::PointerMoved(rect.center()),
                    egui::Event::PointerButton {
                        pos: rect.center(),
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        let session = viewer.crop_session.as_ref().unwrap();
        assert!(!session.help_visible);
        assert_eq!(
            session.state.as_ref().unwrap().test_bounds([8000, 6000]),
            before
        );
        assert_eq!(viewer.pan, pan);
    }

    #[test]
    fn crop_help_visibility_is_scoped_to_session() {
        let (temp, mut viewer, _, _) = quality_fixture();
        set_fixture_photo(&mut viewer, temp.path().join("photo.jpg"));
        viewer.begin_crop();
        let session = viewer.crop_session.as_mut().expect("crop session");
        assert!(session.help_visible);
        session.help_visible = false;
        assert!(!viewer.crop_session.as_ref().unwrap().help_visible);
        viewer.cancel_crop(false);
        viewer.photo_in_flight = false;
        viewer.begin_crop();
        assert!(viewer.crop_session.as_ref().unwrap().help_visible);
    }

    #[test]
    fn opening_another_photo_cancels_pending_gallery_open() {
        let (temp, mut viewer, commands, _) = quality_fixture();
        viewer.gallery.expanded = true;
        viewer.gallery_open_pending = true;
        let path = temp.path().join("another.jpg");
        viewer.open(path.clone());
        assert!(!viewer.gallery_open_pending);
        assert!(!viewer.gallery.expanded);
        assert!(
            matches!(commands.try_recv().unwrap(), media::Command::Load(request) if request.path == path)
        );
    }

    #[test]
    fn settings_recovery_owns_escape_and_delete() {
        let (temp, mut viewer, _, _) = quality_fixture();
        let path = temp.path().join("photo.jpg");
        std::fs::write(&path, b"photo").unwrap();
        set_fixture_photo(&mut viewer, path);
        viewer.settings_recovery = Some(crate::settings::SettingsRecovery::Backup);
        let ctx = viewer.ctx.clone();
        let input = |key| egui::RawInput {
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        ctx.run_ui(input(egui::Key::Delete), |_| viewer.keyboard(&ctx))
            .textures_delta
            .clear();
        assert!(viewer.delete_capture.is_none());
        assert!(viewer.settings_recovery.is_some());
        let mut reply = ctx.run_ui(input(egui::Key::Escape), |_| viewer.keyboard(&ctx));
        reply.textures_delta.clear();
        assert!(viewer.settings_recovery.is_none());
        viewer.settings_recovery = Some(crate::settings::SettingsRecovery::Unreadable);
        std::fs::write(&viewer.settings_path, b"broken settings").unwrap();
        viewer.shutdown();
        assert_eq!(
            std::fs::read(&viewer.settings_path).unwrap(),
            b"broken settings"
        );
        assert!(!reply.viewport_output.values().any(|out| {
            out.commands
                .iter()
                .any(|command| matches!(command, egui::ViewportCommand::Close))
        }));
    }

    #[test]
    fn keyboard_pan_respects_view_state_and_navigation() {
        use crate::shortcuts::{Action, Binding};
        let (temp, mut viewer, _, _) = quality_fixture();
        set_fixture_photo(&mut viewer, temp.path().join("photo.jpg"));
        viewer.config.reduce_motion = true;
        let ctx = viewer.ctx.clone();
        let press = |viewer: &mut Viewer, key, modifiers| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers,
                    }],
                    ..Default::default()
                },
                |ui| viewer.keyboard(ui.ctx()),
            );
            output.textures_delta.clear();
        };
        let ctrl = egui::Modifiers {
            ctrl: true,
            ..Default::default()
        };
        let shift = egui::Modifiers {
            shift: true,
            ..Default::default()
        };
        viewer.fit = true;
        viewer.zoom = 1.75;
        press(&mut viewer, egui::Key::ArrowLeft, ctrl);
        press(&mut viewer, egui::Key::ArrowUp, ctrl);
        press(&mut viewer, egui::Key::ArrowRight, shift);
        press(&mut viewer, egui::Key::ArrowDown, shift);
        assert_eq!(viewer.pan, egui::vec2(56.0, 56.0));
        assert!(viewer.fit);
        assert_eq!(viewer.zoom, 1.75);
        press(&mut viewer, egui::Key::ArrowLeft, egui::Modifiers::NONE);
        assert_eq!(viewer.navigation_direction, -1);
        assert_eq!(viewer.pan, egui::vec2(56.0, 56.0));
        viewer.dialog = Dialog::Help;
        press(&mut viewer, egui::Key::ArrowLeft, ctrl);
        assert_eq!(viewer.pan, egui::vec2(56.0, 56.0));
        viewer.dialog = Dialog::None;
        viewer.gallery.expanded = true;
        press(&mut viewer, egui::Key::ArrowLeft, ctrl);
        assert_eq!(viewer.pan, egui::vec2(56.0, 56.0));
        viewer.gallery.expanded = false;
        viewer.config.shortcuts.insert(
            Action::PanLeft,
            vec![Binding {
                key: "J".into(),
                ..Default::default()
            }],
        );
        press(&mut viewer, egui::Key::J, egui::Modifiers::NONE);
        assert_eq!(viewer.pan, egui::vec2(48.0, 56.0));
    }

    #[test]
    fn keyboard_pan_tap_settles_and_hold_moves_without_repeat_events() {
        let (temp, mut viewer, _commands, _ready) = quality_fixture();
        set_fixture_photo(&mut viewer, temp.path().join("photo.jpg"));
        let ctx = viewer.ctx.clone();
        let ctrl = egui::Modifiers {
            ctrl: true,
            ..Default::default()
        };
        let event = |pressed| egui::Event::Key {
            key: egui::Key::ArrowRight,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: ctrl,
        };
        let frame = |viewer: &mut Viewer, time, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| viewer.keyboard(ui.ctx()),
            );
            output.textures_delta.clear();
        };
        frame(
            &mut viewer,
            1.0,
            vec![
                egui::Event::ModifiersChanged(ctrl),
                event(true),
                event(false),
            ],
        );
        assert_eq!(viewer.pan.x, 0.0);
        frame(&mut viewer, 1.016, vec![]);
        assert!(viewer.pan.x > 0.0 && viewer.pan.x < 8.0);
        for n in 2..80 {
            frame(&mut viewer, 1.0 + n as f64 / 60.0, vec![]);
        }
        assert!((viewer.pan.x - 8.0).abs() < 0.01);
        assert!(viewer.keyboard_pan.is_none());

        frame(
            &mut viewer,
            3.0,
            vec![egui::Event::ModifiersChanged(ctrl), event(true)],
        );
        for n in 1..=30 {
            frame(&mut viewer, 3.0 + n as f64 / 60.0, vec![]);
        }
        let target = viewer.keyboard_pan.as_ref().unwrap().target.x;
        assert!((target - 136.0).abs() < 1.0, "target {target}");
        frame(&mut viewer, 3.51, vec![event(false)]);
        let limited = viewer.keyboard_pan.as_ref().unwrap().target.x;
        assert!(
            limited <= target && limited - viewer.pan.x <= 25.0,
            "release coast exceeds velocity-based limit"
        );
        for n in 1..80 {
            frame(&mut viewer, 3.51 + n as f64 / 60.0, vec![]);
        }
        assert!((viewer.pan.x - limited).abs() < 0.01);
        assert!(viewer.keyboard_pan.is_none());
    }

    #[test]
    fn keyboard_pan_respects_custom_keys_repeat_and_context_cancellation() {
        let (temp, mut viewer, _commands, _ready) = quality_fixture();
        set_fixture_photo(&mut viewer, temp.path().join("photo.jpg"));
        viewer.config.shortcuts.insert(
            crate::shortcuts::Action::PanRight,
            vec![crate::shortcuts::Binding {
                key: "J".into(),
                ..Default::default()
            }],
        );
        viewer.config.reduce_motion = true;
        let ctx = viewer.ctx.clone();
        let event = |pressed, repeat| egui::Event::Key {
            key: egui::Key::J,
            physical_key: None,
            pressed,
            repeat,
            modifiers: egui::Modifiers::NONE,
        };
        let frame = |viewer: &mut Viewer, time, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| viewer.keyboard(ui.ctx()),
            );
            output.textures_delta.clear();
        };
        frame(&mut viewer, 1.0, vec![event(true, false)]);
        assert_eq!(viewer.pan.x, 8.0);
        frame(&mut viewer, 1.016, vec![event(true, true)]);
        assert!(
            viewer.pan.x > 8.0 && viewer.pan.x < 16.0,
            "repeat must not add another tap"
        );
        viewer.dialog = Dialog::Help;
        frame(&mut viewer, 1.032, vec![]);
        assert!(viewer.keyboard_pan.is_none());
        let stopped = viewer.pan;
        frame(&mut viewer, 1.05, vec![]);
        assert_eq!(viewer.pan, stopped);
    }

    #[test]
    fn native_custom_pan_uses_discrete_taps_and_leaves_other_events() {
        use crate::shortcuts::{Action, Binding, NativeShortcut};
        let (temp, mut viewer, _commands, _ready) = quality_fixture();
        set_fixture_photo(&mut viewer, temp.path().join("photo.jpg"));
        viewer.config.reduce_motion = true;
        let key = Binding {
            key: "NumMultiply".into(),
            ..Default::default()
        };
        viewer
            .config
            .shortcuts
            .insert(Action::PanRight, vec![key.clone()]);
        let other = Binding {
            key: "NumMultiply".into(),
            alt: true,
            ..Default::default()
        };
        let ctx = viewer.ctx.clone();
        crate::shortcuts::publish_native(
            &ctx,
            vec![
                NativeShortcut {
                    binding: key.clone(),
                    repeat: false,
                },
                NativeShortcut {
                    binding: other.clone(),
                    repeat: false,
                },
            ],
        );
        let mut output = ctx.run_ui(Default::default(), |ui| viewer.keyboard(ui.ctx()));
        output.textures_delta.clear();
        assert_eq!(viewer.pan.x, 8.0);
        assert!(viewer.keyboard_pan.is_none());
        assert_eq!(crate::shortcuts::take_native_capture(&ctx), Some(other));
        crate::shortcuts::publish_native(
            &ctx,
            vec![NativeShortcut {
                binding: key,
                repeat: true,
            }],
        );
        let mut output = ctx.run_ui(Default::default(), |ui| viewer.keyboard(ui.ctx()));
        output.textures_delta.clear();
        assert_eq!(viewer.pan.x, 16.0);
        assert!(viewer.keyboard_pan.is_none());
    }

    #[test]
    fn repeated_short_pan_taps_keep_their_full_requested_distance() {
        let (temp, mut viewer, _commands, _ready) = quality_fixture();
        set_fixture_photo(&mut viewer, temp.path().join("photo.jpg"));
        let ctx = viewer.ctx.clone();
        let ctrl = egui::Modifiers {
            ctrl: true,
            ..Default::default()
        };
        let tap = || {
            [true, false]
                .into_iter()
                .map(|pressed| egui::Event::Key {
                    key: egui::Key::ArrowRight,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: ctrl,
                })
                .collect::<Vec<_>>()
        };
        let frame = |viewer: &mut Viewer, time, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| viewer.keyboard(ui.ctx()),
            );
            output.textures_delta.clear();
        };
        let mut events = vec![egui::Event::ModifiersChanged(ctrl)];
        events.extend(tap());
        frame(&mut viewer, 1.0, events);
        frame(&mut viewer, 1.03, tap());
        for n in 1..100 {
            frame(&mut viewer, 1.03 + n as f64 / 60.0, vec![]);
        }
        assert!((viewer.pan.x - 16.0).abs() < 0.01);
        assert!(viewer.keyboard_pan.is_none());
    }

    #[test]
    fn mouse_press_interrupts_pan_before_toolbar_zoom_changes_geometry() {
        let (temp, mut viewer, _commands, _ready) = quality_fixture();
        set_fixture_photo(&mut viewer, temp.path().join("photo.jpg"));
        let ctx = viewer.ctx.clone();
        let ctrl = egui::Modifiers {
            ctrl: true,
            ..Default::default()
        };
        let frame = |viewer: &mut Viewer, time, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| viewer.keyboard(ui.ctx()),
            );
            output.textures_delta.clear();
        };
        let key = |pressed| egui::Event::Key {
            key: egui::Key::ArrowRight,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: ctrl,
        };
        frame(
            &mut viewer,
            1.0,
            vec![egui::Event::ModifiersChanged(ctrl), key(true), key(false)],
        );
        assert!(viewer.keyboard_pan.is_some());
        frame(
            &mut viewer,
            1.016,
            vec![egui::Event::PointerButton {
                pos: egui::pos2(20.0, 20.0),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(viewer.keyboard_pan.is_none());
        viewer.pan = egui::vec2(70.0, 45.0);
        viewer.zoom = 1.7;
        frame(&mut viewer, 1.1, vec![]);
        assert_eq!(viewer.pan, egui::vec2(70.0, 45.0));
        assert_eq!(viewer.zoom, 1.7);
    }

    #[test]
    fn wrap_feedback_waits_for_accepted_photo_and_lock_clears_it() {
        let (temp, mut viewer, media_commands, media_ready) = quality_fixture();
        let (library_tx, library_commands) = std::sync::mpsc::channel();
        let original_tx = std::mem::replace(&mut viewer.library.tx, library_tx);
        let (replies, library_rx) = std::sync::mpsc::channel();
        let original_rx = std::mem::replace(&mut viewer.library.rx, library_rx);
        let paths: Vec<_> = (0..3)
            .map(|i| temp.path().join(format!("{i}.jpg")))
            .collect();
        for path in &paths {
            std::fs::write(path, b"synthetic fixture").unwrap();
        }
        let view = |position: usize| crate::library::View {
            playback_warning: None,
            source_progress: vec![],
            path: Some(paths[position].clone()),
            next: vec![],
            total: 3,
            collection_total: None,
            position: position as u64,
            root: temp.path().to_path_buf(),
            catalog: false,
            mixed: false,
            forward_end: false,
            backward_end: false,
        };
        set_fixture_photo(&mut viewer, paths[1].clone());
        viewer.view = Some(view(1));

        for (destination, wraps) in [(2, false), (0, true)] {
            viewer.navigate(1);
            assert!(matches!(
                library_commands.try_recv().unwrap().1,
                Command::Step(1)
            ));
            replies
                .send(crate::library::Reply {
                    id: viewer.generation,
                    result: Ok(view(destination)),
                })
                .unwrap();
            viewer.drain();
            assert!(
                viewer.wrap_feedback.is_none(),
                "feedback must wait for decoded pixels"
            );
            assert_eq!(viewer.ready_wrap.is_some(), wraps);
            let request = match media_commands.try_recv().unwrap() {
                media::Command::Load(request) => request,
                _ => panic!("expected a photo load"),
            };
            media_ready
                .send(media::Ready {
                    authorization: privacy::authorize_worker(&viewer.policy, &request.path),
                    id: request.id,
                    path: request.path.clone(),
                    photo: Ok(fixture_photo(false)),
                })
                .unwrap();
            viewer.drain();
            assert_eq!(viewer.displayed_path.as_ref(), Some(&paths[destination]));
            assert_eq!(viewer.wrap_feedback.is_some(), wraps);
        }
        viewer.photo_action_wait();
        viewer.pending_wrap = Some(PendingWrap {
            generation: viewer.generation,
            root: temp.path().to_path_buf(),
            from: paths[2].clone(),
            target: 0,
            total: 3,
            direction: 1,
        });
        viewer.ready_wrap = Some((paths[0].clone(), 1));
        viewer.lock();
        assert!(viewer.pending_wrap.is_none() && viewer.ready_wrap.is_none());
        assert!(viewer.wrap_feedback.is_none() && viewer.photo_action_notice.is_none());
        viewer.library.tx = original_tx;
        viewer.library.rx = original_rx;
    }

    #[test]
    fn platform_copy_event_dispatches_photo_copy_with_default_binding() {
        use crate::shortcuts::{Action, Binding};
        for custom in [false, true] {
            let (temp, mut viewer, _commands, _ready) = quality_fixture();
            assert_eq!(
                viewer.hwnd, 0,
                "offscreen clipboard fixture must not publish"
            );
            set_fixture_photo(&mut viewer, temp.path().join("photo.png"));
            if custom {
                viewer.config.shortcuts.insert(
                    Action::Copy,
                    vec![Binding {
                        key: "F8".into(),
                        ..Default::default()
                    }],
                );
            }
            let ctx = viewer.ctx.clone();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events: vec![egui::Event::Copy],
                    ..Default::default()
                },
                |ui| viewer.keyboard(ui.ctx()),
            );
            output.textures_delta.clear();
            assert_eq!(viewer.copy_pending, !custom);
        }
    }

    #[test]
    fn loading_navigation_does_not_act_on_previous_photo() {
        let (temp, mut viewer, _commands, _ready) = quality_fixture();
        let old = temp.path().join("old.jpg");
        set_fixture_photo(&mut viewer, old);
        viewer.busy = true;
        viewer.rename_dialog();
        assert!(viewer.dialog == Dialog::None);
        viewer.move_dialog();
        assert!(viewer.dialog == Dialog::None);
        viewer.copy_photo();
        assert!(!viewer.copy_pending);
        viewer.star();
        assert!(viewer.favorites.is_empty());
        assert!(viewer.photo_action_notice.is_some());
    }

    #[test]
    fn repeat_preferences_control_boundaries_for_the_actual_session() {
        let (temp, mut viewer, _media_commands, _media_ready) = quality_fixture();
        let path = temp.path().join("last.jpg");
        set_fixture_photo(&mut viewer, path.clone());
        viewer.view = Some(crate::library::View {
            playback_warning: None,
            source_progress: vec![],
            path: Some(path),
            next: vec![],
            total: 3,
            collection_total: None,
            position: 2,
            root: temp.path().to_path_buf(),
            catalog: false,
            mixed: false,
            forward_end: false,
            backward_end: false,
        });
        viewer.config.folder_repeat = false;
        viewer.config.slideshow_repeat = true;
        assert!(!viewer.can_step(1));
        assert!(viewer.can_step(-1));
        viewer.playing = true;
        viewer.navigate(1);
        assert!(!viewer.playing);
        assert!(
            viewer
                .wrap_feedback
                .as_ref()
                .is_some_and(|effect| effect.boundary)
        );
        viewer.view.as_mut().unwrap().catalog = true;
        assert!(viewer.can_step(1));
        viewer.config.slideshow_repeat = false;
        assert!(!viewer.can_step(1));
        let view = viewer.view.as_mut().unwrap();
        view.mixed = true;
        view.forward_end = false;
        assert!(viewer.can_step(1));
        viewer.view.as_mut().unwrap().forward_end = true;
        assert!(!viewer.can_step(1));
        viewer.config.slideshow_repeat = true;
        assert!(viewer.can_step(1));
    }

    #[test]
    fn playback_icon_contrast_samples_local_photo_and_black_letterbox() {
        let mut pixels = egui::ColorImage::filled([100, 100], Color32::BLACK);
        for y in 0..100 {
            for x in 50..100 {
                pixels.pixels[y * 100 + x] = Color32::WHITE;
            }
        }
        let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 600.0));
        let center = viewport.center();
        for gray in [0, 128, 150, 160] {
            let midtone = egui::ColorImage::filled([4, 4], Color32::from_gray(gray));
            assert_eq!(
                playback_icon_color(&midtone, viewport, center),
                Color32::WHITE,
                "white remains preferred on gray {gray}"
            );
        }
        for gray in [180, 220, 255] {
            let bright = egui::ColorImage::filled([4, 4], Color32::from_gray(gray));
            assert_eq!(
                playback_icon_color(&bright, viewport, center),
                Color32::BLACK,
                "black is reserved for bright gray {gray}"
            );
        }
        let fit = Viewer::photo_rect(viewport, [100, 100], 1.0, true, 1.0, Vec2::ZERO);
        assert_eq!(
            playback_icon_color(&pixels, fit, center + egui::vec2(-180.0, 0.0)),
            Color32::WHITE
        );
        assert_eq!(
            playback_icon_color(&pixels, fit, center + egui::vec2(180.0, 0.0)),
            Color32::BLACK
        );
        let panned = Viewer::photo_rect(
            viewport,
            [100, 100],
            1.0,
            false,
            6.0,
            egui::vec2(200.0, 0.0),
        );
        assert_eq!(playback_icon_color(&pixels, panned, center), Color32::WHITE);
        let panned = Viewer::photo_rect(
            viewport,
            [100, 100],
            1.0,
            false,
            6.0,
            egui::vec2(-200.0, 0.0),
        );
        assert_eq!(playback_icon_color(&pixels, panned, center), Color32::BLACK);
        let letterbox =
            Viewer::photo_rect(viewport, [100, 10], 1.0, true, 1.0, egui::vec2(0.0, 200.0));
        assert_eq!(
            playback_icon_color(&pixels, letterbox, center),
            Color32::WHITE
        );
        let transparent = egui::ColorImage::filled([4, 4], Color32::TRANSPARENT);
        assert_eq!(
            playback_icon_color(&transparent, viewport, center),
            Color32::WHITE
        );
        let mut patch = egui::ColorImage::filled([600, 600], Color32::BLACK);
        for y in 275..325 {
            for x in 275..325 {
                patch.pixels[y * 600 + x] = Color32::WHITE;
            }
        }
        assert_eq!(
            playback_icon_color(&patch, viewport, center),
            Color32::WHITE,
            "the full icon footprint includes the dark surround"
        );
    }

    #[test]
    fn media_playback_feedback_is_explicit_and_does_not_replace_other_feedback() {
        let (_, mut app, _, _) = quality_fixture();
        app.overlay = false;
        app.feedback = Some(Feedback {
            kind: motion::FeedbackKind::Discard,
            started: Instant::now(),
            frame: None,
            backdrop: None,
        });
        app.handle_media_command(MediaCommand::Play, false);
        assert!(app.playback_feedback.is_none());
        app.handle_media_command(MediaCommand::Play, true);
        assert_eq!(
            app.playback_feedback.as_ref().unwrap().kind,
            motion::FeedbackKind::PlaybackStarted
        );
        assert_eq!(
            app.feedback.as_ref().unwrap().kind,
            motion::FeedbackKind::Discard
        );
        app.handle_media_command(MediaCommand::Pause, true);
        let paused = app.playback_feedback.as_ref().unwrap().started;
        assert_eq!(
            app.playback_feedback.as_ref().unwrap().kind,
            motion::FeedbackKind::PlaybackPaused
        );
        app.handle_media_command(MediaCommand::Pause, true);
        assert_eq!(app.playback_feedback.as_ref().unwrap().started, paused);
        app.dialog = Dialog::Settings;
        app.handle_media_command(MediaCommand::Play, true);
        assert_eq!(app.playback_feedback.as_ref().unwrap().started, paused);
        app.config.reduce_motion = true;
        let ctx = app.ctx.clone();
        let mut suppressed = ctx.run_ui(Default::default(), |ui| {
            app.paint_playback_feedback(ui, ui.max_rect())
        });
        suppressed.textures_delta.clear();
        assert!(
            app.playback_feedback.is_none(),
            "discard suppresses playback overlay"
        );
        app.feedback.as_mut().unwrap().kind = motion::FeedbackKind::Restore;
        app.playback_feedback = Some(PlaybackFeedback {
            kind: motion::FeedbackKind::PlaybackPaused,
            started: Instant::now(),
            color: Color32::WHITE,
        });
        let mut suppressed = ctx.run_ui(Default::default(), |ui| {
            app.paint_playback_feedback(ui, ui.max_rect())
        });
        suppressed.textures_delta.clear();
        assert!(
            app.playback_feedback.is_none(),
            "restore suppresses playback overlay"
        );
        app.feedback = None;
        app.playback_feedback = Some(PlaybackFeedback {
            kind: motion::FeedbackKind::PlaybackPaused,
            started: Instant::now(),
            color: Color32::WHITE,
        });
        let mut out = ctx.run_ui(Default::default(), |ui| {
            app.paint_playback_feedback(ui, ui.max_rect())
        });
        let bars = out.shapes.iter().filter(|shape| matches!(&shape.shape, egui::Shape::Rect(rect) if rect.fill == Color32::WHITE)).count();
        out.textures_delta.clear();
        assert!(bars >= 2);
        app.clear();
        assert!(app.playback_feedback.is_none());
        app.playback_feedback = Some(PlaybackFeedback {
            kind: motion::FeedbackKind::PlaybackStarted,
            started: Instant::now(),
            color: Color32::BLACK,
        });
        app.lock();
        assert!(app.playback_feedback.is_none());
    }

    #[test]
    fn opening_clock_waits_for_visible_frames_and_caps_stalls() {
        let (temp, mut viewer, commands, ready) = quality_fixture();
        viewer.config.animate_opening = true;
        viewer.config.reduce_motion = true;
        viewer.config.transition_ms = 100;
        viewer.request(temp.path().join("first.jpg"), vec![]);
        let media::Command::Load(request) = commands.try_recv().unwrap() else {
            panic!("expected image request");
        };
        ready
            .send(media::Ready {
                authorization: privacy::authorize_worker(&viewer.policy, &request.path),
                id: request.id,
                path: request.path,
                photo: Ok(fixture_photo(false)),
            })
            .unwrap();
        viewer.drain();
        let frame = viewer.ctx.cumulative_frame_nr();
        let now = Instant::now();
        viewer.tick_transition(frame, now + Duration::from_secs(2), true);
        let transition = viewer.transition.as_ref().expect("opening animation");
        assert_eq!(transition.elapsed(), Duration::ZERO);
        let sample = motion::sample(transition.style, 0.0, 1, true, false);
        assert_eq!(sample.new_alpha, 0.0);
        assert!(sample.new_scale < 1.0);
        viewer.tick_transition(frame + 1, now + Duration::from_secs(3), false);
        viewer.tick_transition(frame + 2, now + Duration::from_secs(5), true);
        assert_eq!(
            viewer.transition.as_ref().unwrap().elapsed(),
            Duration::ZERO
        );
        viewer.tick_transition(frame + 3, now + Duration::from_secs(7), true);
        assert_eq!(
            viewer.transition.as_ref().unwrap().elapsed(),
            Duration::from_millis(32)
        );
        viewer.tick_transition(frame + 3, now + Duration::from_secs(8), true);
        assert_eq!(
            viewer.transition.as_ref().unwrap().elapsed(),
            Duration::from_millis(32)
        );
        viewer.tick_transition(frame + 4, now + Duration::from_secs(9), false);
        viewer.tick_transition(frame + 5, now + Duration::from_secs(10), true);
        assert_eq!(
            viewer.transition.as_ref().unwrap().elapsed(),
            Duration::from_millis(32)
        );
        viewer.tick_transition(frame + 6, now + Duration::from_secs(11), true);
        assert_eq!(
            viewer.transition.as_ref().unwrap().elapsed(),
            Duration::from_millis(64)
        );
        viewer.tick_transition(frame + 7, now + Duration::from_secs(12), true);
        assert_eq!(
            viewer.transition.as_ref().unwrap().elapsed(),
            Duration::from_millis(96)
        );
        viewer.tick_transition(frame + 8, now + Duration::from_secs(13), true);
        assert!(viewer.transition.is_none());
    }

    #[test]
    fn photo_transitions_run_with_ui_motion_disabled() {
        for style in [TransitionStyle::CrossFade, TransitionStyle::FadeZoom] {
            let (temp, mut viewer, commands, ready) = quality_fixture();
            viewer.config.reduce_motion = true;
            viewer
                .ctx
                .all_styles_mut(|style| style.animation_time = 0.0);
            viewer.config.transition_style = style;
            viewer.config.transition_ms = 200;
            set_fixture_photo(&mut viewer, temp.path().join("old.jpg"));
            viewer.request(temp.path().join("new.jpg"), vec![]);
            let media::Command::Load(request) = commands.try_recv().unwrap() else {
                panic!("expected load")
            };
            ready
                .send(media::Ready {
                    authorization: privacy::authorize_worker(&viewer.policy, &request.path),
                    id: request.id,
                    path: request.path,
                    photo: Ok(fixture_photo(false)),
                })
                .unwrap();
            viewer.drain();
            let frame = viewer.ctx.cumulative_frame_nr();
            let now = Instant::now();
            viewer.tick_transition(frame + 1, now, true);
            viewer.tick_transition(frame + 2, now + Duration::from_millis(32), true);
            let transition = viewer
                .transition
                .as_ref()
                .expect("photo transition must continue");
            assert!(!transition.opening && transition.previous.is_some());
            assert_eq!(transition.elapsed(), Duration::from_millis(32));
            let sample = transition.sample(viewer.config.transition_ms);
            assert!(sample.new_alpha > 0.0 && sample.new_alpha < 1.0);
            assert!(sample.old_alpha > 0.0 && sample.old_alpha < 1.0);
            if style == TransitionStyle::FadeZoom {
                assert!(sample.new_scale < 1.0);
            }
        }
    }

    #[test]
    fn disabled_ui_animation_finishes_feedback_immediately() {
        let (_, mut viewer, _, _) = quality_fixture();
        viewer.config.reduce_motion = true;
        viewer.feedback = Some(Feedback {
            kind: motion::FeedbackKind::FavoriteAdded,
            started: Instant::now(),
            frame: None,
            backdrop: None,
        });
        let ctx = viewer.ctx.clone();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            viewer.paint_feedback(ui, ui.max_rect())
        });
        output.textures_delta.clear();
        assert!(viewer.feedback.is_none());
    }

    #[test]
    fn media_controls_dispatch_from_native_focus_and_resume_from_grid() {
        let (temp, mut app, _, _) = quality_fixture();
        let (tx, commands) = mpsc::channel();
        let _original_tx = std::mem::replace(&mut app.library.tx, tx);
        app.view = Some(crate::library::View {
            playback_warning: None,
            source_progress: vec![],
            path: None,
            next: vec![],
            total: 2,
            collection_total: None,
            position: 0,
            root: temp.path().to_path_buf(),
            catalog: false,
            mixed: false,
            forward_end: false,
            backward_end: false,
        });
        app.handle_media_command(MediaCommand::Next, false);
        assert!(commands.try_recv().is_err());
        for (command, direction) in [(MediaCommand::Next, 1), (MediaCommand::Previous, -1)] {
            app.handle_media_command(command, true);
            assert!(
                matches!(commands.try_recv().unwrap().1, Command::Step(value) if value == direction)
            );
        }
        app.gallery.expanded = true;
        app.handle_media_command(MediaCommand::Play, false);
        assert!(!app.playing && app.gallery.expanded);
        app.handle_media_command(MediaCommand::Play, true);
        assert!(app.playing && !app.gallery.expanded);
        app.handle_media_command(MediaCommand::Pause, true);
        app.handle_media_command(MediaCommand::Pause, true);
        assert!(
            !app.playing,
            "explicit Pause must not toggle playback back on"
        );
        app.handle_media_command(MediaCommand::TogglePlayback, true);
        assert!(app.playing);
        app.handle_media_command(MediaCommand::TogglePlayback, true);
        assert!(!app.playing);
        app.dialog = Dialog::Settings;
        app.handle_media_command(MediaCommand::Play, true);
        app.handle_media_command(MediaCommand::Next, true);
        assert!(!app.playing && commands.try_recv().is_err());
        app.dialog = Dialog::None;
        let ctx = app.ctx.clone();
        for (key, direction) in [(egui::Key::BrowserBack, -1), (egui::Key::BrowserForward, 1)] {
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
                |ui| app.keyboard(ui.ctx()),
            );
            output.textures_delta.clear();
            assert!(
                matches!(commands.try_recv().unwrap().1, Command::Step(value) if value == direction)
            );
        }
    }

    #[test]
    fn dialog_shortcuts_preserve_pinned_photo_controls() {
        for (key, modifiers, dialog) in [
            (egui::Key::I, egui::Modifiers::NONE, Dialog::PhotoInfo),
            (egui::Key::S, egui::Modifiers::NONE, Dialog::Slideshow),
            (egui::Key::M, egui::Modifiers::NONE, Dialog::Move),
            (egui::Key::Comma, egui::Modifiers::CTRL, Dialog::Settings),
        ] {
            for pinned in [false, true] {
                let (temp, mut viewer, _, _) = quality_fixture();
                set_fixture_photo(&mut viewer, temp.path().join("photo.jpg"));
                viewer.content_requested = true;
                viewer.overlay = pinned;
                viewer.config.fullscreen = true;
                viewer.config.reduce_motion = true;
                viewer.config.auto_reveal_panels = false;
                let ctx = viewer.ctx.clone();
                let mut native = eframe::Frame::_new_kittest();
                let mut frame = |viewer: &mut Viewer, key, modifiers| {
                    let mut output = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(1200.0, 800.0),
                            )),
                            events: vec![
                                egui::Event::ModifiersChanged(modifiers),
                                egui::Event::Key {
                                    key,
                                    physical_key: None,
                                    pressed: true,
                                    repeat: false,
                                    modifiers,
                                },
                            ],
                            ..Default::default()
                        },
                        |ui| eframe::App::ui(viewer, ui, &mut native),
                    );
                    output.textures_delta.clear();
                };
                frame(&mut viewer, key, modifiers);
                assert!(viewer.dialog == dialog);
                let panel = if dialog == Dialog::Move {
                    "move-panel"
                } else {
                    "viewer-side-panel"
                };
                assert!(
                    ctx.memory(|m| m.area_rect(egui::Id::unique(panel)))
                        .is_some()
                );
                assert_eq!(viewer.overlay, pinned, "{key:?}");
                assert_eq!(viewer.controls_painting(), pinned, "{key:?}");
                frame(&mut viewer, egui::Key::Escape, egui::Modifiers::NONE);
                assert!(viewer.dialog == Dialog::None);
                assert_eq!(viewer.overlay, pinned);
                assert_eq!(viewer.controls_painting(), pinned);
            }
        }
    }

    #[test]
    fn gallery_shortcut_restores_detail_controls_on_the_first_frame() {
        for pinned in [false, true] {
            let (temp, mut viewer, _, _) = quality_fixture();
            set_fixture_photo(&mut viewer, temp.path().join("photo.jpg"));
            viewer.content_requested = true;
            viewer.overlay = pinned;
            viewer.gallery.expanded = true;
            viewer.config.fullscreen = true;
            viewer.config.reduce_motion = false;
            viewer.config.auto_reveal_panels = true;
            let ctx = viewer.ctx.clone();
            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
            let mut native = eframe::Frame::_new_kittest();
            let mut frame = |viewer: &mut Viewer, time, events| {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        time: Some(time),
                        events,
                        ..Default::default()
                    },
                    |ui| eframe::App::ui(viewer, ui, &mut native),
                );
                output.textures_delta.clear();
            };
            frame(
                &mut viewer,
                1.0,
                vec![egui::Event::PointerMoved(egui::pos2(200.0, 12.0))],
            );
            frame(&mut viewer, 1.1, vec![]);
            assert!(viewer.controls_painting());

            frame(
                &mut viewer,
                1.2,
                vec![egui::Event::Key {
                    key: egui::Key::G,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            assert!(!viewer.gallery.expanded);
            assert_eq!(viewer.controls_painting(), pinned);
            assert_eq!(viewer.top_controls_alpha(), f32::from(pinned));
            assert_eq!(viewer.bottom_controls_alpha(), f32::from(pinned));
            assert_eq!(viewer.strip_controls_alpha(), f32::from(pinned));
            frame(&mut viewer, 1.3, vec![]);
            assert_eq!(viewer.controls_painting(), pinned);

            frame(
                &mut viewer,
                1.4,
                vec![egui::Event::PointerMoved(egui::pos2(220.0, 12.0))],
            );
            assert!(viewer.top_controls_visible());
        }
    }

    #[test]
    fn side_panel_hover_reveals_only_from_exposed_canvas_and_keeps_its_geometry() {
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
        for dialog in [Dialog::Settings, Dialog::Slideshow, Dialog::PhotoInfo] {
            let (temp, mut viewer, _, _) = quality_fixture();
            let photo = temp.path().join("photo.jpg");
            image::RgbImage::new(2, 2).save(&photo).unwrap();
            set_fixture_photo(&mut viewer, photo.clone());
            // Install the ready strip after the initial policy and folder transitions.
            viewer.gallery.sync_policy(&viewer.policy);
            viewer.gallery_current = Some(photo.clone());
            viewer
                .gallery
                .set_source(crate::gallery::Source::Paths(Arc::new(vec![photo])));
            viewer.content_requested = true;
            viewer.overlay = false;
            viewer.config.fullscreen = true;
            viewer.config.reduce_motion = true;
            viewer.config.auto_reveal_panels = true;
            viewer.dialog = dialog;

            let ctx = viewer.ctx.clone();
            let mut native = eframe::Frame::_new_kittest();
            let mut render = |viewer: &mut Viewer, time, pointer| {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        time: Some(time),
                        events: vec![egui::Event::PointerMoved(pointer)],
                        ..Default::default()
                    },
                    |ui| eframe::App::ui(viewer, ui, &mut native),
                );
                output.textures_delta.clear();
                viewer.recent_side_panel_rect(&ctx).unwrap()
            };
            let inside = egui::pos2(1000.0, 765.0);
            let outside = egui::pos2(40.0, 765.0);
            let initial = render(&mut viewer, 0.0, inside);
            assert!(initial.contains(inside) && !initial.contains(outside));
            assert_eq!(render(&mut viewer, 0.1, inside), initial);
            assert!(!viewer.strip_controls_visible() && !viewer.bottom_controls_visible());

            assert_eq!(render(&mut viewer, 0.2, outside), initial);
            assert!(viewer.strip_controls_visible());
            assert_eq!(render(&mut viewer, 0.3, inside), initial);
            assert_eq!(render(&mut viewer, 1.2, inside), initial);
            assert!(!viewer.strip_controls_visible() && !viewer.bottom_controls_visible());

            viewer.overlay = true;
            render(&mut viewer, 1.3, inside);
            let pinned = render(&mut viewer, 1.4, inside);
            assert!(viewer.strip_controls_visible());
            assert!(
                pinned.bottom() < initial.bottom(),
                "{pinned:?} vs {initial:?}"
            );
        }
    }

    #[test]
    fn escape_closes_panel_then_app_even_with_folder_tree_open() {
        for dialog in [Dialog::Settings, Dialog::Slideshow] {
            let (_temp, mut app, _, _) = quality_fixture();
            let ctx = app.ctx.clone();
            app.gallery.toggle_folder_tree(&ctx, &app.policy);
            assert!(app.gallery.has_open_folder_tree());
            app.dialog = dialog;
            for closes_app in [false, true] {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        events: vec![egui::Event::Key {
                            key: egui::Key::Escape,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        }],
                        ..Default::default()
                    },
                    |ui| app.keyboard(ui.ctx()),
                );
                let closed = output.viewport_output.values().any(|viewport| {
                    viewport
                        .commands
                        .iter()
                        .any(|command| matches!(command, egui::ViewportCommand::Close))
                });
                assert_eq!(closed, closes_app);
                assert!(app.dialog == Dialog::None);
                assert!(app.gallery.has_open_folder_tree());
                output.textures_delta.clear();
                let mut released = ctx.run_ui(
                    egui::RawInput {
                        events: vec![egui::Event::Key {
                            key: egui::Key::Escape,
                            physical_key: None,
                            pressed: false,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        }],
                        ..Default::default()
                    },
                    |_| {},
                );
                released.textures_delta.clear();
            }
        }
    }

    #[test]
    fn crop_escape_and_mapped_close_cancel_before_closing_viewer() {
        use crate::shortcuts::{Action, Binding};
        for (key, text_focused) in [
            (egui::Key::Escape, false),
            (egui::Key::Escape, true),
            (egui::Key::Q, false),
        ] {
            let (temp, mut app, _, _) = quality_fixture();
            let source = temp.path().join("photo.png");
            let original = b"original image bytes";
            std::fs::write(&source, original).unwrap();
            set_fixture_photo(&mut app, source.clone());
            if key == egui::Key::Q {
                app.config.shortcuts.insert(
                    Action::Close,
                    vec![Binding {
                        key: "Q".into(),
                        ..Default::default()
                    }],
                );
            }
            app.begin_crop();
            assert!(app.crop_session.is_some());
            let ctx = app.ctx.clone();
            let mut text = String::new();
            for closes_app in [false, true] {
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
                        if text_focused && !closes_app {
                            ui.text_edit_singleline(&mut text).request_focus();
                            assert!(ui.ctx().text_edit_focused());
                        }
                        app.keyboard(ui.ctx());
                    },
                );
                let closed = output.viewport_output.values().any(|viewport| {
                    viewport
                        .commands
                        .iter()
                        .any(|command| matches!(command, egui::ViewportCommand::Close))
                });
                assert_eq!(closed, closes_app);
                assert!(app.crop_session.is_none());
                assert_eq!(std::fs::read(&source).unwrap(), original);
                output.textures_delta.clear();
                ctx.memory_mut(|memory| {
                    if let Some(id) = memory.focused() {
                        memory.surrender_focus(id);
                    }
                });
                let mut released = ctx.run_ui(
                    egui::RawInput {
                        events: vec![egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed: false,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        }],
                        ..Default::default()
                    },
                    |_| {},
                );
                released.textures_delta.clear();
            }
        }
    }

    #[test]
    fn overwrite_validation_precedes_confirmation_and_keeps_original() {
        for supported in [true, false] {
            let (temp, mut viewer, _, _) = quality_fixture();
            let source = temp.path().join("photo.jpg");
            let mut bytes = Vec::new();
            jpeg_encoder::Encoder::new(&mut bytes, 87)
                .encode(&[100u8; 4 * 4 * 3], 4, 4, jpeg_encoder::ColorType::Rgb)
                .unwrap();
            if !supported {
                bytes.extend_from_slice(b"unrecognised trailer");
            }
            std::fs::write(&source, &bytes).unwrap();
            set_fixture_photo(&mut viewer, source.clone());
            let photo = Arc::get_mut(viewer.photo.as_mut().unwrap()).unwrap();
            photo.original = [4, 4];
            photo.source_original = [4, 4];
            photo.source_identity = crate::crop::source_identity(&source).unwrap();
            viewer.begin_crop();
            viewer.photo_in_flight = false;
            viewer.busy = false;
            viewer.crop_session.as_mut().unwrap().state = Some(crate::crop_ui::State::new());
            viewer.crop_action(crate::crop_ui::Action::CheckOverwrite(
                crate::crop::Bounds {
                    x: 0,
                    y: 0,
                    width: 2,
                    height: 2,
                },
            ));
            let session = viewer.crop_session.as_ref().unwrap();
            assert!(session.saving && session.checking_overwrite);
            assert!(!session.state.as_ref().unwrap().confirmation_open());
            let deadline = Instant::now() + Duration::from_secs(5);
            while viewer.crop_session.as_ref().unwrap().saving {
                viewer.drain();
                assert!(Instant::now() < deadline, "overwrite validation timed out");
                std::thread::sleep(Duration::from_millis(2));
            }
            let session = viewer.crop_session.as_ref().unwrap();
            assert!(!session.checking_overwrite);
            assert_eq!(
                session.state.as_ref().unwrap().confirmation_open(),
                supported
            );
            if !supported {
                assert!(session.message.as_ref().unwrap().contains("nedestruktivní"));
            }
            assert_eq!(std::fs::read(&source).unwrap(), bytes);
            let token = session.token;
            viewer.cancel_crop(false);
            viewer.begin_crop();
            viewer.crop_session.as_mut().unwrap().state = Some(crate::crop_ui::State::new());
            viewer
                .send
                .send(Event::CropFinished(
                    token,
                    Ok(CropCompletion::OverwriteChecked),
                ))
                .unwrap();
            viewer.drain();
            assert!(
                !viewer
                    .crop_session
                    .as_ref()
                    .unwrap()
                    .state
                    .as_ref()
                    .unwrap()
                    .confirmation_open()
            );
            assert_eq!(std::fs::read(&source).unwrap(), bytes);
        }
    }

    #[test]
    fn crop_confirmation_escape_dismisses_each_layer_without_overwrite() {
        let (temp, mut app, _, _) = quality_fixture();
        let source = temp.path().join("photo.png");
        let original = b"original image bytes";
        std::fs::write(&source, original).unwrap();
        set_fixture_photo(&mut app, source.clone());
        app.begin_crop();
        let mut state = crate::crop_ui::State::new();
        state.test_open_confirmation();
        app.crop_session.as_mut().unwrap().state = Some(state);
        let ctx = app.ctx.clone();
        for step in 0..3 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key: egui::Key::Escape,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |ui| app.keyboard(ui.ctx()),
            );
            let closed = output.viewport_output.values().any(|viewport| {
                viewport
                    .commands
                    .iter()
                    .any(|command| matches!(command, egui::ViewportCommand::Close))
            });
            assert_eq!(closed, step == 2);
            if step == 0 {
                assert!(
                    !app.crop_session
                        .as_ref()
                        .unwrap()
                        .state
                        .as_ref()
                        .unwrap()
                        .confirmation_open()
                );
            } else {
                assert!(app.crop_session.is_none());
            }
            assert_eq!(std::fs::read(&source).unwrap(), original);
            output.textures_delta.clear();
            let mut released = ctx.run_ui(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key: egui::Key::Escape,
                        physical_key: None,
                        pressed: false,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |_| {},
            );
            released.textures_delta.clear();
        }
    }

    #[test]
    fn native_folder_choice_immediately_opens_gallery_and_loads_nested_photos() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("album.png");
        let nested = root.join("nested");
        std::fs::create_dir_all(&nested).unwrap();
        let root = root.canonicalize().unwrap();
        let photo = root.join("nested/photo.png");
        image::RgbImage::new(2, 2).save(&photo).unwrap();

        let ctx = egui::Context::default();
        let config = Settings {
            folder_recursive: true,
            ..Settings::default()
        };
        let policy = Arc::new(RwLock::new(privacy::snapshot(&config.privacy, false)));
        let media = media::Worker::new(ctx.clone(), policy.clone());
        let mut app = Viewer::new_in_context(
            ctx.clone(),
            0,
            String::new(),
            None,
            false,
            config,
            policy,
            media,
            temp.path().join("profile/settings.json"),
        );
        app.send
            .send(Event::FolderPicked(
                app.browse_generation,
                app.operation_generation,
                false,
                Ok(Some(root.clone())),
            ))
            .unwrap();
        app.drain();
        assert!(app.gallery.expanded);
        assert_eq!(app.gallery.folder_root().as_ref(), Some(&root));

        let deadline = Instant::now() + Duration::from_secs(8);
        let mut frame = eframe::Frame::_new_kittest();
        while (app.busy || app.photo_in_flight || app.gallery.source.is_none())
            && Instant::now() < deadline
        {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1024.0, 768.0),
                    )),
                    ..Default::default()
                },
                |ui| eframe::App::ui(&mut app, ui, &mut frame),
            );
            output.textures_delta.clear();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(app.gallery.expanded && app.config.folder_recursive);
        assert_eq!(app.view.as_ref().map(|view| view.total), Some(1));
        assert!(app.gallery.source.is_some());
        assert_eq!(app.path.as_deref(), Some(photo.as_path()));

        app.open(photo);
        assert!(!app.gallery.expanded, "explicit image opens in detail");
    }

    #[test]
    fn folder_choice_opens_first_photo_and_uses_the_requested_focus() {
        let temp = tempfile::tempdir().unwrap();
        let old = temp.path().join("old");
        let next = temp.path().join("next");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&next).unwrap();
        for path in [old.join("old.png"), next.join("a.png"), next.join("b.png")] {
            image::RgbImage::from_pixel(2, 2, image::Rgb([20, 40, 60]))
                .save(path)
                .unwrap();
        }
        let old = old.canonicalize().unwrap();
        let next = next.canonicalize().unwrap();
        let ctx = egui::Context::default();
        let policy = Arc::new(RwLock::new(privacy::PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        }));
        let media = media::Worker::new(ctx.clone(), policy.clone());
        let mut app = Viewer::new_in_context(
            ctx.clone(),
            0,
            String::new(),
            None,
            false,
            Settings::default(),
            policy,
            media,
            temp.path().join("profile/settings.json"),
        );
        app.config.reduce_motion = true;
        app.open(old.clone());
        let deadline = Instant::now() + Duration::from_secs(8);
        while (app.busy || app.photo_in_flight || app.path.is_none()) && Instant::now() < deadline {
            app.drain();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(app.path, Some(old.join("old.png")));
        app.gallery.expanded = true;
        app.gallery.selection = Some(7);
        app.open_folder_from_tree(next.clone(), false);
        let mut frame = eframe::Frame::_new_kittest();
        while Instant::now() < deadline {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1024.0, 768.0),
                    )),
                    ..Default::default()
                },
                |ui| eframe::App::ui(&mut app, ui, &mut frame),
            );
            output.textures_delta.clear();
            if app.displayed_path.as_ref() == Some(&next.join("a.png"))
                && app.gallery.has_item_focus()
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(app.displayed_path, Some(next.join("a.png")));
        assert_eq!(app.gallery.selection, Some(0));
        assert!(app.gallery.has_item_focus());

        app.gallery.toggle_folder_tree(&ctx, &app.policy);
        app.gallery.request_tree_focus(&ctx);
        app.open_folder_from_tree(old.clone(), true);
        assert!(app.gallery.has_tree_focus(&ctx));
        let deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < deadline {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1024.0, 768.0),
                    )),
                    ..Default::default()
                },
                |ui| eframe::App::ui(&mut app, ui, &mut frame),
            );
            output.textures_delta.clear();
            if app.displayed_path.as_ref() == Some(&old.join("old.png"))
                && app.gallery.test_grid_page_ready()
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(app.displayed_path, Some(old.join("old.png")));
        assert!(app.gallery.test_grid_page_ready());
        assert!(
            app.gallery.has_tree_focus(&ctx),
            "drawer open={}, focused={:?}, row={:?}",
            app.gallery.has_open_folder_tree(),
            ctx.memory(|memory| memory.focused()),
            ctx.read_response(crate::folder_tree::FolderTree::keyboard_id())
        );
        assert!(!app.gallery.has_item_focus());
    }

    #[test]
    fn gallery_display_shortcuts_follow_context_and_configured_bindings() {
        use crate::{
            gallery::Context,
            shortcuts::{Action, Binding},
        };
        let (temp, mut app, _, _) = quality_fixture();
        app.config.folder_recursive = false;
        app.gallery
            .set_folder_options(Some(temp.path().to_path_buf()), false);
        app.gallery.restore_show_names(false);
        let (send, commands) = std::sync::mpsc::channel();
        app.library.tx = send;
        let ctx = app.ctx.clone();
        let press = |app: &mut Viewer, key, text_focus| {
            let mut text = String::new();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events: [true, false]
                        .map(|pressed| egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        })
                        .to_vec(),
                    ..Default::default()
                },
                |ui| {
                    if text_focus {
                        ui.text_edit_singleline(&mut text).request_focus();
                        assert!(ui.ctx().text_edit_focused());
                    }
                    app.keyboard(ui.ctx());
                },
            );
            output.textures_delta.clear();
            if text_focus {
                ctx.memory_mut(|memory| memory.surrender_focus(memory.focused().unwrap()));
            }
        };
        app.gallery.expanded = false;
        press(&mut app, egui::Key::N, false);
        press(&mut app, egui::Key::P, false);
        assert!(!app.gallery.show_names() && !app.config.folder_recursive);

        app.gallery.expanded = true;
        for context in [Context::Favorites, Context::Slideshow, Context::Playback] {
            app.gallery.context = context;
            press(&mut app, egui::Key::N, false);
            assert!(app.gallery.show_names());
            press(&mut app, egui::Key::N, false);
            assert!(!app.gallery.show_names());
            press(&mut app, egui::Key::P, false);
            assert!(!app.config.folder_recursive);
        }
        app.gallery.context = Context::Folder;
        press(&mut app, egui::Key::N, true);
        press(&mut app, egui::Key::P, true);
        assert!(!app.gallery.show_names() && !app.config.folder_recursive);

        press(&mut app, egui::Key::N, false);
        assert!(app.gallery.show_names());
        press(&mut app, egui::Key::P, false);
        assert!(app.config.folder_recursive);
        let (_, Command::GalleryGuarded(open, _)) = commands.try_recv().unwrap() else {
            panic!("expected a guarded folder reload");
        };
        assert!(matches!(
            *open,
            Command::OpenFolder { root, recursive: true, .. } if root == temp.path()
        ));

        app.config.shortcuts.insert(
            Action::GalleryRecursive,
            vec![Binding {
                key: "F8".into(),
                ..Default::default()
            }],
        );
        press(&mut app, egui::Key::P, false);
        assert!(app.config.folder_recursive);
        press(&mut app, egui::Key::F8, false);
        assert!(!app.config.folder_recursive);
    }

    #[test]
    fn focused_grid_parent_shortcut_opens_active_parent_and_obeys_overrides_and_privacy() {
        use crate::shortcuts::{Action, Binding};
        let (temp, mut app, _, _) = quality_fixture();
        let parent = temp.path().canonicalize().unwrap();
        let child = parent.join("child");
        std::fs::create_dir(&child).unwrap();
        let child = child.canonicalize().unwrap();
        app.config.reduce_motion = true;
        app.ui_collection = crate::gallery::Context::Folder;
        app.gallery =
            crate::gallery::State::visual_fixture(&app.ctx, app.policy.clone(), child.clone());
        app.gallery.set_folder_options(Some(child.clone()), false);
        app.path = Some(child.join("photo.jpg"));
        let ctx = app.ctx.clone();
        let frame = |app: &mut Viewer, key: Option<egui::Key>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 800.0),
                    )),
                    events: key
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
                        .collect(),
                    ..Default::default()
                },
                |ui| {
                    app.keyboard(ui.ctx());
                    app.gallery.show(
                        ui.ctx(),
                        &app.policy,
                        app.path.clone(),
                        true,
                        false,
                        ui.ctx().content_rect(),
                        true,
                    );
                },
            );
            output.textures_delta.clear();
        };
        for _ in 0..3 {
            frame(&mut app, None);
        }
        assert!(app.gallery.has_item_focus());
        frame(&mut app, Some(egui::Key::Backspace));
        assert_eq!(
            app.gallery.folder_root(),
            Some(parent.clone()),
            "default Backspace opens parent"
        );
        app.gallery =
            crate::gallery::State::visual_fixture(&app.ctx, app.policy.clone(), child.clone());
        app.gallery.set_folder_options(Some(child.clone()), false);
        for _ in 0..3 {
            frame(&mut app, None);
        }
        assert!(app.gallery.has_item_focus());
        app.config.shortcuts.insert(
            Action::ParentFolder,
            vec![Binding {
                key: "P".into(),
                ..Default::default()
            }],
        );
        frame(&mut app, Some(egui::Key::Backspace));
        assert_eq!(app.gallery.folder_root(), Some(child.clone()));
        app.policy.write().unwrap().folders = vec![parent.clone()];
        frame(&mut app, Some(egui::Key::P));
        assert_eq!(app.gallery.folder_root(), Some(child.clone()));
        app.policy.write().unwrap().folders.clear();
        frame(&mut app, Some(egui::Key::P));
        assert_eq!(app.gallery.folder_root(), Some(parent));
    }

    #[test]
    fn detail_backspace_opens_grid_and_explicit_bindings_take_precedence() {
        use crate::shortcuts::{Action, Binding};
        let (temp, mut app, _, _) = quality_fixture();
        let root = temp.path().canonicalize().unwrap();
        app.path = Some(root.join("photo.jpg"));
        app.gallery.expanded = false;
        let ctx = app.ctx.clone();
        let key = |app: &mut Viewer, key| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events: [true, false]
                        .map(|pressed| egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        })
                        .to_vec(),
                    ..Default::default()
                },
                |ui| app.keyboard(ui.ctx()),
            );
            output.textures_delta.clear();
        };
        key(&mut app, egui::Key::Backspace);
        assert!(app.gallery.expanded);
        key(&mut app, egui::Key::Backspace);
        assert!(
            app.gallery.expanded,
            "Backspace must not toggle back to detail"
        );
        key(&mut app, egui::Key::G);
        assert!(!app.gallery.expanded, "G remains a toggle");
        let control = egui::Id::unique("focused-detail-control");
        ctx.memory_mut(|memory| memory.request_focus(control));
        key(&mut app, egui::Key::Enter);
        assert!(
            !app.gallery.expanded,
            "Enter belongs to the focused control"
        );
        ctx.memory_mut(|memory| memory.surrender_focus(control));
        key(&mut app, egui::Key::Enter);
        assert!(app.gallery.expanded, "Enter opens the grid from detail");
        key(&mut app, egui::Key::G);
        app.config.shortcuts.insert(
            Action::Activate,
            vec![Binding {
                key: "F8".into(),
                ..Default::default()
            }],
        );
        key(&mut app, egui::Key::Enter);
        assert!(!app.gallery.expanded, "the Activate binding was reassigned");
        key(&mut app, egui::Key::F8);
        assert!(
            app.gallery.expanded,
            "detail uses the configured Activate binding"
        );
        key(&mut app, egui::Key::G);
        app.config.shortcuts.clear();
        app.dialog = Dialog::PhotoInfo;
        key(&mut app, egui::Key::Backspace);
        assert!(
            app.gallery.expanded,
            "Backspace opens the grid while Info remains open"
        );
        assert!(app.dialog == Dialog::PhotoInfo);
        key(&mut app, egui::Key::Backspace);
        assert!(
            app.gallery.expanded,
            "Backspace remains one-way with Info open"
        );
        key(&mut app, egui::Key::G);
        assert!(!app.gallery.expanded && app.dialog == Dialog::PhotoInfo);
        app.config.shortcuts.insert(
            Action::Overlay,
            vec![Binding {
                key: "Backspace".into(),
                ..Default::default()
            }],
        );
        let previous_overlay = app.overlay;
        key(&mut app, egui::Key::Backspace);
        assert!(!app.gallery.expanded);
        assert_ne!(
            app.overlay, previous_overlay,
            "explicit binding owns Backspace"
        );
        app.config.shortcuts.clear();
        app.config.shortcuts.insert(
            Action::ParentFolder,
            vec![Binding {
                key: "Backspace".into(),
                ..Default::default()
            }],
        );
        key(&mut app, egui::Key::Backspace);
        assert!(
            !app.gallery.expanded,
            "explicit ParentFolder assignment also owns the key"
        );
    }

    #[test]
    fn grid_up_and_header_down_use_nearest_controls() {
        let (temp, mut app, _, _) = quality_fixture();
        let root = temp.path().canonicalize().unwrap();
        app.config.reduce_motion = true;
        app.overlay = true;
        app.ui_collection = crate::gallery::Context::Folder;
        app.gallery =
            crate::gallery::State::visual_fixture(&app.ctx, app.policy.clone(), root.clone());
        app.gallery.close_folder_tree();
        app.path = Some(root.join("photo.jpg"));
        let ctx = app.ctx.clone();
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
        let frame = |app: &mut Viewer, key: Option<egui::Key>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events: key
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
                        .collect(),
                    ..Default::default()
                },
                |ui| {
                    app.keyboard(ui.ctx());
                    app.native_header(ui.ctx(), bounds, true);
                    app.gallery.show(
                        ui.ctx(),
                        &app.policy,
                        app.path.clone(),
                        true,
                        false,
                        egui::Rect::from_min_max(egui::pos2(0.0, 80.0), bounds.max),
                        true,
                    );
                },
            );
            output.textures_delta.clear();
        };
        for _ in 0..4 {
            frame(&mut app, None);
        }
        assert!(app.gallery.has_item_focus());
        frame(&mut app, Some(egui::Key::ArrowUp));
        assert!(
            app.gallery.has_header_focus(&ctx),
            "grid Up enters its nearest header control"
        );
        let control_x = ctx
            .read_response(ctx.memory(|m| m.focused()).unwrap())
            .unwrap()
            .rect
            .center()
            .x;
        let ids: Vec<egui::Id> = ctx.data(|d| {
            d.get_temp(egui::Id::unique("header-keyboard-buttons"))
                .unwrap()
        });
        let nearest = ids
            .into_iter()
            .filter_map(|id| ctx.read_response(id))
            .min_by(|a, b| {
                (a.rect.center().x - control_x)
                    .abs()
                    .total_cmp(&(b.rect.center().x - control_x).abs())
            })
            .unwrap()
            .id;
        frame(&mut app, Some(egui::Key::ArrowUp));
        assert_eq!(ctx.memory(|m| m.focused()), Some(nearest));
        frame(&mut app, Some(egui::Key::ArrowDown));
        assert!(
            app.gallery.has_header_focus(&ctx),
            "toolbar Down enters nearest grid control"
        );
        for _ in 0..4 {
            frame(&mut app, Some(egui::Key::ArrowDown));
            if app.gallery.has_item_focus() {
                break;
            }
        }
        frame(&mut app, None);
        assert!(app.gallery.has_item_focus());
        app.gallery.toggle_folder_tree(&ctx, &app.policy);
        for _ in 0..3 {
            frame(&mut app, None);
        }
        let ids: Vec<egui::Id> = ctx.data(|d| {
            d.get_temp(egui::Id::unique("header-keyboard-buttons"))
                .unwrap()
        });
        let leftmost = ids
            .into_iter()
            .filter_map(|id| ctx.read_response(id))
            .min_by(|a, b| a.rect.center().x.total_cmp(&b.rect.center().x))
            .unwrap()
            .id;
        ctx.memory_mut(|m| m.request_focus(leftmost));
        frame(&mut app, None);
        frame(&mut app, Some(egui::Key::ArrowDown));
        assert!(
            app.gallery.has_tree_focus(&ctx),
            "header above drawer enters drawer"
        );
        frame(&mut app, Some(egui::Key::ArrowUp));
        assert!(chrome::header_has_focus(&ctx), "drawer top exits to header");
    }

    #[test]
    fn f4_focuses_folder_tree_and_arrows_do_not_move_grid() {
        let (temp, mut app, _, _) = quality_fixture();
        let root = temp.path().canonicalize().unwrap();
        app.config.reduce_motion = true;
        app.ui_collection = crate::gallery::Context::Folder;
        app.gallery =
            crate::gallery::State::visual_fixture(&app.ctx, app.policy.clone(), root.clone());
        app.gallery.set_folder_options(Some(root.clone()), false);
        app.gallery.close_folder_tree();
        app.path = Some(root.join("photo.jpg"));
        let ctx = app.ctx.clone();
        let frame = |app: &mut Viewer, key: Option<egui::Key>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 800.0),
                    )),
                    events: key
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
                        .collect(),
                    ..Default::default()
                },
                |ui| {
                    app.keyboard(ui.ctx());
                    app.gallery.show(
                        ui.ctx(),
                        &app.policy,
                        app.path.clone(),
                        true,
                        false,
                        ui.ctx().content_rect(),
                        false,
                    );
                },
            );
            output.textures_delta.clear();
        };
        for _ in 0..2 {
            frame(&mut app, None);
        }
        frame(&mut app, Some(egui::Key::F4));
        frame(&mut app, None);
        assert!(app.gallery.has_open_folder_tree());
        assert!(app.gallery.has_tree_focus(&ctx));
        frame(&mut app, Some(egui::Key::ArrowRight));
        frame(&mut app, None);
        assert!(!app.gallery.has_tree_focus(&ctx));
        assert!(app.gallery.has_item_focus());
        frame(&mut app, Some(egui::Key::ArrowLeft));
        assert!(
            app.gallery.has_tree_focus(&ctx),
            "first-column Left returns to drawer"
        );
        app.gallery.request_tree_focus(&ctx);
        frame(&mut app, None);
        frame(&mut app, Some(egui::Key::ArrowUp));
        let parent = ctx.memory(|m| m.focused());
        frame(&mut app, Some(egui::Key::ArrowUp));
        assert_eq!(
            ctx.memory(|m| m.focused()),
            Some(egui::Id::unique("folder-path-input"))
        );
        assert!(ctx.text_edit_focused());
        frame(&mut app, Some(egui::Key::ArrowUp));
        assert_ne!(
            ctx.memory(|m| m.focused()),
            Some(egui::Id::unique("folder-path-input"))
        );
        assert_ne!(ctx.memory(|m| m.focused()), parent);
        assert!(app.gallery.has_tree_focus(&ctx));
        frame(&mut app, Some(egui::Key::Space));
        assert!(
            !app.playing,
            "drawer buttons own Space before slideshow playback"
        );
    }

    #[test]
    fn arrow_then_pending_gallery_keeps_keyboard_focus_after_async_page_and_fade() {
        for fullscreen in [false, true] {
            let (temp, mut app, _, _) = quality_fixture();
            let root = temp.path().canonicalize().unwrap();
            let paths = Arc::new(
                (0..4)
                    .map(|n| {
                        let path = root.join(format!("{n}.jpg"));
                        std::fs::write(&path, b"fixture").unwrap();
                        path
                    })
                    .collect::<Vec<_>>(),
            );
            let (tx, commands) = mpsc::channel();
            app.library.tx = tx;
            app.view = Some(crate::library::View {
                playback_warning: None,
                source_progress: vec![],
                path: Some(paths[0].clone()),
                next: vec![],
                total: 4,
                collection_total: None,
                position: 0,
                root: root.clone(),
                catalog: false,
                mixed: false,
                forward_end: false,
                backward_end: false,
            });
            app.path = Some(paths[0].clone());
            app.gallery.context = crate::gallery::Context::Folder;
            app.gallery.sync_policy(&app.policy);
            app.gallery.set_folder_options(Some(root), false);
            app.gallery
                .set_source(crate::gallery::Source::Paths(paths.clone()));
            app.config.reduce_motion = false;
            app.config.fullscreen = fullscreen;
            let ctx = app.ctx.clone();
            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0));
            let time = std::cell::Cell::new(0.0);
            let frame = |app: &mut Viewer, key: Option<egui::Key>, fade: Option<bool>| {
                time.set(time.get() + 0.1);
                let events = key
                    .into_iter()
                    .flat_map(|key| {
                        [true, false].map(move |pressed| egui::Event::Key {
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
                        screen_rect: Some(bounds),
                        time: Some(time.get()),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        app.update_hover_panels(ui.ctx(), bounds);
                        app.keyboard(ui.ctx());
                        // Mirror the pending-open step in Viewer::ui after the library reply.
                        if app.gallery_open_pending && !app.busy && !app.gallery_dirty {
                            app.gallery_expand();
                        }
                        if app.gallery.expanded {
                            if let Some(disabled) = fade {
                                app.gallery.test_grid_fade(disabled);
                            }
                            app.gallery.show(
                                ui.ctx(),
                                &app.policy,
                                app.path.clone(),
                                false,
                                false,
                                bounds,
                                false,
                            );
                        }
                    },
                );
                out.textures_delta.clear();
            };
            frame(&mut app, Some(egui::Key::ArrowRight), None);
            assert!(matches!(commands.try_recv(), Ok((_, Command::Step(1)))));
            assert!(app.busy);
            frame(&mut app, Some(egui::Key::G), None);
            assert!(app.gallery_open_pending && app.gallery.expanded);
            assert!(
                app.gallery.source.is_none(),
                "old thumbnails must not remain visible"
            );
            frame(&mut app, Some(egui::Key::G), None);
            assert!(
                !app.gallery.expanded && !app.gallery_open_pending,
                "closing the loading gallery cancels its pending open"
            );
            app.busy = false;
            frame(&mut app, None, None);
            assert!(
                !app.gallery.expanded,
                "late completion must not reopen the gallery"
            );
            app.busy = true;
            frame(&mut app, Some(egui::Key::G), None);
            assert!(app.gallery_open_pending && app.gallery.expanded);
            app.busy = false;
            app.path = Some(paths[1].clone());
            app.gallery
                .set_source(crate::gallery::Source::Paths(paths.clone()));
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                frame(&mut app, None, Some(true));
                if app.gallery.test_grid_page_ready() {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "gallery page worker did not reply"
                );
                std::thread::yield_now();
            }
            for _ in 0..2 {
                frame(&mut app, None, Some(true));
                assert!(app.gallery.test_grid_focus_pending());
            }
            for _ in 0..6 {
                frame(&mut app, None, Some(false));
            }
            assert_eq!(app.gallery.selection, Some(1));
            assert!(app.gallery.has_item_focus());
            assert!(app.gallery.test_grid_glow_visible());
            frame(&mut app, Some(egui::Key::ArrowRight), Some(false));
            assert_eq!(app.gallery.selection, Some(2));
        }
    }

    #[test]
    fn info_panel_f6_crosses_photo_and_gallery_panes_in_full_viewer() {
        let (temp, mut app, _, _) = quality_fixture();
        let photo = temp.path().join("demo.png");
        std::fs::write(&photo, b"synthetic").unwrap();
        set_fixture_photo(&mut app, photo.clone());
        app.config.reduce_motion = true;
        app.dialog = Dialog::PhotoInfo;
        app.overlay = true;
        app.ui_keyboard_focus = true;
        let ctx = app.ctx.clone();
        let mut native_frame = eframe::Frame::_new_kittest();
        let mut frame = |app: &mut Viewer, key: Option<(egui::Key, bool)>| {
            let modifiers = if key.is_some_and(|(_, shift)| shift) {
                egui::Modifiers::SHIFT
            } else {
                egui::Modifiers::NONE
            };
            let events = std::iter::once(egui::Event::ModifiersChanged(modifiers))
                .chain(key.into_iter().flat_map(|(key, shift)| {
                    [true, false].map(move |pressed| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: if shift {
                            egui::Modifiers::SHIFT
                        } else {
                            egui::Modifiers::NONE
                        },
                    })
                }))
                .collect();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 800.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| eframe::App::ui(app, ui, &mut native_frame),
            );
            output.textures_delta.clear();
        };
        for _ in 0..4 {
            frame(&mut app, None);
        }
        let pane =
            |n| crate::keyboard_navigation::pane_ids(&ctx, crate::keyboard_navigation::PHOTO, n);
        let header = pane(0);
        let info = pane(3);
        assert!(
            !header.is_empty() && !info.is_empty(),
            "actual header and info controls must register"
        );
        crate::keyboard_navigation::focus(&ctx, header[0]);
        frame(&mut app, None);
        let expected: Vec<_> = (1..=3).filter_map(|n| pane(n).first().copied()).collect();
        assert!(expected.contains(&info[0]), "info pane must be reachable");
        for target in expected {
            frame(&mut app, Some((egui::Key::F6, false)));
            assert_eq!(ctx.memory(|m| m.focused()), Some(target));
        }
        assert!(app.dialog == Dialog::PhotoInfo);

        app.gallery.context = crate::gallery::Context::Favorites;
        app.gallery
            .set_source(crate::gallery::Source::Favorites(Arc::new(vec![photo])));
        app.gallery.expanded = true;
        app.gallery.request_grid_focus();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !app.gallery.has_item_focus() && Instant::now() < deadline {
            frame(&mut app, None);
            std::thread::yield_now();
        }
        assert!(app.gallery.has_item_focus(), "actual grid must own focus");
        frame(&mut app, Some((egui::Key::F6, false)));
        assert_eq!(ctx.memory(|m| m.focused()), Some(info[0]), "grid to info");
        frame(&mut app, Some((egui::Key::F6, false)));
        assert!(
            pane(0).contains(&ctx.memory(|m| m.focused()).unwrap()),
            "info to header"
        );
        frame(&mut app, Some((egui::Key::F6, true)));
        assert_eq!(
            ctx.memory(|m| m.focused()),
            Some(info[0]),
            "reverse header to info"
        );
        assert!(app.dialog == Dialog::PhotoInfo);
    }

    #[test]
    fn gallery_shortcut_reclaims_focus_after_header_navigation() {
        let (_temp, mut app, _, _) = quality_fixture();
        let ctx = app.ctx.clone();
        let paths = Arc::new(vec![PathBuf::from("a.jpg"), PathBuf::from("b.jpg")]);
        app.path = Some(paths[0].clone());
        app.gallery.context = crate::gallery::Context::Favorites;
        app.gallery.sync_policy(&app.policy);
        app.gallery
            .set_source(crate::gallery::Source::Favorites(paths));
        let frame = |app: &mut Viewer, key: Option<egui::Key>, focus_header: bool| {
            let events = key
                .map(|key| {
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
                    let header = ui.button("Header");
                    if focus_header {
                        header.request_focus();
                    }
                    app.update_hover_panels(ui.ctx(), ui.ctx().content_rect());
                    app.keyboard(ui.ctx());
                    app.gallery.show(
                        ui.ctx(),
                        &app.policy,
                        app.path.clone(),
                        true,
                        false,
                        ui.ctx().content_rect(),
                        false,
                    );
                },
            );
            output.textures_delta.clear();
        };
        frame(&mut app, Some(egui::Key::Tab), true);
        assert!(app.ui_keyboard_focus);
        frame(&mut app, Some(egui::Key::G), false);
        assert!(
            app.gallery.expanded,
            "G should open the gallery from header focus"
        );
        for _ in 0..3 {
            frame(&mut app, None, false);
        }
        assert!(app.gallery.has_item_focus());
        frame(&mut app, Some(egui::Key::ArrowRight), false);
        assert_eq!(app.gallery.selection, Some(1));
        frame(&mut app, Some(egui::Key::G), false);
        assert!(!app.gallery.expanded);
        frame(&mut app, Some(egui::Key::G), false);
        for _ in 0..3 {
            frame(&mut app, None, false);
        }
        assert!(app.gallery.expanded && app.gallery.has_item_focus());
        frame(&mut app, Some(egui::Key::ArrowRight), false);
        assert_eq!(app.gallery.selection, Some(1));
    }

    #[test]
    fn gallery_reopening_reuses_folder_snapshot_until_root_or_policy_changes() {
        let (temp, mut viewer, _, _) = quality_fixture();
        let root = temp.path().to_path_buf();
        let current = root.join("photo.jpg");
        viewer.path = Some(current.clone());
        viewer.view = Some(crate::library::View {
            playback_warning: None,
            source_progress: vec![],
            path: Some(current.clone()),
            next: vec![],
            total: 1,
            collection_total: None,
            position: 0,
            root: root.clone(),
            catalog: false,
            mixed: false,
            forward_end: false,
            backward_end: false,
        });
        viewer.gallery.sync_policy(&viewer.policy);
        viewer.gallery.context = crate::gallery::Context::Folder;
        viewer.gallery.set_folder_options(Some(root.clone()), true);
        let paths = Arc::new(vec![current]);
        viewer
            .gallery
            .set_source(crate::gallery::Source::Paths(paths.clone()));
        let generation = viewer.gallery.generation;
        viewer.gallery_expand();
        assert_eq!(viewer.gallery.generation, generation);
        assert!(matches!(&viewer.gallery.source,
            Some(crate::gallery::Source::Paths(reused)) if Arc::ptr_eq(reused, &paths)));

        viewer.gallery.expanded = false;
        viewer.policy.write().unwrap().folders = vec![root.clone()];
        viewer.gallery_expand();
        assert!(viewer.gallery.generation > generation);
        assert!(
            viewer.gallery.source.is_none(),
            "policy change must discard reusable pixels and source"
        );

        viewer.policy.write().unwrap().folders.clear();
        viewer.gallery.sync_policy(&viewer.policy);
        viewer
            .gallery
            .set_source(crate::gallery::Source::Paths(paths));
        viewer
            .gallery
            .set_folder_options(Some(root.join("other")), false);
        let generation = viewer.gallery.generation;
        viewer.gallery_expand();
        assert!(
            viewer.gallery.generation > generation,
            "a different root must get a new snapshot"
        );
    }

    #[test]
    fn different_photo_request_detaches_current_decode_until_ready() {
        let (temp, mut viewer, commands, _) = quality_fixture();
        set_fixture_photo(&mut viewer, temp.path().join("old.jpg"));
        viewer.request(temp.path().join("new.jpg"), vec![]);
        assert!(matches!(commands.try_recv(), Ok(media::Command::Load(_))));
        assert!(
            viewer.photo.is_none() && viewer.texture.is_none() && viewer.displayed_pixels.is_none()
        );
        assert!(viewer.displayed_path.is_none() && viewer.pending_previous.is_some());
        assert_eq!(
            empty_canvas_state(
                viewer.content_requested,
                viewer.busy,
                viewer.photo_in_flight
            ),
            EmptyCanvas::Loading
        );
    }

    #[test]
    fn deleting_during_load_is_ignored_and_stale_media_cannot_replace_current() {
        let (temp, mut viewer, commands, ready) = quality_fixture();
        let old = temp.path().join("old.png");
        let new = temp.path().join("new.png");
        set_fixture_photo(&mut viewer, old.clone());
        viewer.request(new.clone(), vec![]);
        let _ = commands.try_recv().unwrap();
        let current_id = viewer.photo_request;
        viewer.delete_photo();
        assert!(
            !viewer.delete_pending,
            "delete must not stage the photo while loading"
        );
        ready
            .send(media::Ready {
                authorization: privacy::authorize_worker(&viewer.policy, &old),
                id: current_id - 1,
                path: old,
                photo: Ok(fixture_photo(false)),
            })
            .unwrap();
        viewer.drain();
        assert!(viewer.photo_in_flight && viewer.photo.is_none());
        ready
            .send(media::Ready {
                authorization: privacy::authorize_worker(&viewer.policy, &new),
                id: current_id,
                path: new.clone(),
                photo: Ok(fixture_photo(false)),
            })
            .unwrap();
        viewer.drain();
        assert!(!viewer.photo_in_flight && !viewer.busy);
        assert_eq!(viewer.displayed_path.as_ref(), Some(&new));
    }

    #[test]
    fn current_media_reply_rejected_by_new_privacy_policy_stops_spinner() {
        let (temp, mut viewer, commands, ready) = quality_fixture();
        let path = temp.path().join("photo.jpg");
        std::fs::write(&path, b"fixture").unwrap();
        viewer.request(path.clone(), vec![]);
        assert!(matches!(
            commands.try_recv().unwrap(),
            media::Command::Load(_)
        ));
        let id = viewer.photo_request;
        *viewer.policy.write().unwrap() = privacy::PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![temp.path().to_path_buf()],
            unlocked: false,
        };
        ready
            .send(media::Ready {
                authorization: privacy::authorize_worker(&viewer.policy, &path),
                id,
                path,
                photo: Ok(fixture_photo(false)),
            })
            .unwrap();
        viewer.drain();
        assert!(!viewer.photo_in_flight && !viewer.busy);
        assert!(viewer.photo.is_none() && viewer.path.is_none());
        assert_eq!(viewer.status, "Položka je zamčená nebo nedostupná");
    }

    #[cfg(unix)]
    #[test]
    fn confirming_legacy_location_does_not_invalidate_a_ready_public_photo() {
        let (temp, mut viewer, commands, ready) = quality_fixture();
        let protected = temp.path().join("private");
        let path = temp.path().join("photo.jpg");
        std::fs::create_dir(&protected).unwrap();
        std::fs::write(&path, b"fixture").unwrap();
        let protected = privacy::validate_directory(&protected).unwrap();
        viewer.config.privacy.protected_folders = vec![protected.clone()];
        viewer.unlocked = false;
        *viewer.policy.write().unwrap() = privacy::snapshot(&viewer.config.privacy, false);
        viewer.request(path.clone(), vec![]);
        assert!(matches!(
            commands.try_recv().unwrap(),
            media::Command::Load(_)
        ));
        ready
            .send(media::Ready {
                authorization: privacy::authorize_worker(&viewer.policy, &path),
                id: viewer.photo_request,
                path: path.clone(),
                photo: Ok(fixture_photo(false)),
            })
            .unwrap();
        viewer
            .send
            .send(Event::PrivateLocationsConfirmed {
                profile: viewer.settings_path.clone(),
                roots: vec![protected.clone()],
                confirmed: vec![protected.clone()],
            })
            .unwrap();
        viewer.drain();
        assert_eq!(viewer.config.privacy.canonical_locations, vec![protected]);
        assert_eq!(viewer.displayed_path.as_ref(), Some(&path));
        assert!(!viewer.dialog.is_unlock());
    }

    #[test]
    fn quick_navigation_keeps_old_frame_continuous_but_slow_and_grid_loads_do_not() {
        let (temp, mut viewer, commands, _) = quality_fixture();
        set_fixture_photo(&mut viewer, temp.path().join("old.jpg"));
        viewer.request(temp.path().join("new.jpg"), vec![]);
        assert!(commands.try_recv().is_ok());
        let ctx = viewer.ctx.clone();
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let paint = |viewer: &mut Viewer| {
            let mut painted = false;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                |ui| painted = viewer.paint_pending_photo(ui, bounds),
            );
            output.textures_delta.clear();
            painted
        };
        viewer.loading_started = Some(Instant::now());
        assert!(
            paint(&mut viewer),
            "fast load holds the outgoing frame instead of flashing black"
        );
        viewer.loading_started = Some(Instant::now() - Duration::from_millis(200));
        assert!(
            !paint(&mut viewer),
            "slow load must expose the black loading canvas"
        );
        viewer.request(temp.path().join("next.jpg"), vec![]);
        assert!(commands.try_recv().is_ok());
        assert!(
            !paint(&mut viewer),
            "a newer pending request must not restore the already hidden photo"
        );
        viewer.clear();
        viewer.request(temp.path().join("grid-pick.jpg"), vec![]);
        assert!(
            !paint(&mut viewer),
            "a gallery pick must never expose a previous photo"
        );
    }

    #[test]
    fn delayed_photo_does_not_reintroduce_old_frame() {
        let (temp, mut viewer, commands, ready) = quality_fixture();
        let path = temp.path().join("new.jpg");
        set_fixture_photo(&mut viewer, temp.path().join("old.jpg"));
        viewer.config.reduce_motion = false;
        viewer.config.animate_opening = true;
        viewer.request(path.clone(), vec![]);
        let request = match commands.try_recv().unwrap() {
            media::Command::Load(r) => r,
            _ => panic!("expected load"),
        };
        viewer.loading_started = Some(Instant::now() - Duration::from_millis(200));
        ready
            .send(media::Ready {
                authorization: privacy::authorize_worker(&viewer.policy, &path),
                id: request.id,
                path,
                photo: Ok(fixture_photo(false)),
            })
            .unwrap();
        viewer.drain();
        assert!(viewer.pending_previous.is_none());
        assert!(
            viewer
                .transition
                .as_ref()
                .is_none_or(|transition| transition.previous.is_none())
        );
    }

    #[test]
    fn cancelling_crop_preserves_pan_and_retries_quality_for_the_new_load() {
        let (temp, mut viewer, commands, ready) = quality_fixture();
        let path = temp.path().join("photo.jpg");
        set_fixture_photo(&mut viewer, path.clone());
        viewer.fit = false;
        viewer.pan = egui::vec2(12.0, 18.0);
        viewer.quality_attempted = true;
        viewer.begin_crop();
        assert!(matches!(
            commands.try_recv().unwrap(),
            media::Command::LoadOriginal(_)
        ));
        viewer.cancel_crop(true);
        let media::Command::LoadFresh(request) = commands.try_recv().unwrap() else {
            panic!("expected fresh load");
        };
        ready
            .send(media::Ready {
                authorization: privacy::authorize_worker(&viewer.policy, &path),
                id: request.id,
                path,
                photo: Ok(fixture_photo(true)),
            })
            .unwrap();
        viewer.drain();
        assert_eq!(viewer.pan, egui::vec2(12.0, 18.0));
        viewer.request_high_quality_if_needed();
        assert!(matches!(
            commands.try_recv().unwrap(),
            media::Command::LoadHighQuality(_)
        ));
    }

    #[test]
    fn quality_upgrade_keeps_preview_and_view_and_does_not_retry_failure() {
        let (temp, mut viewer, commands, ready) = quality_fixture();
        let path = temp.path().join("photo.jpg");
        set_fixture_photo(&mut viewer, path.clone());
        viewer.request_high_quality_if_needed();
        assert!(
            commands.try_recv().is_err(),
            "fit must not request an upgrade"
        );
        viewer.fit = false;
        viewer.zoom = 1.0;
        viewer.pan = egui::vec2(12.0, 18.0);
        viewer.request_high_quality_if_needed();
        let request = match commands.try_recv().unwrap() {
            media::Command::LoadHighQuality(r) => r,
            _ => panic!("expected high quality"),
        };
        assert!(viewer.texture.is_some() && viewer.photo.is_some());
        viewer.transition = Some(ImageTransition {
            elapsed: Duration::from_millis(32),
            queued_frame: 0,
            last_frame: Some(1),
            last_visible_at: Some(Instant::now()),
            style: TransitionStyle::None,
            opening: true,
            direction: 1,
            previous: None,
        });
        ready
            .send(media::Ready {
                authorization: privacy::authorize_worker(&viewer.policy, &path),
                id: request.id,
                path: path.clone(),
                photo: Ok(fixture_photo(false)),
            })
            .unwrap();
        viewer.drain();
        assert_eq!(viewer.pan, egui::vec2(12.0, 18.0));
        assert_eq!(viewer.zoom, 1.0);
        assert!(!viewer.fit);
        assert_eq!(
            viewer.transition.as_ref().unwrap().elapsed(),
            Duration::from_millis(32)
        );
        assert!(!viewer.photo.as_ref().unwrap().reduced_preview);
        viewer.photo = Some(fixture_photo(true));
        viewer.quality_attempted = false;
        viewer.request_high_quality_if_needed();
        let request = match commands.try_recv().unwrap() {
            media::Command::LoadHighQuality(r) => r,
            _ => panic!("expected high quality"),
        };
        ready
            .send(media::Ready {
                authorization: privacy::authorize_worker(&viewer.policy, &path),
                id: request.id,
                path,
                photo: Err("quality failed".into()),
            })
            .unwrap();
        viewer.drain();
        assert!(viewer.texture.is_some() && viewer.photo.is_some());
        assert_eq!(viewer.status, "quality failed");
        viewer.request_high_quality_if_needed();
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn shuffle_status_tracks_each_reply_even_if_stale_or_failed() {
        let temp = tempfile::tempdir().unwrap();
        let policy = Arc::new(RwLock::new(privacy::PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        }));
        let media = media::Worker::start(policy.clone());
        let mut viewer = Viewer::new_in_context(
            egui::Context::default(),
            0,
            String::new(),
            None,
            false,
            Settings::default(),
            policy,
            media,
            temp.path().join("settings.json"),
        );
        let (tx, commands) = std::sync::mpsc::channel();
        let original_tx = std::mem::replace(&mut viewer.library.tx, tx);
        let (replies_tx, replies) = std::sync::mpsc::channel();
        let original_rx = std::mem::replace(&mut viewer.library.rx, replies);
        let source = SlideshowSource {
            root: temp.path().to_path_buf(),
            order: SlideshowOrder::Random,
            ..Default::default()
        };
        viewer.source_order(source.clone(), true);
        let first = viewer.generation;
        viewer.source_order(source, true);
        let second = viewer.generation;
        assert_eq!(viewer.pending_shuffles.len(), 2);
        replies_tx
            .send(crate::library::Reply {
                id: first,
                result: Ok(crate::library::View {
                    playback_warning: None,
                    source_progress: vec![],
                    path: None,
                    next: vec![],
                    total: 0,
                    collection_total: None,
                    position: 0,
                    root: PathBuf::new(),
                    catalog: false,
                    mixed: false,
                    forward_end: false,
                    backward_end: false,
                }),
            })
            .unwrap();
        viewer.drain();
        assert_eq!(
            viewer.pending_shuffles,
            vec![(temp.path().to_path_buf(), second)]
        );
        replies_tx
            .send(crate::library::Reply {
                id: second,
                result: Err("failed".into()),
            })
            .unwrap();
        viewer.drain();
        assert!(viewer.pending_shuffles.is_empty());
        assert_eq!(viewer.status, "failed");
        viewer.library.tx = original_tx;
        viewer.library.rx = original_rx;
        drop(commands);
    }

    #[test]
    fn locked_slideshow_preview_recovers_when_a_public_source_is_added() {
        let temp = tempfile::tempdir().unwrap();
        let private = temp.path().join("private");
        let public = temp.path().join("public");
        for root in [&private, &public] {
            std::fs::create_dir(root).unwrap();
            std::fs::write(root.join("photo.jpg"), b"fixture").unwrap();
        }
        let settings = Settings {
            privacy: privacy::PrivacyConfig {
                protected_folders: vec![private.clone()],
                ..Default::default()
            },
            slideshow_sources: vec![SlideshowSource {
                root: private.clone(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
        let ctx = egui::Context::default();
        let mut viewer = Viewer::new_in_context(
            ctx.clone(),
            0,
            String::new(),
            None,
            false,
            settings,
            policy.clone(),
            media::Worker::start(policy.clone()),
            temp.path().join("settings.json"),
        );
        viewer.ui_collection = crate::gallery::Context::Slideshow;
        viewer.start_selected_slideshow(false);
        assert!(viewer.gallery.expanded && viewer.gallery.slideshow_locked(&policy));
        assert!(!viewer.playing && !viewer.busy);
        assert!(privacy::allows_worker(&policy, &public));
        viewer.add_source(public.clone());
        assert_eq!(viewer.pending_source_indexes.len(), 1);
        assert!(!viewer.gallery.slideshow_locked(&policy));
        let deadline = Instant::now() + Duration::from_secs(10);
        while !viewer.pending_source_indexes.is_empty() && Instant::now() < deadline {
            viewer.drain();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(viewer.pending_source_indexes.is_empty());
        assert!(viewer.gallery.expanded && viewer.gallery.is_prepared());
        assert!(!viewer.collection_active && viewer.path.is_none());
        assert!(
            viewer
                .source_progress
                .iter()
                .any(|row| same_folder(&row.root, &public) && row.total == Some(1))
        );
        assert!(crate::catalog::has_index(&public));
        assert!(!crate::catalog::has_index(&private));
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0));
        while viewer.gallery.selected_path().is_none() && Instant::now() < deadline {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                |ui| {
                    viewer
                        .gallery
                        .show(ui.ctx(), &policy, None, true, true, bounds, false);
                },
            );
            output.textures_delta.clear();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            viewer.gallery.selected_path(),
            Some(public.join("photo.jpg").canonicalize().unwrap().as_path())
        );
    }

    #[test]
    fn resetting_active_mixed_slideshow_rebuilds_prepared_gallery_and_restarts() {
        let temp = tempfile::tempdir().unwrap();
        let roots: Vec<_> = ["a", "b"]
            .into_iter()
            .map(|name| {
                let root = temp.path().join(name);
                std::fs::create_dir(&root).unwrap();
                for i in 0..3 {
                    std::fs::write(root.join(format!("{i}.jpg")), b"x").unwrap();
                }
                root.canonicalize().unwrap()
            })
            .collect();
        let policy = Arc::new(RwLock::new(privacy::PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        }));
        let media = media::Worker::start(policy.clone());
        let settings = Settings {
            slideshow_sources: roots
                .iter()
                .map(|root| SlideshowSource {
                    root: root.clone(),
                    weight: 1,
                    ..Default::default()
                })
                .collect(),
            ..Settings::default()
        };
        let mut viewer = Viewer::new_in_context(
            egui::Context::default(),
            0,
            String::new(),
            None,
            false,
            settings,
            policy.clone(),
            media,
            temp.path().join("settings.json"),
        );
        let wait = |viewer: &mut Viewer| {
            let deadline = Instant::now() + Duration::from_secs(10);
            while viewer.busy && Instant::now() < deadline {
                viewer.drain();
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(!viewer.busy, "library command timed out");
        };
        viewer.open_mixed();
        wait(&mut viewer);
        assert!(viewer.collection_active && viewer.view.as_ref().is_some_and(|v| v.mixed));
        viewer.command(Command::Step(1));
        wait(&mut viewer);
        viewer.ui_collection = crate::gallery::Context::Slideshow;
        viewer.gallery.context = crate::gallery::Context::Playback;
        viewer.gallery.expanded = true;
        viewer.playing = true;
        let old_photo = viewer.view.as_ref().unwrap().path.clone();
        for root in &roots {
            viewer.reset_source_position(root.clone());
            wait(&mut viewer);
            assert_eq!(viewer.view.as_ref().unwrap().path, old_photo);
        }
        assert!(!viewer.collection_active && !viewer.playing);
        assert!(matches!(
            viewer.gallery.context,
            crate::gallery::Context::Slideshow
        ));
        assert!(matches!(
            viewer.gallery.source,
            Some(crate::gallery::Source::Prepared(..))
        ));
        let prepared =
            crate::slideshow::MixedSlideshow::prepare(viewer.mix_sources(), &policy).unwrap();
        let first = prepared.preview(0, 0, &policy).unwrap().photos[0]
            .path
            .clone();
        viewer.config.slideshow_mode = SlideshowMode::Manual;
        viewer.dialog = Dialog::Slideshow;
        viewer.start_selected_slideshow(false);
        wait(&mut viewer);
        assert_eq!(viewer.view.as_ref().unwrap().path.as_ref(), Some(&first));
        assert!(viewer.dialog == Dialog::None && !viewer.gallery.expanded && !viewer.playing);
        viewer.user_set_playing(true);
        assert!(viewer.playing && viewer.config.slideshow_mode == SlideshowMode::Manual);
        viewer.user_set_playing(false);
        assert!(!viewer.playing && viewer.config.slideshow_mode == SlideshowMode::Manual);
        viewer.config.slideshow_mode = SlideshowMode::Automatic;
        viewer.dialog = Dialog::Slideshow;
        viewer.start_selected_slideshow(true);
        assert!(viewer.dialog == Dialog::None && viewer.playing);
    }

    #[test]
    fn favorites_picker_invalidates_old_requests_and_locked_collapsed_opens_grid() {
        for locked in [false, true] {
            let ctx = egui::Context::default();
            let temp = tempfile::tempdir().unwrap();
            let settings = Settings::default();
            let policy = Arc::new(RwLock::new(privacy::PrivacySnapshot {
                canonical_locations: Default::default(),
                epoch: 0,
                folders: if locked {
                    vec![temp.path().join("protected")]
                } else {
                    vec![]
                },
                unlocked: false,
            }));
            let media = media::Worker::start(policy.clone());
            let mut viewer = Viewer::new_in_context(
                ctx,
                0,
                String::new(),
                None,
                false,
                settings,
                policy,
                media,
                temp.path().join("settings.json"),
            );
            let (command_tx, commands) = std::sync::mpsc::channel();
            let original_tx = std::mem::replace(&mut viewer.library.tx, command_tx);
            let (reply_tx, replies) = std::sync::mpsc::channel();
            let original_rx = std::mem::replace(&mut viewer.library.rx, replies);
            viewer.gallery.expanded = !locked;
            viewer.generation = 42;
            viewer.photo_request = 17;
            viewer.photo_in_flight = true;
            viewer.busy = true;
            viewer.gallery_dirty = true;
            viewer.displayed_path = Some(temp.path().join("displayed.png"));
            viewer.path = Some(temp.path().join("old-inflight.png"));
            viewer.choose_collection(crate::gallery::Context::Favorites);
            assert!(viewer.content_requested);
            assert!(viewer.gallery.expanded);
            assert!(viewer.gallery.context == crate::gallery::Context::Favorites);
            assert_eq!(viewer.generation, 43);
            assert_eq!(viewer.photo_request, 18);
            assert!(!viewer.photo_in_flight && !viewer.busy && !viewer.gallery_dirty);
            assert_eq!(viewer.path, viewer.displayed_path);
            assert!(commands.try_recv().is_err());
            if locked {
                assert_eq!(viewer.status, "Vyberte oblíbenou fotografii");
            }
            let status = viewer.status.clone();
            reply_tx
                .send(crate::library::Reply {
                    id: 42,
                    result: Err("old library result".into()),
                })
                .unwrap();
            viewer.drain();
            assert_eq!(viewer.status, status);
            assert_eq!(viewer.photo_request, 18);
            viewer.library.tx = original_tx;
            viewer.library.rx = original_rx;
        }
    }

    #[test]
    fn canceling_photo_request_clears_progress_without_returning_to_welcome() {
        let ctx = egui::Context::default();
        let temp = tempfile::tempdir().unwrap();
        let settings = Settings::default();
        let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
        let media = media::Worker::start(policy.clone());
        let mut viewer = Viewer::new_in_context(
            ctx,
            0,
            String::new(),
            None,
            false,
            settings,
            policy,
            media,
            temp.path().join("settings.json"),
        );
        assert_eq!(
            empty_canvas_state(
                viewer.content_requested,
                viewer.busy,
                viewer.photo_in_flight
            ),
            EmptyCanvas::Welcome
        );
        viewer.content_requested = true;
        viewer.photo_in_flight = true;
        viewer.busy = false;
        viewer.loading_started = Some(Instant::now());
        assert_eq!(
            empty_canvas_state(
                viewer.content_requested,
                viewer.busy,
                viewer.photo_in_flight
            ),
            EmptyCanvas::Loading
        );
        viewer.clear();
        assert!(viewer.loading_started.is_none());
        assert_eq!(
            empty_canvas_state(
                viewer.content_requested,
                viewer.busy,
                viewer.photo_in_flight
            ),
            EmptyCanvas::Empty
        );
    }

    #[test]
    fn missing_photo_distinguishes_welcome_loading_and_completed_request() {
        assert_eq!(
            empty_canvas_state(false, false, false),
            EmptyCanvas::Welcome
        );
        assert_eq!(empty_canvas_state(true, true, false), EmptyCanvas::Loading);
        assert_eq!(empty_canvas_state(true, false, true), EmptyCanvas::Loading);
        assert_eq!(empty_canvas_state(true, false, false), EmptyCanvas::Empty);
    }

    #[test]
    fn panel_popup_is_raised_above_panel_and_gallery() {
        let ctx = egui::Context::default();
        let gallery = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("test-gallery"));
        let panel = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("test-panel"));
        let popup = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("test-popup"));
        for _ in 0..3 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                let ctx = ui.ctx();
                for layer in [gallery, panel, popup] {
                    egui::Area::new(layer.id)
                        .order(layer.order)
                        .show(ctx, |ui| {
                            ui.label("layer");
                        });
                }
                egui::Popup::open_id(ctx, popup.id);
                ctx.move_to_top(gallery);
                ctx.move_to_top(panel);
                super::raise_open_popups(ctx);
            });
            output.textures_delta.clear();
        }
        let layers = ctx.memory(|memory| memory.layer_ids().collect::<Vec<_>>());
        let position = |layer| layers.iter().position(|id| *id == layer).unwrap();
        assert!(position(gallery) < position(panel));
        assert!(position(panel) < position(popup));
    }

    use super::*;
    #[test]
    fn deletion_notice_centers_button_against_wrapped_and_single_line_text() {
        for width in [320.0, 1000.0] {
            let (_temp, mut app, _commands, _ready) = quality_fixture();
            app.config.reduce_motion = true;
            app.delete_notices.push(DeleteNotice {
                id: 1,
                path: PathBuf::from(r"C:\Synthetic\photo.jpg"),
                expires: Instant::now() + Duration::from_secs(10),
                permanent: true,
                recycle_unavailable: true,
            });
            let ctx = app.ctx.clone();
            let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 600.0));
            for _ in 0..3 {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(rect),
                        ..Default::default()
                    },
                    |ui| {
                        app.delete_snackbar(ui.ctx());
                    },
                );
                output.textures_delta.clear();
            }
            let (label, button): (egui::Rect, egui::Rect) = ctx.data(|data| {
                data.get_temp(egui::Id::unique("test-delete-snackbar-items"))
                    .unwrap()
            });
            if width == 320.0 {
                assert!(
                    label.height() > button.height(),
                    "narrow notice must exercise wrapped text"
                );
            }
            assert!(
                (label.center().y - button.center().y).abs() < 1.0,
                "width={width}: label={label:?}, button={button:?}"
            );
        }
    }
    #[test]
    fn configured_shortcuts_dispatch_and_folder_panel_has_both_defaults() {
        use crate::shortcuts::{Action, Binding};
        let temp = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut config = Settings {
            fullscreen: false,
            ..Settings::default()
        };
        config.shortcuts.insert(
            Action::Fullscreen,
            vec![Binding {
                key: "F10".into(),
                ..Binding::default()
            }],
        );
        let policy = Arc::new(RwLock::new(privacy::snapshot(&config.privacy, false)));
        let media = media::Worker::start(policy.clone());
        let mut app = Viewer::new_in_context(
            ctx.clone(),
            0,
            String::new(),
            None,
            false,
            config,
            policy,
            media,
            temp.path().join("settings.json"),
        );
        let press = |app: &mut Viewer, key, modifiers| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 820.0),
                    )),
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
                |ui| app.keyboard(ui.ctx()),
            );
            out.textures_delta.clear();
        };
        for panel in [Dialog::Settings, Dialog::Slideshow] {
            app.dialog = panel;
            let mut text = String::new();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key: egui::Key::X,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |ui| {
                    ui.text_edit_singleline(&mut text).request_focus();
                    assert!(ui.ctx().text_edit_focused());
                    app.keyboard(ui.ctx());
                },
            );
            output.textures_delta.clear();
            assert!(app.dialog == panel);
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key: egui::Key::Escape,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |ui| {
                    ui.text_edit_singleline(&mut text).request_focus();
                    app.keyboard(ui.ctx());
                },
            );
            output.textures_delta.clear();
            assert!(app.dialog == Dialog::None);
            ctx.memory_mut(|memory| memory.surrender_focus(memory.focused().unwrap()));
        }
        for panel in [Dialog::Settings, Dialog::Slideshow] {
            app.dialog = panel;
            press(&mut app, egui::Key::Escape, egui::Modifiers::NONE);
            assert!(app.dialog == Dialog::None);
        }
        press(&mut app, egui::Key::F4, egui::Modifiers::NONE);
        assert!(app.gallery.expanded && app.gallery.has_open_folder_tree());
        press(&mut app, egui::Key::F4, egui::Modifiers::NONE);
        assert!(!app.gallery.has_open_folder_tree());
        press(&mut app, egui::Key::B, egui::Modifiers::CTRL);
        assert!(app.gallery.has_open_folder_tree());
        press(&mut app, egui::Key::F11, egui::Modifiers::NONE);
        assert!(
            !app.config.fullscreen,
            "removed default F11 must not dispatch"
        );
        press(&mut app, egui::Key::F10, egui::Modifiers::NONE);
        assert!(app.config.fullscreen);
        app.settings_writer.flush();
        assert!(temp.path().join("settings.json").exists());
        app.config.shortcuts.insert(
            Action::Fullscreen,
            vec![Binding {
                key: "T".into(),
                ..Binding::default()
            }],
        );
        let mut search = String::new();
        let mut output = ctx.run_ui(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: egui::Key::T,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| {
                ui.text_edit_singleline(&mut search).request_focus();
                assert!(ui.ctx().text_edit_focused());
                app.keyboard(ui.ctx());
                assert!(ui.ctx().input(|i| i.key_pressed(egui::Key::T)));
            },
        );
        output.textures_delta.clear();
        assert!(
            app.config.fullscreen,
            "typing must not invoke a remapped global action"
        );
    }

    #[test]
    fn native_side_panels_stay_below_header_and_inside_window() {
        for (width, height, fullscreen) in [
            (1280.0, 820.0, true),
            (760.0, 520.0, true),
            (760.0, 520.0, false),
            (1920.0, 1080.0, false),
            (1280.0, 4000.0, true),
            (1280.0, 4000.0, false),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let ctx = egui::Context::default();
            let config = Settings {
                fullscreen,
                slideshow_sources: vec![
                    crate::settings::SlideshowSource {
                        root: temp.path().join(
                            "Zdroj s velmi dlouhým názvem pro ověření zalamování a velikosti karty",
                        ),
                        ..Default::default()
                    },
                    crate::settings::SlideshowSource {
                        root: temp.path().join("Vypnutý zdroj"),
                        enabled: false,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            };
            let policy = Arc::new(RwLock::new(privacy::snapshot(&config.privacy, false)));
            let media = media::Worker::start(policy.clone());
            let mut app = Viewer::new_in_context(
                ctx.clone(),
                0,
                String::new(),
                None,
                false,
                config,
                policy,
                media,
                temp.path().join("profile/settings.json"),
            );
            for (dialog, category) in (0usize..6)
                .map(|c| (Dialog::Settings, c))
                .chain(std::iter::once((Dialog::Slideshow, 0)))
            {
                app.dialog = dialog;
                ctx.data_mut(|d| d.insert_temp(egui::Id::unique("settings-category"), category));
                for frame in 0..3 {
                    let mut footer = egui::Pos2::ZERO;
                    let mut panel_rect = egui::Rect::NOTHING;
                    let mut output = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(width, height),
                            )),
                            ..Default::default()
                        },
                        |ui| {
                            let strip = egui::Area::new(egui::Id::unique("test-overlapping-strip"))
                                .order(egui::Order::Foreground)
                                .fixed_pos(egui::pos2(0.0, height - 150.0))
                                .show(ui.ctx(), |ui| {
                                    ui.set_min_size(egui::vec2(width, 150.0));
                                });
                            ui.ctx().move_to_top(strip.response.layer_id);
                            let pass = ui.ctx().cumulative_pass_nr();
                            ui.ctx().data_mut(|data| {
                                data.insert_temp(
                                    egui::Id::unique("settings-metadata-rect"),
                                    (
                                        pass,
                                        egui::Rect::from_min_max(
                                            egui::pos2(width - 300.0, 76.0),
                                            egui::pos2(width - 20.0, 150.0),
                                        ),
                                    ),
                                );
                                data.insert_temp(
                                    egui::Id::unique("settings-filmstrip-rect"),
                                    (
                                        pass,
                                        egui::Rect::from_min_max(
                                            egui::pos2(0.0, height - 150.0),
                                            egui::pos2(width, height),
                                        ),
                                    ),
                                );
                            });
                            let panel = app.side_panel(ui.ctx());
                            footer = egui::pos2(panel.center().x, panel.bottom() - 45.0);
                            panel_rect = panel;
                        },
                    );
                    output.textures_delta.clear();
                    let safe_top = if fullscreen {
                        0.0
                    } else {
                        app.window_header_height(&ctx)
                    };
                    assert!(
                        panel_rect.top() >= safe_top - 1.0,
                        "panel overlaps header: {panel_rect:?}"
                    );
                    assert!(
                        panel_rect.bottom() <= height + 1.0,
                        "panel overflows bottom: {panel_rect:?}"
                    );
                    assert!(
                        panel_rect.right() <= width + 1.0
                            && panel_rect.width()
                                <= if dialog == Dialog::Settings {
                                    703.0
                                } else {
                                    653.0
                                },
                        "panel overflows width: {panel_rect:?}"
                    );
                    assert!(
                        panel_rect.contains(footer),
                        "footer outside panel: {panel_rect:?}"
                    );
                    if frame > 0 && height == 520.0 && dialog == Dialog::Settings && category == 0 {
                        assert!(
                            (panel_rect.top() - safe_top).abs() < 1.0
                                && (panel_rect.bottom() - height).abs() < 1.0,
                            "short panel should expand: {panel_rect:?}"
                        );
                    }
                    if frame > 0 && height == 4000.0 {
                        assert!(
                            (panel_rect.top() - 162.0).abs() < 1.0
                                && (panel_rect.bottom() - (height - 162.0)).abs() < 1.0,
                            "fitting panel should preserve gaps: {panel_rect:?}"
                        );
                    }
                    if frame > 0 {
                        assert_eq!(
                            ctx.layer_id_at(footer),
                            Some(egui::LayerId::new(
                                egui::Order::Foreground,
                                egui::Id::unique("viewer-side-panel"),
                            )),
                            "filmstrip must not intercept the side-panel footer",
                        );
                    }
                }
            }
        }
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn consecutive_delete_requests_advance_and_last_photo_completes() {
        consecutive_deletes(false);
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn delete_timing_follows_replacement_until_paint() {
        const CHILD: &str = "ATOMIMAGEVIEWER_TEST_DELETE_TIMING";
        if std::env::var_os(CHILD).is_some() {
            crate::support_log::configure(true, false).unwrap();
            consecutive_deletes(true);
            crate::support_log::finish();
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "viewer::tests::delete_timing_follows_replacement_until_paint",
            ])
            .env(CHILD, "1")
            .env("ATOMIMAGEVIEWER_CONFIG_DIR", dir.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let log = std::fs::read_dir(dir.path().join("logs"))
            .unwrap()
            .map(|entry| std::fs::read_to_string(entry.unwrap().path()).unwrap())
            .collect::<String>();
        for deletion in 1..=3 {
            let prefix = format!("delete={deletion} ");
            let phases = log
                .lines()
                .filter_map(|line| line.split_once(&prefix)?.1.split_whitespace().next())
                .collect::<Vec<_>>();
            let expected: &[&str] = if deletion < 3 {
                &[
                    "requested",
                    "file_staged",
                    "selection_queued",
                    "selection_ready",
                    "media_queued",
                    "media_reply",
                    "texture_registered",
                    "photo_paint_enqueued",
                ]
            } else {
                &[
                    "requested",
                    "file_staged",
                    "selection_queued",
                    "selection_ready",
                    "no_replacement",
                ]
            };
            assert_eq!(phases, expected, "{log}");
        }
        assert!(log.contains("delete_worker_stage:"));
        assert!(log.contains("delete_library_guard:"));
        assert!(log.contains("delete_library_select:"));
        assert!(!log.contains(".png"));
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    fn consecutive_deletes(record_paint: bool) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("photos");
        std::fs::create_dir(&root).unwrap();
        for name in ["a.png", "b.png", "c.png"] {
            image::RgbImage::from_pixel(2, 2, image::Rgb([20, 40, 60]))
                .save(root.join(name))
                .unwrap();
        }
        let root = root.canonicalize().unwrap();
        let ctx = egui::Context::default();
        let policy = Arc::new(RwLock::new(privacy::PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        }));
        let media = media::Worker::new(ctx.clone(), policy.clone());
        let mut app = Viewer::new_in_context(
            ctx.clone(),
            0,
            String::new(),
            None,
            false,
            Settings::default(),
            policy,
            media,
            dir.path().join("profile/settings.json"),
        );
        app.config.reduce_motion = true;
        app.config.animate_opening = false;
        app.config.delete_permanently = true;
        app.open(root.join("a.png"));
        let wait = |app: &mut Viewer| {
            let deadline = Instant::now() + Duration::from_secs(8);
            while (app.busy || app.photo_in_flight || app.delete_pending)
                && Instant::now() < deadline
            {
                app.drain();
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(
                !app.busy && !app.photo_in_flight && !app.delete_pending,
                "operation did not finish"
            );
        };
        wait(&mut app);
        for expected_remaining in [2, 1, 0] {
            let path = app.path.clone().expect("current photo");
            app.finish_transition();
            app.delete_photo();
            app.delete_photo(); // Duplicate input while staging cannot delete another item.
            wait(&mut app);
            assert!(!path.exists());
            assert_eq!(app.view.as_ref().unwrap().total, expected_remaining);
            if expected_remaining == 0 {
                assert!(app.path.is_none() && app.photo.is_none());
            } else {
                assert!(app.photo.is_some() && app.path.as_ref() != Some(&path));
                if record_paint {
                    let mut frame = eframe::Frame::_new_kittest();
                    for _ in 0..2 {
                        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                            eframe::App::ui(&mut app, ui, &mut frame);
                        });
                        output.textures_delta.clear();
                    }
                }
            }
        }
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn hidden_controls_keep_undo_visible_and_navigation_available() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("photos");
        std::fs::create_dir(&root).unwrap();
        for name in ["a.png", "b.png", "c.png"] {
            image::RgbImage::from_pixel(2, 2, image::Rgb([20, 40, 60]))
                .save(root.join(name))
                .unwrap();
        }
        let root = root.canonicalize().unwrap();
        let ctx = egui::Context::default();
        let policy = Arc::new(RwLock::new(privacy::PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        }));
        let media = media::Worker::new(ctx.clone(), policy.clone());
        let mut app = Viewer::new_in_context(
            ctx.clone(),
            0,
            String::new(),
            None,
            false,
            Settings::default(),
            policy,
            media,
            dir.path().join("profile").join("settings.json"),
        );
        app.config.delete_permanently = true;
        app.open(root.clone());
        let deadline = Instant::now() + Duration::from_secs(5);
        while (app.busy || app.view.is_none() || app.photo_in_flight) && Instant::now() < deadline {
            app.drain();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!app.busy);
        assert!(app.photo.is_some());
        let plus = || egui::Event::Key {
            key: egui::Key::Plus,
            physical_key: None,
            pressed: true,
            repeat: true,
            modifiers: egui::Modifiers::SHIFT,
        };
        // Discrete zoom needs an actual viewport, not just expanded=true.
        // Render a populated fixture so this dispatch test does not depend on
        // asynchronous thumbnail/page workers being scheduled first.
        app.gallery = crate::gallery::State::visual_fixture(&ctx, app.policy.clone(), root.clone());
        app.gallery.toggle_folder_tree(&ctx, &app.policy);
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        for _ in 0..3 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                |ui| {
                    app.gallery
                        .show(ui.ctx(), &app.policy, None, true, false, bounds, false);
                },
            );
            output.textures_delta.clear();
        }
        let mut thumbnail_wants_keys = false;
        let mut output = ctx.run_ui(
            egui::RawInput {
                events: vec![plus()],
                ..Default::default()
            },
            |ui| {
                ui.button("thumbnail").request_focus();
                thumbnail_wants_keys = ui.ctx().egui_wants_keyboard_input();
                app.keyboard(ui.ctx());
            },
        );
        output.textures_delta.clear();
        assert!(thumbnail_wants_keys);
        assert!(app.gallery.test_grid_scale() > 1.0);
        assert!(app.fit, "grid zoom must not change the photo zoom");
        let scale = app.gallery.test_grid_scale();
        app.dialog = Dialog::Settings;
        let mut output = ctx.run_ui(
            egui::RawInput {
                events: vec![plus()],
                ..Default::default()
            },
            |ui| app.keyboard(ui.ctx()),
        );
        output.textures_delta.clear();
        assert_eq!(app.gallery.test_grid_scale(), scale);
        app.dialog = Dialog::None;
        app.gallery.expanded = false;
        let mut output = ctx.run_ui(
            egui::RawInput {
                events: vec![plus()],
                ..Default::default()
            },
            |ui| app.keyboard(ui.ctx()),
        );
        output.textures_delta.clear();
        assert!(
            !app.fit,
            "photo zoom must still work when the grid is closed"
        );
        assert_eq!(app.gallery.test_grid_scale(), scale);
        app.fit = true;
        let selected = if app.path.as_ref().unwrap().ends_with("a.png") {
            root.join("b.png")
        } else {
            root.join("a.png")
        };
        let old_request = app.photo_request;
        app.gallery.expanded = true;
        app.gallery.context = crate::gallery::Context::Folder;
        app.gallery_select(crate::gallery::Item {
            index: 0,
            path: selected.clone(),
            root: None,
            source_position: 0,
            playback: None,
        });
        assert!(!app.gallery.expanded && app.busy);
        assert!(app.texture.is_none() && app.photo.is_none() && app.displayed_path.is_none());
        assert!(
            app.photo_request > old_request,
            "old decode must be invalidated"
        );
        while (app.busy || app.photo_in_flight || app.displayed_path.as_ref() != Some(&selected))
            && Instant::now() < deadline
        {
            app.drain();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(app.displayed_path.as_ref(), Some(&selected));
        assert!(
            app.transition
                .as_ref()
                .is_some_and(|transition| transition.opening && transition.previous.is_none())
        );
        app.finish_transition();
        app.overlay = false;
        app.delete_notices.push(DeleteNotice {
            id: 123,
            path: app.path.clone().unwrap(),
            expires: Instant::now() + Duration::from_secs(10),
            permanent: false,
            recycle_unavailable: false,
        });
        let before = app.path.clone();
        app.navigate(1);
        while (app.busy || app.photo_in_flight) && Instant::now() < deadline {
            app.drain();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_ne!(app.path, before);
        assert!(!app.delete_pending);
        assert_eq!(app.delete_notices.len(), 1);
        let mut notice_rect = None;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                ..Default::default()
            },
            |ui| {
                notice_rect = app.delete_snackbar(ui.ctx());
            },
        );
        assert!(
            notice_rect.is_some(),
            "undo notice reserves its space even during transparent first frame"
        );
        assert!(!app.overlay);
        output.textures_delta.clear();
        // Exercise the real stage worker against only these temporary files.
        app.delete_notices.clear();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            assert!(app.delete_snackbar(ui.ctx()).is_some());
        });
        output.textures_delta.clear();
        assert!(app.snackbar_visual.as_ref().unwrap().hiding);
        app.snackbar_visual.as_mut().unwrap().started = Instant::now() - Duration::from_secs(1);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            assert!(app.delete_snackbar(ui.ctx()).is_none());
        });
        output.textures_delta.clear();
        assert!(app.snackbar_visual.is_none());
        app.finish_transition();
        let deleted = app.path.clone().unwrap();
        app.delete_photo();
        while (app.delete_pending
            || app.busy
            || app.photo_in_flight
            || app.delete_notices.is_empty())
            && Instant::now() < deadline
        {
            app.drain();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!deleted.exists());
        assert!(!app.delete_pending && !app.busy);
        assert_eq!(app.delete_notices.len(), 1);
        let after_delete = app.path.clone();
        app.navigate(1);
        while (app.busy || app.photo_in_flight) && Instant::now() < deadline {
            app.drain();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_ne!(app.path, after_delete);
        assert_eq!(app.delete_notices.len(), 1);
        app.feedback = Some(Feedback {
            kind: motion::FeedbackKind::FavoriteAdded,
            started: Instant::now(),
            frame: None,
            backdrop: None,
        });
        app.config.reduce_motion = true;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            app.paint_feedback(ui, ui.max_rect())
        });
        output.textures_delta.clear();
        assert!(app.feedback.is_none());
        app.feedback = Some(Feedback {
            kind: motion::FeedbackKind::FavoriteAdded,
            started: Instant::now(),
            frame: None,
            backdrop: None,
        });
        app.lock();
        assert!(app.feedback.is_none());
        assert!(app.delete_capture.is_none());
        // Drop rolls the staged fixture back and saves only its temporary settings path.
    }

    #[test]
    fn mixed_grid_requests_fresh_preview_even_when_strip_was_hidden() {
        use crate::gallery::Context;
        assert!(planned_grid_requested(true, true));
        assert!(!planned_grid_requested(false, true));
        assert!(playback_preview_needed(
            false,
            true,
            true,
            false,
            true,
            Context::Playback,
            false
        ));
        assert!(!playback_preview_needed(
            false,
            true,
            true,
            false,
            true,
            Context::Playback,
            true
        ));
        assert!(!playback_preview_needed(
            false,
            true,
            true,
            false,
            true,
            Context::Folder,
            false
        ));
        assert!(!playback_preview_needed(
            false,
            false,
            true,
            false,
            true,
            Context::Playback,
            false
        ));
        assert!(playback_preview_needed(
            true,
            false,
            true,
            false,
            true,
            Context::Folder,
            false
        ));
    }

    #[test]
    fn playback_preview_covers_four_k_viewport_with_bounded_buffer() {
        let radius = playback_preview_radius(3840.0);
        assert!(radius >= (3840.0_f32 / 122.0).ceil() as usize + 6);
        assert!(2 * radius < 128);
        assert!(playback_preview_radius(1920.0) < radius);
        assert_eq!(playback_preview_radius(100_000.0), 63);
    }
    #[test]
    fn progressive_preview_does_not_restart_open_playback_grid() {
        use crate::slideshow::{PlaybackPreview, PreviewPhoto};
        let make = |count| PlaybackPreview {
            photos: (0..count)
                .map(|i| PreviewPhoto {
                    path: PathBuf::from(format!("{i}.jpg")),
                    root: PathBuf::from("root"),
                    position: i as u64,
                    offset: i,
                })
                .collect(),
            current_index: 0,
            truncated: false,
        };
        let mut gallery = crate::gallery::State::default();
        gallery.expanded = true;
        gallery.context = crate::gallery::Context::Playback;
        let mut seed = None;
        apply_playback_preview(&mut gallery, &mut seed, make(2), 8);
        assert!(gallery.is_playback_grid());
        assert_eq!(gallery.take_grid_demand(), Some(0));
        apply_playback_preview(&mut gallery, &mut seed, make(8), 9);
        assert!(gallery.is_playback_grid());
        assert_eq!(gallery.playback_version(), Some(8));
        assert_eq!(gallery.take_grid_demand(), None);
        assert_eq!(seed.unwrap().0.photos.len(), 2);
    }

    #[test]
    fn progressive_preview_waits_for_final_only_when_refreshing_existing_strip() {
        use crate::slideshow::{PlaybackPreview, PreviewPhoto};
        let make = |before: i32, after: i32| PlaybackPreview {
            photos: (-before..=after)
                .map(|offset| PreviewPhoto {
                    path: format!("{}.jpg", 100 + offset).into(),
                    root: "root".into(),
                    position: (100 + offset) as u64,
                    offset,
                })
                .collect(),
            current_index: before as usize,
            truncated: false,
        };
        let mut gallery = crate::gallery::State::default();
        let mut seed = None;
        gallery.begin_playback();
        for size in [8, 16, 32] {
            assert!(accept_playback_preview(&gallery, false));
            apply_playback_preview(&mut gallery, &mut seed, make(size, size), 1);
        }
        gallery.begin_playback();
        for _ in [8, 16, 32] {
            assert!(!accept_playback_preview(&gallery, false));
        }
        assert!(accept_playback_preview(&gallery, true));
        apply_playback_preview(&mut gallery, &mut seed, make(1, 1), 2);
        assert_eq!(seed.unwrap().0.photos.len(), 3);
    }

    #[test]
    fn planned_selection_requires_page_revalidation_except_current() {
        let photo = |offset| crate::slideshow::PreviewPhoto {
            path: format!("{offset}.jpg").into(),
            root: "root".into(),
            position: offset as u64,
            offset,
        };
        let mut item = crate::gallery::Item {
            index: 333,
            path: "333.jpg".into(),
            root: Some("root".into()),
            source_position: 333,
            playback: Some(crate::gallery::PlaybackPick {
                version: 5,
                current: photo(0),
                target: photo(333),
            }),
        };
        assert_eq!(planned_selection_page(true, &item), Some(256));
        assert_eq!(planned_selection_page(false, &item), None);
        item.playback.as_mut().unwrap().target = photo(0);
        assert_eq!(planned_selection_page(true, &item), None);
    }

    #[test]
    fn library_result_reuses_in_flight_photo_but_retries_failures_and_navigation() {
        let first = PathBuf::from("first.png");
        let next = PathBuf::from("next.png");
        // Library arrives before the media result: retain the request ID so the
        // already queued result is accepted, even if no photo is displayed yet.
        assert!(!needs_photo_request(Some(&first), &first, false, true));
        // Library arrives after success: retain the displayed image.
        assert!(!needs_photo_request(Some(&first), &first, true, false));
        // A failed/unqueued load remains retryable; navigation takes priority.
        assert!(needs_photo_request(Some(&first), &first, false, false));
        assert!(needs_photo_request(Some(&first), &next, false, true));
        assert!(needs_photo_request(None, &first, false, false));
    }

    #[test]
    fn library_before_media_keeps_original_worker_result() {
        let dir = std::env::temp_dir().join(format!(
            "atom-interleaving-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("photo.png");
        image::RgbaImage::new(2, 2).save(&path).unwrap();
        let policy = Arc::new(RwLock::new(privacy::PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        }));
        let worker = media::Worker::start(policy);
        worker
            .tx
            .send(media::Command::Load(media::Request {
                id: 1,
                path: path.clone(),
                prefetch: vec![],
            }))
            .unwrap();
        // Hold the ready result in its channel, as in the library-first UI drain.
        let ready = worker.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let mut request_id = 1;
        if needs_photo_request(Some(&path), &path, false, true) {
            request_id += 1;
        }
        assert_eq!(ready.id, request_id);
        assert!(ready.photo.is_ok());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn crossfade_does_not_dim_identical_images_in_the_overlap() {
        for progress in [0.0, 0.1, 0.5, 0.9, 1.0] {
            let sample = motion::sample(TransitionStyle::CrossFade, progress, 1, false, false);
            let old = Viewer::transition_tint(sample.old_alpha, false);
            let new = Viewer::transition_tint(sample.new_alpha, true);
            // Egui uses premultiplied over blending: src + dst * (1 - src alpha).
            // Additive new-image tint avoids attenuating the fading old image twice.
            let brightness =
                u16::from(new.r()) + u16::from(old.r()) * (255 - u16::from(new.a())) / 255;
            assert!((254..=256).contains(&brightness));
            assert_eq!(new.a(), 0);
        }
    }
    #[test]
    fn scale_animation_interpolates_and_interrupts_at_displayed_geometry() {
        let (temp, mut viewer, _, _) = quality_fixture();
        set_fixture_photo(&mut viewer, temp.path().join("photo.jpg"));
        viewer.config.reduce_motion = false;
        viewer.photo_viewport =
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
        viewer.fit_viewport = viewer.photo_viewport;
        viewer.fit = true;
        viewer.begin_scale_animation();
        let start = viewer.scale_animation.as_ref().unwrap().started;
        let from = viewer.scale_animation.as_ref().unwrap().from;
        viewer.fit = false;
        viewer.zoom = 1.0;
        let target = Viewer::photo_rect(
            viewer.photo_viewport,
            viewer.photo.as_ref().unwrap().original,
            viewer.ctx.pixels_per_point(),
            false,
            1.0,
            Vec2::ZERO,
        );
        assert_eq!(viewer.scale_rect(target, start), from);
        assert_eq!(
            viewer.scale_rect(target, start + Duration::from_millis(180)),
            target
        );
        let near = viewer.scale_rect(target, start + Duration::from_millis(162));
        assert!(
            (near.width() - target.width()).abs() < (from.width() - target.width()).abs() * 0.01
        );
        // Sample both geometries at the same instant so a scheduled pause
        // between calls cannot move the animation before the interruption.
        let interruption = start + Duration::from_millis(90);
        let before = viewer.current_scale_rect(interruption).unwrap();
        viewer.interrupt_scale_animation(interruption);
        let after = viewer.current_scale_rect(interruption).unwrap();
        assert!((before.center() - after.center()).length() < 1.0);
        assert!((before.size() - after.size()).length() < 1.0);
        assert!(!viewer.fit && viewer.scale_animation.is_none());
        viewer.config.reduce_motion = true;
        viewer.begin_scale_animation();
        assert!(viewer.scale_animation.is_none());
    }

    #[test]
    fn scale_cycle_is_session_only_and_skips_custom_zoom_to_actual() {
        let (_temp, mut viewer, _, _) = quality_fixture();
        viewer.overlay = true;
        viewer.fit = false;
        viewer.zoom = 1.0;
        let original_default = viewer.config.initial_scale_mode;
        viewer.cycle_image_scale();
        assert!(viewer.fit && !viewer.fit_between_visible_panels);
        viewer.cycle_image_scale();
        assert!(viewer.fit && viewer.fit_between_visible_panels);
        viewer.cycle_image_scale();
        assert!(!viewer.fit && viewer.zoom == 1.0);
        viewer.zoom = 1.8;
        viewer.cycle_image_scale();
        assert!(!viewer.fit && viewer.zoom == 1.0);
        assert_eq!(viewer.config.initial_scale_mode, original_default);
    }

    #[test]
    fn hidden_controls_cycle_only_effective_canvas_and_actual_size() {
        let (_temp, mut viewer, _, _) = quality_fixture();
        viewer.overlay = false;
        viewer.fit = true;
        viewer.fit_between_visible_panels = true;
        assert!(
            !viewer.effective_fit_between_panels(),
            "hidden controls present the canvas mode"
        );
        viewer.cycle_image_scale();
        assert!(
            !viewer.fit && viewer.zoom == 1.0,
            "latent between mode must not produce a no-op"
        );
        viewer.cycle_image_scale();
        assert!(viewer.fit && !viewer.fit_between_visible_panels);
        viewer.cycle_image_scale();
        assert!(!viewer.fit && viewer.zoom == 1.0);
        viewer.fit = true;
        viewer.fit_between_visible_panels = true;
        viewer.set_pinned_controls(true);
        assert!(
            viewer.effective_fit_between_panels(),
            "pinning restores latent preference"
        );
        viewer.set_pinned_controls(false);
        assert!(!viewer.effective_fit_between_panels());
        assert!(
            viewer.fit_between_visible_panels,
            "hiding alone preserves latent preference"
        );
    }

    #[test]
    fn v_cycles_three_scale_modes_through_keyboard_input() {
        let (temp, mut viewer, _commands, _ready) = quality_fixture();
        viewer.overlay = true;
        set_fixture_photo(&mut viewer, temp.path().join("photo.jpg"));
        viewer.fit = false;
        viewer.zoom = 1.0;
        let ctx = viewer.ctx.clone();
        for (fit, between) in [(true, false), (true, true), (false, true)] {
            let modifiers = egui::Modifiers::NONE;
            let events = [true, false]
                .into_iter()
                .map(|pressed| egui::Event::Key {
                    key: egui::Key::V,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers,
                })
                .collect();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| viewer.keyboard(ui.ctx()),
            );
            output.textures_delta.clear();
            assert_eq!(
                (viewer.fit, viewer.fit_between_visible_panels),
                (fit, between)
            );
        }
    }

    #[test]
    fn fit_between_panels_reserves_only_shown_toolbars_not_info_bubble() {
        let (_temp, mut viewer, _, _) = quality_fixture();
        viewer.content_requested = true;
        viewer.config.fullscreen = true;
        viewer.config.auto_reveal_panels = true;
        viewer.fit_between_visible_panels = true;
        viewer.overlay = false;
        let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0));
        let ctx = viewer.ctx.clone();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(canvas),
                time: Some(1.0),
                events: vec![egui::Event::PointerMoved(egui::pos2(900.0, 10.0))],
                ..Default::default()
            },
            |ui| viewer.update_hover_panels(ui.ctx(), canvas),
        );
        output.textures_delta.clear();
        assert!(!viewer.top_controls_visible() && !viewer.bottom_controls_visible());
        assert_eq!(viewer.fit_area_for_visible_panels(canvas, 48.0), canvas);
        viewer.overlay = true;
        let visible = viewer.fit_area_for_visible_panels(canvas, 48.0);
        assert!(visible.top() > canvas.top() && visible.bottom() < canvas.bottom());
    }

    #[test]
    fn fit_between_panels_ignores_hovered_dock() {
        let (_temp, mut viewer, _, _) = quality_fixture();
        viewer.config.fullscreen = true;
        viewer.config.auto_reveal_panels = true;
        viewer.fit_between_visible_panels = true;
        viewer.overlay = false;
        let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0));
        let ctx = viewer.ctx.clone();
        let pointer = egui::pos2(500.0, canvas.bottom() - crate::gallery::STRIP_HEIGHT - 10.0);
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(canvas),
                time: Some(1.0),
                events: vec![egui::Event::PointerMoved(pointer)],
                ..Default::default()
            },
            |ui| viewer.update_hover_panels(ui.ctx(), canvas),
        );
        output.textures_delta.clear();
        assert!(viewer.bottom_controls_visible());
        assert!(!viewer.strip_controls_visible());
        let area = viewer.fit_area_for_visible_panels(canvas, 48.0);
        assert_eq!(area, canvas, "hovered dock overlays the photo");
    }

    #[test]
    fn fit_area_keeps_default_canvas_and_reserves_stable_panel_space() {
        let canvas = egui::Rect::from_min_size(egui::pos2(0.0, 48.0), egui::vec2(1200.0, 752.0));
        for fullscreen in [false, true] {
            // The default is independent of panel visibility (including H and hover).
            assert_eq!(Viewer::fit_area(canvas, false, fullscreen, 48.0), canvas);
            let bounded = Viewer::fit_area(canvas, true, fullscreen, 48.0);
            assert_eq!(bounded.left(), canvas.left());
            assert_eq!(bounded.right(), canvas.right());
            assert_eq!(
                bounded.top(),
                canvas.top()
                    + if fullscreen {
                        chrome::HEADER + 24.0
                    } else {
                        0.0
                    }
            );
            assert_eq!(
                bounded.bottom(),
                canvas.bottom() - crate::gallery::STRIP_HEIGHT - 53.0
            );
            assert!(bounded.is_positive());
        }
        let tiny = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(20.0, 30.0));
        assert!(Viewer::fit_area(tiny, true, true, 80.0).is_positive());
    }

    #[test]
    fn reduced_motion_detail_zoom_is_immediate() {
        let (temp, mut viewer, _, _) = quality_fixture();
        set_fixture_photo(&mut viewer, temp.path().join("photo.jpg"));
        viewer.fit = false;
        viewer.zoom = 1.0;
        viewer.config.reduce_motion = true;
        viewer.adjust_detail_zoom(1.2, 1.0);
        assert!((viewer.zoom - 1.2).abs() < 0.0001);
        assert!(viewer.smooth_zoom.is_none());
    }

    #[test]
    fn animated_detail_zoom_keeps_displayed_scale_and_accumulates_targets() {
        let (temp, mut viewer, _, _) = quality_fixture();
        set_fixture_photo(&mut viewer, temp.path().join("photo.jpg"));
        viewer.config.reduce_motion = false;
        viewer.fit = false;
        viewer.zoom = 1.0;
        viewer.adjust_detail_zoom(1.2, 1.0);
        viewer.adjust_detail_zoom(1.2, 1.0);
        assert_eq!(
            viewer.zoom, 1.0,
            "input changes the target, not the displayed scale"
        );
        assert!(viewer.smooth_zoom.is_some());
        viewer.config.reduce_motion = true;
        viewer.tick_detail_zoom();
        assert!((viewer.zoom - 1.44).abs() < 0.0001);
        assert!(viewer.smooth_zoom.is_none());
    }

    #[test]
    fn first_frame_zoom_has_finite_geometry_before_viewport_is_stored() {
        for fullscreen in [false, true] {
            for between_panels in [false, true] {
                let (temp, mut viewer, _, _) = quality_fixture();
                // Isolate the first-frame fit conversion from the zoom timeline.
                viewer.config.reduce_motion = true;
                set_fixture_photo(&mut viewer, temp.path().join("photo.jpg"));
                viewer.config.fullscreen = fullscreen;
                viewer.fit_between_visible_panels = between_panels;
                assert!(!viewer.photo_viewport.is_positive());
                let ctx = viewer.ctx.clone();
                let mut frame = eframe::Frame::_new_kittest();
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1200.0, 800.0),
                        )),
                        events: vec![egui::Event::Key {
                            key: egui::Key::Plus,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        }],
                        ..Default::default()
                    },
                    |ui| eframe::App::ui(&mut viewer, ui, &mut frame),
                );
                output.textures_delta.clear();
                assert!(!viewer.fit, "zoom shortcut should be consumed");
                assert!(viewer.zoom.is_finite() && viewer.zoom > 0.0);
                assert!(viewer.pan.x.is_finite() && viewer.pan.y.is_finite());
                let expected = Viewer::photo_rect(
                    viewer.fit_viewport,
                    [8000, 6000],
                    ctx.pixels_per_point(),
                    true,
                    1.0,
                    Vec2::ZERO,
                );
                let actual = Viewer::photo_rect(
                    viewer.photo_viewport,
                    [8000, 6000],
                    ctx.pixels_per_point(),
                    false,
                    viewer.zoom,
                    viewer.pan,
                );
                assert!((actual.center() - expected.center()).length() < 0.01);
                assert!((actual.size() - expected.size() * 1.2).length() < 0.01);
            }
        }
    }

    #[test]
    fn default_fit_is_unchanged_by_panel_toggle_in_both_window_modes() {
        let (temp, mut viewer, _, _) = quality_fixture();
        set_fixture_photo(&mut viewer, temp.path().join("photo.jpg"));
        let ctx = viewer.ctx.clone();
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
        let mut frame = eframe::Frame::_new_kittest();
        for fullscreen in [false, true] {
            viewer.config.fullscreen = fullscreen;
            let mut seen = Vec::new();
            for overlay in [false, true, false] {
                viewer.overlay = overlay;
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        ..Default::default()
                    },
                    |ui| {
                        eframe::App::ui(&mut viewer, ui, &mut frame);
                    },
                );
                output.textures_delta.clear();
                seen.push((viewer.photo_viewport, viewer.fit_viewport));
            }
            assert_eq!(seen[0], seen[1]);
            assert_eq!(seen[1], seen[2]);
            assert_eq!(seen[0].0, seen[0].1);
        }
    }

    #[test]
    fn leaving_fit_preserves_image_geometry_for_manual_zoom() {
        let (temp, mut viewer, _, _) = quality_fixture();
        set_fixture_photo(&mut viewer, temp.path().join("photo.jpg"));
        let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
        for enabled in [false, true] {
            for fullscreen in [false, true] {
                viewer.photo_viewport = canvas;
                viewer.fit_viewport = Viewer::fit_area(canvas, enabled, fullscreen, 48.0);
                viewer.fit = true;
                viewer.pan = egui::vec2(12.0, -5.0);
                let before = Viewer::photo_rect(
                    viewer.fit_viewport,
                    [8000, 6000],
                    1.5,
                    true,
                    1.0,
                    viewer.pan,
                );
                viewer.leave_fit(1.5);
                let after =
                    Viewer::photo_rect(canvas, [8000, 6000], 1.5, false, viewer.zoom, viewer.pan);
                assert!((before.center() - after.center()).length() < 0.001);
                assert!((before.size() - after.size()).length() < 0.001);
                assert!(!viewer.fit);
            }
        }
    }

    #[test]
    fn feedback_backdrop_uses_same_fit_geometry_as_photo() {
        let (temp, mut viewer, _, _) = quality_fixture();
        let path = temp.path().join("photo.jpg");
        set_fixture_photo(&mut viewer, path.clone());
        let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
        viewer.photo_viewport = canvas;
        viewer.fit_viewport = Viewer::fit_area(canvas, true, true, 48.0);
        let previous = PreviousFrame {
            texture: viewer.texture.as_ref().unwrap().clone(),
            original: [8000, 6000],
            path,
            fit: true,
            zoom: 1.0,
            pan: Vec2::ZERO,
        };
        viewer.feedback = Some(Feedback {
            kind: motion::FeedbackKind::Discard,
            started: Instant::now(),
            frame: Some(previous.clone()),
            backdrop: Some(previous),
        });
        let ctx = viewer.ctx.clone();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(canvas),
                ..Default::default()
            },
            |ui| viewer.paint_feedback(ui, canvas),
        );
        output.textures_delta.clear();
        let mesh = output
            .shapes
            .iter()
            .find_map(|item| match &item.shape {
                egui::Shape::Mesh(mesh) => Some(mesh),
                _ => None,
            })
            .expect("backdrop mesh");
        let actual = egui::Rect::from_min_max(
            egui::pos2(
                mesh.vertices
                    .iter()
                    .map(|v| v.pos.x)
                    .fold(f32::INFINITY, f32::min),
                mesh.vertices
                    .iter()
                    .map(|v| v.pos.y)
                    .fold(f32::INFINITY, f32::min),
            ),
            egui::pos2(
                mesh.vertices
                    .iter()
                    .map(|v| v.pos.x)
                    .fold(f32::NEG_INFINITY, f32::max),
                mesh.vertices
                    .iter()
                    .map(|v| v.pos.y)
                    .fold(f32::NEG_INFINITY, f32::max),
            ),
        );
        let expected = Viewer::photo_rect(
            viewer.fit_viewport,
            [8000, 6000],
            ctx.pixels_per_point(),
            true,
            1.0,
            Vec2::ZERO,
        );
        assert_eq!(actual, expected);
    }

    #[test]
    fn manual_zoom_layer_is_clipped_to_canvas_not_fit_area() {
        let ctx = egui::Context::default();
        let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
        let fit = Viewer::fit_area(canvas, true, true, 48.0);
        let texture = ctx.load_texture(
            "fit-clip-test",
            egui::ColorImage::new([2, 2], vec![Color32::WHITE; 4]),
            egui::TextureOptions::LINEAR,
        );
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(canvas),
                ..Default::default()
            },
            |ui| {
                Viewer::paint_layer(
                    ui.painter(),
                    canvas,
                    &texture,
                    canvas.expand(50.0),
                    1.0,
                    1.0,
                    0.0,
                    false,
                    false,
                );
            },
        );
        output.textures_delta.clear();
        assert!(fit.bottom() < canvas.bottom());
        assert!(
            output
                .shapes
                .iter()
                .any(|shape| shape.clip_rect == canvas
                    && matches!(shape.shape, egui::Shape::Mesh(_))),
            "image is clipped to the full canvas"
        );
    }

    #[test]
    fn image_geometry_keeps_aspect_and_fit_across_dpi() {
        let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0));
        for dpi in [1.0, 1.5, 2.0] {
            let fit = Viewer::photo_rect(viewport, [4000, 3000], dpi, true, 1.0, Vec2::ZERO);
            assert_eq!(fit.size(), egui::vec2(960.0, 720.0));
            assert_eq!(fit.center(), viewport.center());
        }
        let original = Viewer::photo_rect(viewport, [4000, 3000], 2.0, false, 1.0, Vec2::ZERO);
        assert_eq!(original.size(), egui::vec2(2000.0, 1500.0));
    }

    #[test]
    fn rapid_primary_clicks_each_navigate_even_when_double_clicked() {
        let ctx = egui::Context::default();
        let pos = egui::pos2(50.0, 50.0);
        let mut directions = Vec::new();
        let mut double_clicked = false;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.interact(
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(100.0, 100.0)),
                egui::Id::unique("photo"),
                egui::Sense::click_and_drag(),
            );
        });
        output.textures_delta.clear();
        for (time, pressed) in [(0.01, true), (0.02, false), (0.10, true), (0.11, false)] {
            let input = egui::RawInput {
                time: Some(time),
                events: vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let response = ui.interact(
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(100.0, 100.0)),
                    egui::Id::unique("photo"),
                    egui::Sense::click_and_drag(),
                );
                directions.extend(photo_click_direction(&response));
                double_clicked |= response.double_clicked();
            });
            output.textures_delta.clear();
        }
        assert_eq!(directions, [-1, -1]);
        assert!(
            double_clicked,
            "egui must recognize the second click as a double-click"
        );
    }
    #[test]
    fn photo_side_buttons_navigate_and_only_primary_drag_pans() {
        for (button, expected_direction) in [
            (egui::PointerButton::Primary, Some(-1)),
            (egui::PointerButton::Secondary, Some(1)),
            (egui::PointerButton::Extra1, Some(-1)),
            (egui::PointerButton::Extra2, Some(1)),
            (egui::PointerButton::Middle, None),
        ] {
            let ctx = egui::Context::default();
            let rect = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(100.0, 100.0));
            let pos = egui::pos2(30.0, 30.0);
            let mut warmup = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.interact(
                    rect,
                    egui::Id::unique("photo"),
                    egui::Sense::click_and_drag(),
                );
            });
            warmup.textures_delta.clear();
            let mut direction = None;
            for (time, pressed) in [(0.0, true), (0.1, false)] {
                let input = egui::RawInput {
                    time: Some(time),
                    events: vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                };
                let mut output = ctx.run_ui(input, |ui| {
                    let response = ui.interact(
                        rect,
                        egui::Id::unique("photo"),
                        egui::Sense::click_and_drag(),
                    );
                    direction = direction.or(photo_click_direction(&response));
                });
                output.textures_delta.clear();
            }
            assert_eq!(direction, expected_direction, "click: {button:?}");

            let ctx = egui::Context::default();
            let mut warmup = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.interact(
                    rect,
                    egui::Id::unique("photo"),
                    egui::Sense::click_and_drag(),
                );
            });
            warmup.textures_delta.clear();
            let mut pan = Vec2::ZERO;
            for (time, events) in [
                (
                    0.0,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                ),
                (
                    0.1,
                    vec![egui::Event::PointerMoved(pos + egui::vec2(20.0, 10.0))],
                ),
            ] {
                let input = egui::RawInput {
                    time: Some(time),
                    events,
                    ..Default::default()
                };
                let mut output = ctx.run_ui(input, |ui| {
                    let response = ui.interact(
                        rect,
                        egui::Id::unique("photo"),
                        egui::Sense::click_and_drag(),
                    );
                    pan += photo_drag_delta(&response);
                });
                output.textures_delta.clear();
            }
            if matches!(
                button,
                egui::PointerButton::Primary | egui::PointerButton::Middle
            ) {
                assert_ne!(pan, Vec2::ZERO, "primary and middle drag should pan");
            } else {
                assert_eq!(pan, Vec2::ZERO, "drag: {button:?}");
            }
        }
    }
    #[test]
    fn loading_gallery_refreshes_navigation_source_once_but_not_dirty_scan_twice() {
        let (_temp, mut app, _, _) = quality_fixture();
        let (send, commands) = std::sync::mpsc::channel();
        app.library.tx = send;
        app.busy = true;
        app.gallery_dirty = false;
        app.gallery_expand();
        assert!(app.gallery.expanded && app.gallery_open_pending);
        app.busy = false;
        app.gallery_expand();
        assert!(matches!(
            commands.try_recv(),
            Ok((_, Command::GalleryFolderSnapshot { .. }))
        ));
        assert!(commands.try_recv().is_err());
        app.gallery.expanded = false;
        app.busy = true;
        app.gallery_dirty = true;
        app.gallery_expand();
        app.busy = false;
        app.gallery_dirty = false;
        app.gallery_expand();
        assert!(
            commands.try_recv().is_err(),
            "dirty scan reply already requested its source"
        );
    }

    #[test]
    fn backspace_opens_loading_gallery_without_old_source() {
        let (temp, mut app, _, _) = quality_fixture();
        let path = temp.path().join("photo.jpg");
        set_fixture_photo(&mut app, path.clone());
        app.gallery
            .set_source(crate::gallery::Source::Paths(Arc::new(vec![path])));
        app.busy = true;
        let ctx = app.ctx.clone();
        let mut out = ctx.run_ui(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: egui::Key::Backspace,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| app.keyboard(ui.ctx()),
        );
        out.textures_delta.clear();
        assert!(app.gallery.expanded && app.gallery_open_pending);
        assert!(app.gallery.source.is_none());
    }

    #[test]
    fn recursive_folder_navigation_keeps_strip_source_and_neighbour_distance() {
        for overlay in [true, false] {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path().join("photos");
            let mut paths = Vec::new();
            for n in 0..60 {
                let folder = root.join(if n % 2 == 0 { "A" } else { "B" });
                std::fs::create_dir_all(&folder).unwrap();
                let path = folder.join(format!("{n:03}.png"));
                image::RgbImage::from_pixel(12, 8, image::Rgb([40, 120, 200]))
                    .save(&path)
                    .unwrap();
                paths.push(path.canonicalize().unwrap());
            }
            let ctx = egui::Context::default();
            let settings = Settings {
                folder_recursive: true,
                auto_reveal_panels: false,
                animate_opening: false,
                transition_style: TransitionStyle::None,
                ..Default::default()
            };
            let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
            let media = media::Worker::new(ctx.clone(), policy.clone());
            let mut app = Viewer::new_in_context(
                ctx.clone(),
                0,
                String::new(),
                None,
                false,
                settings,
                policy,
                media,
                temp.path().join("profile/settings.json"),
            );
            app.overlay = overlay;
            app.open_active_folder(root.clone(), None);
            let mut native = eframe::Frame::_new_kittest();
            let mut frame_time = 0.0;
            let mut render = |app: &mut Viewer| {
                frame_time += 1.0 / 60.0;
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1024.0, 768.0),
                        )),
                        time: Some(frame_time),
                        ..Default::default()
                    },
                    |ui| eframe::App::ui(app, ui, &mut native),
                );
                out.textures_delta.clear();
            };
            let deadline = Instant::now() + Duration::from_secs(10);
            while (app.busy || app.photo_in_flight || app.gallery.source.is_none())
                && Instant::now() < deadline
            {
                render(&mut app);
                std::thread::sleep(Duration::from_millis(5));
            }
            app.gallery_expand();
            while !app.gallery.test_grid_page_ready() && Instant::now() < deadline {
                render(&mut app);
                std::thread::sleep(Duration::from_millis(5));
            }
            for _ in 0..4 {
                render(&mut app);
            }
            app.gallery_select(crate::gallery::Item {
                index: 30,
                path: paths[30].clone(),
                root: None,
                source_position: 30,
                playback: None,
            });
            while (app.path.as_ref() != Some(&paths[30]) || app.photo_in_flight || app.busy)
                && Instant::now() < deadline
            {
                render(&mut app);
                std::thread::sleep(Duration::from_millis(5));
            }
            for _ in 0..8 {
                render(&mut app);
            }
            assert_eq!(app.gallery.selection, Some(30));
            assert_eq!(
                app.controls_painting(),
                overlay,
                "detail controls should preserve the prior pinned or hidden state"
            );
            if !overlay {
                // A hidden strip has no current painted offset. Pin it after
                // verifying the hidden state, then test its actual position.
                app.overlay = true;
                for _ in 0..8 {
                    render(&mut app);
                }
            }
            let generation = app.gallery.generation;
            let before = app.gallery.test_strip_offset();
            assert!(
                before > 2000.0,
                "strip should start at selected card, got {before}"
            );
            app.command(Command::Step(1));
            while (app.path.as_ref() != Some(&paths[31]) || app.photo_in_flight || app.busy)
                && Instant::now() < deadline
            {
                render(&mut app);
                std::thread::sleep(Duration::from_millis(5));
                assert_eq!(
                    app.gallery.generation, generation,
                    "descendant folder is still the same recursive source"
                );
                assert!(
                    (app.gallery.test_strip_offset() - before).abs() <= 124.0,
                    "one neighbour must not traverse the list: before={before}, after={}, selection={:?}, total={:?}",
                    app.gallery.test_strip_offset(),
                    app.gallery.selection,
                    app.view.as_ref().map(|v| v.total)
                );
            }
            assert_eq!(app.path.as_ref(), Some(&paths[31]));
            for _ in 0..10 {
                render(&mut app);
                assert_eq!(app.gallery.generation, generation);
                assert!((app.gallery.test_strip_offset() - before).abs() <= 124.0);
            }
            assert_eq!(app.gallery.selection, Some(31));
        }
    }

    #[test]
    fn grid_thumbnail_size_survives_settings_save_and_viewer_restart() {
        let (temp, mut app, _, _) = quality_fixture();
        app.gallery.restore_grid_thumbnail_scale(1.73);
        app.config.grid_filename_font_size = 21.0;
        app.gallery.restore_show_names(true);
        let ctx = app.ctx.clone();
        let mut native = eframe::Frame::_new_kittest();
        let mut out = ctx.run_ui(Default::default(), |ui| {
            eframe::App::ui(&mut app, ui, &mut native)
        });
        out.textures_delta.clear();
        app.settings_writer.flush();
        let saved: Settings =
            serde_json::from_slice(&std::fs::read(temp.path().join("settings.json")).unwrap())
                .unwrap();
        assert_eq!(saved.grid_thumbnail_scale, 1.73);
        assert!(saved.grid_show_names);
        assert_eq!(saved.grid_filename_font_size, 21.0);
        let policy = Arc::new(RwLock::new(privacy::snapshot(&saved.privacy, false)));
        let media = media::Worker::new(ctx.clone(), policy.clone());
        let restarted = Viewer::new_in_context(
            ctx,
            0,
            String::new(),
            None,
            false,
            saved,
            policy,
            media,
            temp.path().join("settings.json"),
        );
        assert_eq!(restarted.gallery.grid_thumbnail_scale(), 1.73);
        assert!(restarted.gallery.show_names());
        let legacy: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy.grid_thumbnail_scale, 1.0);
        assert_eq!(legacy.grid_filename_font_size, 14.0);
    }
    #[test]
    fn rotate_button_and_shortcuts_use_the_same_direction() {
        for (shift, mouse) in [(false, false), (true, false), (false, true), (true, true)] {
            let (temp, mut app, _, _) = quality_fixture();
            let path = temp.path().join("rotate.jpg");
            image::RgbImage::new(12, 8).save(&path).unwrap();
            set_fixture_photo(&mut app, path.clone());
            let photo = Arc::get_mut(app.photo.as_mut().unwrap()).unwrap();
            photo.source_identity = crate::crop::source_identity(&path).unwrap();
            photo.original = [12, 8];
            photo.source_original = [12, 8];
            app.overlay = true;
            let ctx = app.ctx.clone();
            let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
            let modifiers = if shift {
                egui::Modifiers::SHIFT
            } else {
                egui::Modifiers::NONE
            };
            let mut draw = |mut events: Vec<egui::Event>| {
                events.insert(0, egui::Event::ModifiersChanged(modifiers));
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(rect),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        app.update_hover_panels(ui.ctx(), rect);
                        app.keyboard(ui.ctx());
                        app.toolbar(ui.ctx(), rect, None);
                    },
                );
                out.textures_delta.clear();
            };
            draw(vec![]);
            draw(vec![]);
            if mouse {
                let pos = ctx
                    .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("test-rotate-button")))
                    .unwrap()
                    .center();
                for pressed in [true, false] {
                    draw(vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers,
                        },
                    ]);
                }
            } else {
                draw(vec![egui::Event::Key {
                    key: egui::Key::R,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }]);
            }
            assert_eq!(
                app.rotation.as_ref().map(|rotation| rotation.clockwise),
                Some(!shift),
                "shift={shift}, mouse={mouse}"
            );
            let event = app.events.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(matches!(event, Event::Rotated(_, Ok(()))));
            assert_eq!(
                crate::metadata::read(&path).orientation,
                if shift { 8 } else { 6 }
            );
        }
    }

    #[test]
    fn rotation_keeps_painting_the_photo_while_the_oriented_texture_loads() {
        let (temp, mut viewer, commands, ready) = quality_fixture();
        let path = temp.path().join("rotate.jpg");
        image::RgbImage::new(12, 8).save(&path).unwrap();
        set_fixture_photo(&mut viewer, path.clone());
        let photo = Arc::get_mut(viewer.photo.as_mut().unwrap()).unwrap();
        photo.source_identity = crate::crop::source_identity(&path).unwrap();
        photo.source_original = [12, 8];
        photo.original = [12, 8];
        let original = viewer.texture.as_ref().unwrap().id();
        viewer.config.reduce_motion = false;
        viewer.config.animate_opening = true;

        let ctx = viewer.ctx.clone();
        let mut native = eframe::Frame::_new_kittest();
        let mut draw = |viewer: &mut Viewer| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 720.0),
                    )),
                    ..Default::default()
                },
                |ui| eframe::App::ui(viewer, ui, &mut native),
            );
            output.textures_delta.clear();
            output
                .shapes
                .into_iter()
                .filter_map(|shape| match shape.shape {
                    egui::Shape::Mesh(mesh) => Some(mesh.texture_id),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert!(draw(&mut viewer).contains(&original));
        viewer.rotate(true);
        let event = viewer.events.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(event, Event::Rotated(_, Ok(()))));
        viewer.send.send(event).unwrap();
        viewer.rotation.as_mut().unwrap().started = Instant::now();
        assert!(
            draw(&mut viewer).contains(&original),
            "the old texture must still be drawn as the rotation starts"
        );
        assert!(viewer.texture.is_none() && viewer.photo_in_flight);
        assert!(matches!(
            commands.try_recv(),
            Ok(media::Command::LoadFresh(_))
        ));
        viewer.rotation.as_mut().unwrap().started = Instant::now() - Duration::from_secs(1);
        assert!(draw(&mut viewer).contains(&original));

        let mut rotated = fixture_photo(false);
        Arc::get_mut(&mut rotated).unwrap().original = [8, 12];
        ready
            .send(media::Ready {
                authorization: privacy::authorize_worker(&viewer.policy, &path),
                id: viewer.photo_request,
                path,
                photo: Ok(rotated),
            })
            .unwrap();
        let drawn = draw(&mut viewer);
        assert!(drawn.contains(&viewer.texture.as_ref().unwrap().id()));
        assert!(!drawn.contains(&original));
        assert!(viewer.rotation.is_none() && viewer.transition.is_none());
    }

    #[test]
    fn rotation_reloads_turned_pixels_when_exif_orientation_is_zero() {
        let (temp, mut viewer, _, _) = quality_fixture();
        let path = temp.path().join("orientation-zero.jpg");
        let image = image::RgbImage::from_fn(12, 8, |x, y| {
            image::Rgb([(x * 19) as u8, (y * 31) as u8, 40])
        });
        image.save(&path).unwrap();
        let path = path.canonicalize().unwrap();
        let mut bytes =
            crate::metadata::jpeg_with_orientation(&std::fs::read(&path).unwrap(), 1).unwrap();
        let orientation_field = [0x12, 0x01, 0x03, 0, 1, 0, 0, 0, 1, 0, 0, 0];
        let field = bytes
            .windows(orientation_field.len())
            .position(|w| w == orientation_field)
            .unwrap();
        bytes[field + 8] = 0;
        std::fs::write(&path, &bytes).unwrap();

        viewer.media = media::Worker::start(viewer.policy.clone());
        viewer.media.attach_context(viewer.ctx.clone());
        viewer.config.reduce_motion = true;
        let finish_load = |viewer: &mut Viewer| {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                viewer.drain();
                viewer.tick_rotation();
                if !viewer.busy && !viewer.photo_in_flight {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "rotation and reload did not finish"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        viewer.request(path.clone(), vec![]);
        finish_load(&mut viewer);
        let before = viewer.displayed_pixels.clone().unwrap();
        assert_eq!(before.size, [12, 8]);
        viewer.rotate(true);
        finish_load(&mut viewer);

        let after = viewer.displayed_pixels.as_ref().expect("reloaded photo");
        assert_eq!(after.size, [8, 12], "{}", viewer.status);
        assert_eq!(viewer.displayed_path.as_ref(), Some(&path));
        assert_eq!(viewer.texture.as_ref().unwrap().size(), [8, 12]);
        assert!(viewer.rotation.is_none());
        let (rows, _) = before.pixels.as_chunks::<12>();
        for (y, row) in rows.iter().enumerate() {
            for (x, pixel) in row.iter().enumerate() {
                assert_eq!(*pixel, after.pixels[x * 8 + (7 - y)]);
            }
        }
    }

    #[test]
    fn partial_rotation_error_reloads_pixels_and_keeps_notice() {
        let (temp, mut viewer, commands, _) = quality_fixture();
        let path = temp.path().join("photo.jpg");
        set_fixture_photo(&mut viewer, path.clone());
        viewer
            .send
            .send(Event::Rotated(path, Err("Companion save failed".into())))
            .unwrap();
        viewer.drain();
        assert!(matches!(
            commands.try_recv(),
            Ok(media::Command::LoadFresh(_))
        ));
        assert!(viewer.photo.is_none() && viewer.texture.is_none());
        assert_eq!(
            viewer.crop_notice.as_deref(),
            Some("Otočení: Companion save failed")
        );
        assert_eq!(
            viewer
                .sidecar_notice
                .as_ref()
                .map(|(message, _)| message.as_str()),
            Some("Otočení: Companion save failed")
        );
    }
    #[test]
    fn completed_move_updates_favorites_even_after_lock_without_reopening() {
        let (temp, mut viewer, _, _) = quality_fixture();
        let old = temp.path().join("before.jpg");
        let new = temp.path().join("after.jpg");
        assert!(viewer.set_photo_favorite(&old, true));
        let token = viewer.operation_generation;
        let origin_session = viewer.collection_session;
        let origin_context = viewer.ui_collection;
        let origin_mixed = viewer.collection_active;
        let photo_request = viewer.photo_request;
        viewer.lock();
        viewer
            .send
            .send(Event::PhotoRenamed {
                rename_id: 1,
                operation: token,
                photo_request,
                origin_session,
                origin_root: None,
                origin_context,
                origin_mixed,
                roots: vec![],
                source: old,
                result: Ok(new.clone()),
            })
            .unwrap();
        viewer.drain();
        assert_eq!(viewer.favorites, vec![new]);
        assert!(viewer.path.is_none() && viewer.photo.is_none());
    }
    #[test]
    fn opening_unc_file_queues_both_workers_without_foreground_resolution() {
        let (_temp, mut viewer, media, _) = quality_fixture();
        let (send, commands) = std::sync::mpsc::channel();
        viewer.library.tx = send;
        let path = PathBuf::from(r"\\offline-test-host\photos\test.jpg");
        viewer.open(path.clone());
        assert!(
            matches!(media.try_recv(), Ok(media::Command::Load(request)) if request.path == path)
        );
        let (_, command) = commands.try_recv().unwrap();
        let command = match command {
            Command::GalleryGuarded(inner, _) => *inner,
            command => command,
        };
        assert!(matches!(command, Command::Open(requested, _, _, _) if requested == path));
    }
    #[test]
    fn protected_explicit_open_survives_worker_order_and_cancel() {
        for library_first in [true, false] {
            let (temp, mut viewer, media, ready) = quality_fixture();
            let path = temp.path().join("private.png");
            viewer.config.privacy.protected_folders = vec![temp.path().to_path_buf()];
            privacy::set_pin(&mut viewer.config.privacy, "1234").unwrap();
            *viewer.policy.write().unwrap() = privacy::snapshot(&viewer.config.privacy, false);
            let (library_tx, _commands) = std::sync::mpsc::channel();
            viewer.library.tx = library_tx;
            let (replies_tx, replies) = std::sync::mpsc::channel();
            viewer.library.rx = replies;
            viewer.open(path.clone());
            let id = viewer.photo_request;
            assert!(matches!(media.recv().unwrap(), media::Command::Load(_)));
            let empty = crate::library::Reply {
                id: viewer.generation,
                result: Ok(crate::library::View {
                    playback_warning: None,
                    source_progress: vec![],
                    path: None,
                    next: vec![],
                    total: 0,
                    collection_total: None,
                    position: 0,
                    root: temp.path().to_path_buf(),
                    catalog: false,
                    mixed: false,
                    forward_end: false,
                    backward_end: false,
                }),
            };
            let denied = media::Ready {
                id,
                path: path.clone(),
                authorization: None,
                photo: Err("locked".into()),
            };
            if library_first {
                replies_tx.send(empty).unwrap();
                viewer.drain();
                ready.send(denied).unwrap();
                viewer.drain();
            } else {
                ready.send(denied).unwrap();
                viewer.drain();
                replies_tx.send(empty).unwrap();
                viewer.drain();
            }
            assert!(viewer.dialog == Dialog::Unlock);
            assert!(viewer.photo.is_none());
            let token = viewer.operation_generation;
            viewer.send.send(Event::Unlocked(token, false)).unwrap();
            viewer.drain();
            assert_eq!(viewer.pending_private_open.as_ref(), Some(&path));
            assert!(viewer.photo.is_none());
            viewer.send.send(Event::Unlocked(token, true)).unwrap();
            viewer.drain();
            assert!(viewer.unlocked);
            assert!(
                matches!(media.recv().unwrap(), media::Command::Load(request) if request.path == path)
            );
            assert!(viewer.pending_private_open.is_none());

            viewer.unlocked = false;
            viewer.open(path.clone());
            viewer.dialog = Dialog::Unlock;
            let stale = viewer.operation_generation;
            viewer.cancel_unlock();
            viewer.send.send(Event::Unlocked(stale, true)).unwrap();
            viewer.drain();
            assert!(!viewer.unlocked);
            assert!(viewer.pending_private_open.is_none());
        }
    }
    #[test]
    fn protected_file_open_retries_real_workers_after_pin() {
        let temp = tempfile::tempdir().unwrap();
        let private = temp.path().join("private");
        std::fs::create_dir(&private).unwrap();
        let path = private.join("photo.png");
        image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255]))
            .save(&path)
            .unwrap();
        let mut settings = Settings::default();
        settings.privacy.protected_folders = vec![private];
        privacy::set_pin(&mut settings.privacy, "1234").unwrap();
        let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
        let media = media::Worker::start(policy.clone());
        let mut viewer = Viewer::new_in_context(
            egui::Context::default(),
            0,
            String::new(),
            Some(path.clone()),
            false,
            settings,
            policy,
            media,
            temp.path().join("settings.json"),
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        while viewer.dialog != Dialog::Unlock && Instant::now() < deadline {
            viewer.drain();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(viewer.dialog == Dialog::Unlock);
        assert!(viewer.photo.is_none());
        viewer.pin = "1234".into();
        viewer.unlock();
        let deadline = Instant::now() + Duration::from_secs(10);
        while (viewer.photo.is_none() || viewer.view.as_ref().is_none_or(|v| v.path.is_none()))
            && Instant::now() < deadline
        {
            viewer.drain();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(viewer.unlocked);
        assert_eq!(
            viewer.displayed_path.as_ref(),
            Some(&path.canonicalize().unwrap())
        );
        assert!(viewer.texture.is_some());
        assert!(viewer.view.as_ref().is_some_and(|v| v.total >= 1));
    }
    #[test]
    fn cancelling_private_open_closes_only_the_direct_launch() {
        let directory = tempfile::tempdir().unwrap();
        let private = directory.path().join("private");
        std::fs::create_dir(&private).unwrap();
        let path = private.join("photo.png");
        image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255]))
            .save(&path)
            .unwrap();
        let mut settings = Settings::default();
        settings.privacy.protected_folders = vec![private];
        privacy::set_pin(&mut settings.privacy, "1234").unwrap();

        for opened_at_launch in [true, false] {
            let config_path = directory.path().join(if opened_at_launch {
                "launch.json"
            } else {
                "running.json"
            });
            let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
            let media = media::Worker::start(policy.clone());
            let ctx = egui::Context::default();
            let mut viewer = Viewer::new_in_context(
                ctx.clone(),
                0,
                String::new(),
                opened_at_launch.then(|| path.clone()),
                false,
                settings.clone(),
                policy,
                media,
                config_path,
            );
            if !opened_at_launch {
                viewer.open(path.clone());
            }
            let deadline = Instant::now() + Duration::from_secs(10);
            while viewer.dialog != Dialog::Unlock && Instant::now() < deadline {
                viewer.drain();
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(viewer.pending_private_open.as_ref(), Some(&path));
            assert!(viewer.dialog == Dialog::Unlock);

            let mut output = ctx.run_ui(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key: egui::Key::Escape,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |ui| viewer.keyboard(ui.ctx()),
            );
            output.textures_delta.clear();
            let closing = output
                .viewport_output
                .values()
                .any(|viewport| viewport.commands.contains(&egui::ViewportCommand::Close));
            assert_eq!(closing, opened_at_launch);
            assert!(viewer.dialog == Dialog::None);
            assert!(viewer.pending_private_open.is_none());
            assert_eq!(
                viewer.private_canvas == PrivateCanvas::Hidden,
                !opened_at_launch
            );
        }
    }

    #[test]
    fn lock_labels_private_photos_and_discards_the_result_after_navigation() {
        let (directory, mut viewer, _, _) = quality_fixture();
        let private = directory.path().join("private");
        std::fs::create_dir(&private).unwrap();
        let private_photo = private.join("photo.png");
        let public_photo = directory.path().join("photo.png");
        for path in [&private_photo, &public_photo] {
            std::fs::write(path, []).unwrap();
        }
        viewer.config.privacy.protected_folders = vec![private];

        for (path, private) in [(&private_photo, true), (&public_photo, false)] {
            viewer.displayed_path = Some(path.clone());
            viewer.lock();
            assert!(viewer.displayed_path.is_none());
            let deadline = Instant::now() + Duration::from_secs(5);
            while matches!(viewer.private_canvas, PrivateCanvas::Checking(_)) {
                assert!(Instant::now() < deadline, "lock classification timed out");
                viewer.drain();
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(viewer.private_canvas == PrivateCanvas::Hidden, private);
        }

        viewer.displayed_path = Some(private_photo);
        viewer.lock();
        let PrivateCanvas::Checking(request) = viewer.private_canvas else {
            panic!("lock must classify the displayed photo");
        };
        viewer.open_active_folder(directory.path().to_owned(), None);
        viewer
            .send
            .send(Event::LockedPhotoChecked {
                request,
                private: true,
            })
            .unwrap();
        viewer.drain();
        assert!(viewer.private_canvas == PrivateCanvas::None);
    }

    #[test]
    fn private_tree_folder_waits_for_unlock_before_opening() {
        let (directory, mut viewer, _, _) = quality_fixture();
        let folder = directory.path().join("private");
        std::fs::create_dir(&folder).unwrap();
        viewer.config.privacy.protected_folders = vec![folder.clone()];
        privacy::set_pin(&mut viewer.config.privacy, "1234").unwrap();
        *viewer.policy.write().unwrap() = privacy::snapshot(&viewer.config.privacy, false);
        let (tx, commands) = std::sync::mpsc::channel();
        viewer.library.tx = tx;

        viewer.open_folder_from_tree(folder.clone(), false);
        assert!(viewer.dialog == Dialog::Unlock);
        assert!(viewer.gallery.expanded);
        assert_eq!(
            viewer
                .pending_private_folder
                .as_ref()
                .map(|choice| &choice.path),
            Some(&folder)
        );
        let Command::GalleryGuarded(clear, _) = commands.try_recv().unwrap().1 else {
            panic!("locked folder must first clear the previous collection");
        };
        assert!(matches!(*clear, Command::Clear));
        assert!(commands.try_recv().is_err());

        viewer.dismiss_unlock_dialog();
        assert!(viewer.private_canvas == PrivateCanvas::Hidden);
        assert!(viewer.gallery.expanded);
        viewer.open_folder_from_tree(folder.clone(), false);
        viewer.complete_unlock();
        let Command::GalleryGuarded(clear, _) = commands.try_recv().unwrap().1 else {
            panic!("expected clean collection handoff");
        };
        assert!(matches!(*clear, Command::Clear));
        let Command::GalleryGuarded(open, _) = commands.try_recv().unwrap().1 else {
            panic!("unlock must resume the requested folder");
        };
        assert!(matches!(*open, Command::OpenFolder { root, .. } if root == folder));
        assert!(viewer.unlocked && viewer.gallery.expanded);
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn system_unlock_cancel_shows_pin_once_without_counting_a_failed_pin() {
        let (temp, mut viewer, _, _) = quality_fixture();
        privacy::set_pin(&mut viewer.config.privacy, "1234").unwrap();
        if cfg!(target_os = "macos") {
            viewer.config.privacy.use_touch_id = true;
        } else {
            viewer.config.privacy.use_windows_hello = true;
            viewer.hwnd = 1;
        }
        viewer.dialog = Dialog::Unlock;
        let path = temp.path().join("protected.png");
        viewer.pending_private_open = Some(path.clone());
        // Supply the native result ourselves so the test never invokes the native prompt.
        let token = viewer.prepare_system_unlock().unwrap();
        assert!(viewer.prepare_system_unlock().is_none());
        let ctx = viewer.ctx.clone();
        let pin = egui::Id::unique("viewer-auxiliary-dialog").with("pin");
        ctx.run_ui(Default::default(), |_| viewer.dialogs(&ctx))
            .textures_delta
            .clear();
        assert!(ctx.read_response(pin).is_none());

        viewer
            .send
            .send(Event::SystemUnlockFinished(token, false))
            .unwrap();
        viewer.drain();
        assert_eq!(viewer.system_unlock, SystemUnlock::PinFallback);
        assert_eq!(viewer.attempts, 0);
        assert!(Instant::now() >= viewer.retry_at);
        assert_eq!(viewer.pending_private_open.as_ref(), Some(&path));
        assert!(!viewer.unlocked);
        for _ in 0..2 {
            ctx.run_ui(Default::default(), |_| viewer.dialogs(&ctx))
                .textures_delta
                .clear();
        }
        assert!(ctx.read_response(pin).is_some());
        assert_eq!(viewer.system_unlock, SystemUnlock::PinFallback);
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn system_unlock_ignores_stale_success_and_verified_result_reopens_photo() {
        let (temp, mut viewer, media, _) = quality_fixture();
        privacy::set_pin(&mut viewer.config.privacy, "1234").unwrap();
        if cfg!(target_os = "macos") {
            viewer.config.privacy.use_touch_id = true;
        } else {
            viewer.config.privacy.use_windows_hello = true;
            viewer.hwnd = 1;
        }
        viewer.dialog = Dialog::UnlockSettings;
        let stale = viewer.prepare_system_unlock().unwrap();
        viewer.cancel_unlock();
        viewer.finish_unlock_dialog();
        assert!(viewer.dialog == Dialog::Settings);

        viewer.dialog = Dialog::Unlock;
        let path = temp.path().join("protected.png");
        viewer.pending_private_open = Some(path.clone());
        let token = viewer.prepare_system_unlock().unwrap();
        assert_ne!(token, stale);
        viewer
            .send
            .send(Event::SystemUnlockFinished(stale, true))
            .unwrap();
        viewer.drain();
        assert!(!viewer.unlocked);
        assert_eq!(viewer.system_unlock, SystemUnlock::Pending(token));

        viewer
            .send
            .send(Event::SystemUnlockFinished(token, true))
            .unwrap();
        viewer.drain();
        assert!(viewer.unlocked);
        assert!(viewer.dialog == Dialog::None);
        assert!(
            matches!(media.try_recv().unwrap(), media::Command::Load(request) if request.path == path)
        );
    }

    #[cfg(windows)]
    fn remembered_fixture() -> (tempfile::TempDir, Settings, PathBuf, PathBuf, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let private_dir = temp.path().join("private");
        std::fs::create_dir(&private_dir).unwrap();
        let private = private_dir.join("private.png");
        let public = temp.path().join("public.png");
        for path in [&private, &public] {
            image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255]))
                .save(path)
                .unwrap();
        }
        let mut settings = Settings {
            association_prompt_seen: true,
            ..Default::default()
        };
        settings.privacy.protected_folders = vec![private_dir];
        settings.privacy.session_minutes = 2;
        privacy::set_pin(&mut settings.privacy, "1234").unwrap();
        let settings_path = temp.path().join("settings.json");
        (temp, settings, settings_path, private, public)
    }
    #[cfg(windows)]
    fn remembered_viewer(
        settings: &Settings,
        settings_path: &Path,
        path: Option<PathBuf>,
    ) -> Viewer {
        let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
        let media = media::Worker::start(policy.clone());
        Viewer::new_in_context(
            egui::Context::default(),
            0,
            String::new(),
            path,
            false,
            settings.clone(),
            policy,
            media,
            settings_path.to_path_buf(),
        )
    }
    #[cfg(windows)]
    fn remembered_pump(viewer: &mut Viewer, done: impl Fn(&Viewer) -> bool) {
        let ctx = viewer.ctx.clone();
        let mut frame = eframe::Frame::_new_kittest();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 700.0),
                    )),
                    ..Default::default()
                },
                |ui| eframe::App::ui(viewer, ui, &mut frame),
            );
            out.textures_delta.clear();
            if done(viewer) {
                break;
            }
            assert!(Instant::now() < deadline, "viewer session did not settle");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    #[cfg(windows)]
    #[test]
    fn remembered_session_restores_private_and_missing_or_tampered_requires_pin() {
        let (temp, settings, settings_path, private, public) = remembered_fixture();
        {
            let mut viewer = remembered_viewer(&settings, &settings_path, None);
            viewer.complete_unlock();
        }
        let token = temp.path().join("session");
        let bytes = std::fs::read(&token).unwrap();
        {
            let mut viewer = remembered_viewer(&settings, &settings_path, Some(private.clone()));
            remembered_pump(&mut viewer, |v| v.photo.is_some() && v.unlocked);
            assert!(viewer.policy.read().unwrap().unlocked);
            assert!(viewer.dialog != Dialog::Unlock);
            assert_eq!(
                viewer.displayed_path.as_ref(),
                Some(&private.canonicalize().unwrap())
            );
            assert!(viewer.texture.is_some());
        }
        for corrupted in [false, true] {
            if corrupted {
                let mut altered = bytes.clone();
                let middle = altered.len() / 2;
                altered[middle] ^= 0x80;
                std::fs::write(&token, altered).unwrap();
            } else {
                std::fs::remove_file(&token).unwrap();
            }
            let mut viewer = remembered_viewer(&settings, &settings_path, Some(private.clone()));
            remembered_pump(&mut viewer, |v| {
                v.dialog == Dialog::Unlock && !v.privacy_session.restoring()
            });
            assert!(!viewer.unlocked);
            assert!(!viewer.policy.read().unwrap().unlocked);
            assert!(
                viewer.photo.is_none()
                    && viewer.texture.is_none()
                    && viewer.displayed_path.is_none()
            );
        }
        let mut viewer = remembered_viewer(&settings, &settings_path, Some(public.clone()));
        remembered_pump(&mut viewer, |v| {
            v.photo.is_some() && !v.privacy_session.restoring()
        });
        assert!(!viewer.unlocked && viewer.dialog != Dialog::Unlock);
        assert_eq!(
            viewer.displayed_path.as_ref(),
            Some(&public.canonicalize().unwrap())
        );
    }
    #[cfg(windows)]
    #[test]
    fn external_privacy_locks_visible_photo_and_rejects_previous_authentication_reply() {
        let (_temp, settings, settings_path, _, public) = remembered_fixture();
        settings.save_to(&settings_path).unwrap();
        let mut viewer = remembered_viewer(&settings, &settings_path, Some(public.clone()));
        viewer
            .settings_writer
            .watch_privacy(settings_path.clone(), viewer.ctx.clone());
        remembered_pump(&mut viewer, |v| v.texture.is_some());
        let previous_operation = viewer.operation_generation;
        let mut changed = settings.clone();
        changed
            .privacy
            .protected_folders
            .push(public.parent().unwrap().canonicalize().unwrap());
        changed.merge_save_to(&settings_path, &settings).unwrap();
        remembered_pump(&mut viewer, |v| v.config.privacy == changed.privacy);
        assert!(viewer.photo.is_none() && viewer.texture.is_none());
        assert!(viewer.displayed_path.is_none());
        assert!(!viewer.policy.read().unwrap().allows(&public));
        viewer
            .send
            .send(Event::Unlocked(previous_operation, true))
            .unwrap();
        viewer.drain();
        assert!(!viewer.unlocked);
        assert!(!viewer.policy.read().unwrap().allows(&public));
    }
    #[cfg(windows)]
    #[test]
    fn remembered_session_duration_only_applies_while_closed() {
        let (_temp, mut settings, settings_path, private, _) = remembered_fixture();
        crate::privacy_session::save_test_grant(&settings_path, &settings.privacy, 121);
        {
            let mut viewer = remembered_viewer(&settings, &settings_path, Some(private.clone()));
            remembered_pump(&mut viewer, |v| {
                v.dialog == Dialog::Unlock && !v.privacy_session.restoring()
            });
            assert!(!viewer.unlocked);
            assert!(viewer.photo.is_none() && viewer.texture.is_none());
        }
        settings.privacy.session_minutes = 10;
        crate::privacy_session::save_test_grant(&settings_path, &settings.privacy, 300);
        let mut viewer = remembered_viewer(&settings, &settings_path, Some(private.clone()));
        remembered_pump(&mut viewer, |v| v.photo.is_some() && v.unlocked);
        viewer.config.privacy.session_minutes = 2;
        viewer.save();
        viewer.tick_private_session();
        assert!(viewer.unlocked && viewer.policy.read().unwrap().unlocked);
        assert!(viewer.photo.is_some() && viewer.texture.is_some());
        assert!(!viewer.dialog.is_unlock());
        drop(viewer);
        settings.privacy.session_minutes = 2;
        let mut viewer = remembered_viewer(&settings, &settings_path, Some(private));
        remembered_pump(&mut viewer, |v| v.photo.is_some() && v.unlocked);
    }
    #[cfg(windows)]
    #[test]
    fn canonical_alias_does_not_duplicate_inflight_first_photo() {
        let ordinary = PathBuf::from(r"D:\Photos\image.jpg");
        let canonical = PathBuf::from(r"\\?\D:\Photos\image.jpg");
        assert!(!needs_photo_request(
            Some(&ordinary),
            &canonical,
            false,
            true
        ));
        assert!(needs_photo_request(
            Some(&ordinary),
            &canonical,
            false,
            false
        ));
    }
    #[test]
    fn privacy_pin_change_and_cancel_preserve_existing_configuration() {
        let (_temp, mut app, _, _) = quality_fixture();
        privacy::set_pin(&mut app.config.privacy, "123456").unwrap();
        app.config
            .privacy
            .protected_folders
            .push(PathBuf::from("protected"));
        app.unlocked = true;
        let old_hash = app.config.privacy.pin_hash.clone();
        app.change_pin = true;
        app.pin = "123".into();
        app.pin_confirm = "123".into();
        app.submit_privacy_pin();
        assert!(app.pin_error.is_some());
        assert_eq!(app.config.privacy.pin_hash, old_hash);
        app.pin = "1234".into();
        app.pin_confirm = "1235".into();
        app.submit_privacy_pin();
        assert!(app.pin_confirm_error.is_some());
        assert!(privacy::verify_pin(&app.config.privacy, "123456"));
        app.reset_privacy_form();
        assert_eq!(app.config.privacy.pin_hash, old_hash);
        assert_eq!(
            app.config.privacy.protected_folders,
            vec![PathBuf::from("protected")]
        );
        app.change_pin = true;
        app.pin = "1234".into();
        app.pin_confirm = "1234".into();
        app.submit_privacy_pin();
        assert!(privacy::verify_pin(&app.config.privacy, "1234"));
        assert!(!privacy::verify_pin(&app.config.privacy, "123456"));
        assert_eq!(
            app.config.privacy.protected_folders,
            vec![PathBuf::from("protected")]
        );
    }
    #[test]
    fn privacy_settings_stay_open_through_unlock_and_cancel() {
        let (temp, mut app, _commands, _ready) = quality_fixture();
        privacy::set_pin(&mut app.config.privacy, "1234").unwrap();
        app.config
            .privacy
            .protected_folders
            .push(temp.path().join("private"));
        *app.policy.write().unwrap() = privacy::snapshot(&app.config.privacy, false);
        app.dialog = Dialog::Settings;
        let ctx = app.ctx.clone();
        let category = egui::Id::unique("settings-category");
        let side_panel = egui::Id::unique("viewer-side-panel");
        let picker = egui::Id::unique("test-private-picker-row");
        ctx.data_mut(|data| data.insert_temp(category, 3usize));
        let render = |app: &mut Viewer, events: Vec<egui::Event>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 1100.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    app.keyboard(ui.ctx());
                    app.dialogs(ui.ctx());
                },
            );
            output.textures_delta.clear();
        };
        render(&mut app, vec![]);
        render(&mut app, vec![]);
        let original_rect = ctx.memory(|memory| memory.area_rect(side_panel)).unwrap();
        let unlock = ctx
            .data(|data| {
                data.get_temp::<egui::Rect>(egui::Id::unique("test-privacy-unlock-button"))
            })
            .unwrap()
            .center();
        let pointer = |pressed| egui::Event::PointerButton {
            pos: unlock,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        render(
            &mut app,
            vec![egui::Event::PointerMoved(unlock), pointer(true)],
        );
        render(&mut app, vec![pointer(false)]);
        assert!(app.dialog == Dialog::UnlockSettings);
        render(&mut app, vec![]);
        assert_eq!(
            ctx.memory(|memory| memory.area_rect(side_panel)),
            Some(original_rect)
        );
        assert!(
            ctx.data(|data| data.get_temp::<(egui::Rect, egui::Rect)>(picker))
                .is_none()
        );

        let token = app.operation_generation;
        app.send.send(Event::Unlocked(token, false)).unwrap();
        app.drain();
        assert!(app.dialog == Dialog::UnlockSettings && !app.unlocked);
        render(
            &mut app,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(app.dialog == Dialog::Settings);
        app.send.send(Event::Unlocked(token, true)).unwrap();
        app.drain();
        assert!(!app.unlocked);
        render(&mut app, vec![]);
        render(
            &mut app,
            vec![egui::Event::PointerMoved(unlock), pointer(true)],
        );
        render(&mut app, vec![pointer(false)]);
        assert!(app.dialog == Dialog::UnlockSettings);
        app.retry_at = Instant::now();
        app.pin = "1234".into();
        app.unlock();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !app.unlocked && Instant::now() < deadline {
            app.drain();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(app.dialog == Dialog::Settings && app.unlocked);
        render(&mut app, vec![]);
        assert_eq!(ctx.data(|data| data.get_temp::<usize>(category)), Some(3));
        assert_eq!(
            ctx.memory(|memory| memory.area_rect(side_panel)),
            Some(original_rect)
        );
        assert!(
            ctx.data(|data| data.get_temp::<(egui::Rect, egui::Rect)>(picker))
                .is_some()
        );
    }

    #[test]
    fn private_picker_result_requires_active_unlocked_form_and_current_generation() {
        let (_temp, mut app, _, _) = quality_fixture();
        app.unlocked = true;
        app.sync_unlocked_privacy_policy();
        app.dialog = Dialog::Settings;
        app.ctx
            .data_mut(|d| d.insert_temp(egui::Id::unique("settings-category"), 3usize));
        let epoch = app.policy.read().unwrap().epoch;
        app.private_picker_generation = 2;
        app.private_picker_busy = true;
        assert!(
            app.send
                .send(Event::PrivateFolderPicked(
                    2,
                    epoch,
                    Ok(Some(PathBuf::from("chosen")))
                ))
                .is_ok()
        );
        app.drain();
        assert_eq!(app.new_private, "chosen");
        assert!(
            app.send
                .send(Event::PrivateFolderPicked(2, epoch, Ok(None)))
                .is_ok()
        );
        app.drain();
        assert_eq!(app.new_private, "chosen");
        app.reset_privacy_form();
        assert!(
            app.send
                .send(Event::PrivateFolderPicked(
                    2,
                    epoch,
                    Ok(Some(PathBuf::from("stale")))
                ))
                .is_ok()
        );
        app.drain();
        assert!(app.new_private.is_empty());
        let current = app.private_picker_generation;
        app.lock();
        assert!(
            app.send
                .send(Event::PrivateFolderPicked(
                    current,
                    epoch,
                    Ok(Some(PathBuf::from("locked")))
                ))
                .is_ok()
        );
        app.drain();
        assert!(app.new_private.is_empty());
    }

    #[test]
    fn private_directory_validation_is_background_and_stale_result_is_ignored() {
        let (_temp, mut app, _, _) = quality_fixture();
        app.unlocked = true;
        app.sync_unlocked_privacy_policy();
        let (started, wait_started) = std::sync::mpsc::channel();
        let (release, wait_release) = std::sync::mpsc::channel();
        app.validate_private_directory_with("C:\\pending".into(), move |path| {
            started.send(()).unwrap();
            wait_release.recv().unwrap();
            Ok(path)
        });
        wait_started.recv_timeout(Duration::from_secs(2)).unwrap();
        app.lock();
        release.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while !app.private_validation_lanes.is_empty() && Instant::now() < deadline {
            app.drain();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(app.private_validation_lanes.is_empty());
        assert!(app.config.privacy.protected_folders.is_empty());
    }
    #[test]
    fn unchanged_privacy_settings_frames_keep_epoch_and_media_proof() {
        let (temp, mut app, _, _) = quality_fixture();
        app.config.privacy.pin_hash = Some("fixture".into());
        app.unlocked = true;
        app.sync_unlocked_privacy_policy();
        let before = app.policy.read().unwrap().epoch;
        let path = temp.path().join("photo.jpg");
        let proof = privacy::authorize_worker(&app.policy, &path).unwrap();
        app.dialog = Dialog::Settings;
        let ctx = app.ctx.clone();
        ctx.data_mut(|data| data.insert_temp(egui::Id::unique("settings-category"), 3usize));
        for _ in 0..3 {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 900.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    app.side_panel(ui.ctx());
                },
            );
            out.textures_delta.clear();
        }
        assert_eq!(app.policy.read().unwrap().epoch, before);
        assert!(privacy::accept_authorized(&app.policy, &proof, &path));
    }
    #[test]
    fn loading_gallery_is_painted_immediately_in_every_collection_context() {
        for context in [
            crate::gallery::Context::Folder,
            crate::gallery::Context::Slideshow,
            crate::gallery::Context::Playback,
        ] {
            let (temp, mut app, _, _) = quality_fixture();
            let ctx = app.ctx.clone();
            app.path = Some(temp.path().join("old.png"));
            app.gallery.context = context;
            app.gallery
                .set_source(crate::gallery::Source::Paths(Arc::new(vec![
                    app.path.clone().unwrap(),
                ])));
            app.busy = true;
            app.gallery_dirty = true;
            app.library.progress.store(1234, Ordering::Relaxed);
            app.gallery_expand();
            let mut native = eframe::Frame::_new_kittest();
            for _ in 0..2 {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1280.0, 900.0),
                        )),
                        ..Default::default()
                    },
                    |ui| eframe::App::ui(&mut app, ui, &mut native),
                );
                output.textures_delta.clear();
            }
            // A new policy epoch must be adopted even while the loading view
            // defers source refresh; protected paths cannot return via a stale source.
            let privacy = crate::privacy::PrivacyConfig {
                protected_folders: vec![temp.path().to_path_buf()],
                ..Default::default()
            };
            *app.policy.write().unwrap() = crate::privacy::snapshot(&privacy, false);
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 900.0),
                    )),
                    ..Default::default()
                },
                |ui| eframe::App::ui(&mut app, ui, &mut native),
            );
            output.textures_delta.clear();
            assert!(
                !app.gallery.sync_policy(&app.policy),
                "pending gallery must already adopt the changed policy"
            );
            assert!(app.gallery.expanded && app.gallery_open_pending);
            assert!(
                app.gallery.source.is_none(),
                "must not show stale photographs: folder={} slideshow={} playback={}",
                context == crate::gallery::Context::Folder,
                context == crate::gallery::Context::Slideshow,
                context == crate::gallery::Context::Playback
            );
            assert!(
                ctx.memory(|m| m.area_rect(egui::Id::unique("gallery-panel")))
                    .is_some(),
                "gallery header must actually render"
            );
            assert!(
                ctx.data(|d| d.get_temp::<String>(egui::Id::unique("gallery-loading-test")))
                    .is_some(),
                "loading feedback must actually render"
            );
        }
    }
}
