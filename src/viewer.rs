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
    path::PathBuf,
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
const GOLD: Color32 = Color32::from_rgb(225, 190, 116);

fn photo_click_direction(response: &egui::Response) -> Option<i64> {
    if response.clicked_by(egui::PointerButton::Primary) {
        Some(-1)
    } else if response.clicked_by(egui::PointerButton::Secondary) {
        Some(1)
    } else {
        None
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Dialog {
    None,
    Settings,
    Rename,
    Move,
    Slideshow,
    Unlock,
    Help,
    Browse,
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
struct SnackbarVisual {
    notice: DeleteNotice,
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
struct ImageTransition {
    started: Instant,
    style: TransitionStyle,
    opening: bool,
    direction: i32,
    previous: Option<PreviousFrame>,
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
    state: Option<crate::crop_ui::State>,
    old_view: (bool, f32, Vec2, bool),
    token: u64,
    cancel: Arc<AtomicBool>,
    saving: bool,
    message: Option<String>,
}
enum CropCompletion {
    Saved,
    Reset,
    Exported(PathBuf, Vec<String>),
    Cancelled,
}
enum Event {
    CropHints(u64, crate::crop_edges::Hints),
    CropFinished(u64, Result<CropCompletion, String>),
    OpenWithListed(PathBuf, Result<Vec<crate::open_with::Handler>, String>),
    OpenWithInvoked(Result<(), String>),
    Copied(Result<(), String>),
    SourceOrders(Vec<(PathBuf, SlideshowOrder, bool)>),
    Listing(u64, BrowseResult),
    FolderPicked(u64, u64, bool, Result<Option<PathBuf>, String>),
    Moved(u64, PathBuf, Result<PathBuf, String>),
    Rotated(Result<(), String>),
    Unlocked(u64, bool),
    Error(u64, String),
}
pub fn run() -> eframe::Result {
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
    let slide = args.first().is_some_and(|s| s == "--slideshow");
    let path = args.get(usize::from(slide)).map(PathBuf::from);
    crate::startup_profile::mark("args_ready");
    let (config, settings_warning) = {
        let _s = crate::startup_profile::span("settings_load");
        Settings::load_with_warning()
    };
    let renderer_preference = config.renderer;
    let renderer_override = std::env::var_os("ATOMIMAGEVIEWER_RENDERER").is_some();
    let fallback_marker = std::env::var_os("ATOMIMAGEVIEWER_RENDERER_FALLBACK").is_some();
    let benchmark_override = cfg!(feature = "benchmark-backends")
        && std::env::var_os("ATOMIMAGEVIEWER_BENCH_BACKEND").is_some();
    let created = Arc::new(AtomicBool::new(false));
    let created_in_closure = created.clone();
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
        .with_fullscreen(config.fullscreen)
        .with_title(&crate::identity::app().display_name)
        .with_min_inner_size([760.0, 520.0]);
    if !config.fullscreen {
        // On Windows, applying the normal size can override initial fullscreen.
        viewport = viewport.with_inner_size([1280.0, 820.0]);
    }
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: crate::gpu_options::configuration(renderer_preference),
        viewport,
        ..Default::default()
    };
    drop(_options_span);
    crate::startup_profile::mark("framework_run_begin");
    let result = eframe::run_native(
        &crate::identity::app().app_id,
        options,
        Box::new(move |cc| {
            created_in_closure.store(true, Ordering::Release);
            crate::startup_profile::mark("creation_context_ready");
            let mut app = Viewer::new(cc, path, slide, config, policy, media);
            app.settings_warning = settings_warning;
            crate::startup_profile::mark("viewer_construct_end_closure");
            app.started = started;
            Ok(Box::new(app))
        }),
    );
    if crate::gpu_options::should_fallback(
        renderer_preference,
        renderer_override,
        benchmark_override,
        fallback_marker,
        created.load(Ordering::Acquire),
        result.is_err(),
    ) && let Ok(executable) = std::env::current_exe()
        && crate::gpu_options::fallback_command(&executable, &args)
            .spawn()
            .is_ok()
    {
        return Ok(());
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
fn needs_photo_request(
    current: Option<&PathBuf>,
    requested: &PathBuf,
    has_photo: bool,
    in_flight: bool,
) -> bool {
    current != Some(requested) || (!has_photo && !in_flight)
}
struct Viewer {
    config: Settings,
    settings_warning: bool,
    settings_path: PathBuf,
    renderer_info: String,
    unlocked: bool,
    policy: Arc<RwLock<privacy::PrivacySnapshot>>,
    media: media::Worker,
    library: library::Worker,
    deletion: crate::deletion::Worker,
    delete_pending: bool,
    delete_capture: Option<PreviousFrame>,
    feedback: Option<Feedback>,
    restore_feedback_path: Option<PathBuf>,
    undo_generation: Option<u64>,
    copy_pending: bool,
    open_with_path: Option<PathBuf>,
    open_with_loading: bool,
    open_with_entries: Vec<OpenWithEntry>,
    open_with_error: Option<String>,
    delete_notices: Vec<DeleteNotice>,
    snackbar_visual: Option<SnackbarVisual>,
    deferred_restores: Vec<PathBuf>,
    events: mpsc::Receiver<Event>,
    send: mpsc::Sender<Event>,
    ctx: egui::Context,
    hwnd: isize,
    media_keys: MediaKeys,
    generation: u64,
    photo_request: u64,
    photo_in_flight: bool,
    pending_prefetch: Vec<PathBuf>,
    view: Option<library::View>,
    collection_active: bool,
    gallery: crate::gallery::State,
    gallery_current: Option<PathBuf>,
    gallery_dirty: bool,
    playback_request: Option<(u64, PathBuf, PathBuf, u64, usize)>,
    playback_request_id: u64,
    grid_request_serial: u64,
    grid_inflight: Option<(u64, u64)>,
    grid_continue: Option<u64>,
    grid_click: Option<crate::gallery::Item>,
    grid_verifying: bool,
    planned_navigation: Option<u64>,
    planned_warning: Option<String>,
    grid_seed: Option<(Arc<crate::slideshow::PlaybackPreview>, u64)>,
    gallery_open_pending: bool,
    crop_session: Option<CropSession>,
    crop_serial: u64,
    crop_notice: Option<String>,
    sidecar_notice: Option<(String, Instant)>,
    source_progress: Vec<SourceProgress>,
    source_progress_token: u64,
    progress_dialog_open: bool,
    path: Option<PathBuf>,
    displayed_path: Option<PathBuf>,
    displayed_pixels: Option<Arc<egui::ColorImage>>,
    texture: Option<egui::TextureHandle>,
    transition: Option<ImageTransition>,
    navigation_direction: i32,
    photo: Option<Arc<media::Photo>>,
    status: String,
    busy: bool,
    overlay: bool,
    dialog: Dialog,
    rename: String,
    move_target: String,
    pin: String,
    pin_confirm: String,
    new_private: String,
    browse_generation: u64,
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
    fit: bool,
    zoom: f32,
    pan: Vec2,
    ui_zoom: f32,
    include_exif: bool,
    resolving_source_orders: bool,
    started: Instant,
    first_drawn: bool,
    ui_frames: u64,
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
    ) -> Self {
        let _construct = crate::startup_profile::span("viewer_construct");
        if let (Some(state), Some(path)) = (
            &cc.wgpu_render_state,
            std::env::var_os("LUMENVIEW_ADAPTER_METRICS"),
        ) {
            let info = state.adapter.get_info();
            let _=std::fs::write(path,serde_json::json!({"name":info.name,"backend":format!("{:?}",info.backend),"device_type":format!("{:?}",info.device_type)}).to_string());
        }
        let renderer_info = cc
            .wgpu_render_state
            .as_ref()
            .map(|state| {
                let info = state.adapter.get_info();
                format!("{} ({:?})", info.name, info.backend)
            })
            .unwrap_or_else(|| "Nedostupné".to_owned());
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let hwnd = cc
            .window_handle()
            .ok()
            .and_then(|h| match h.as_raw() {
                RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
                _ => None,
            })
            .unwrap_or(0);
        Self::new_in_context(
            cc.egui_ctx.clone(),
            hwnd,
            renderer_info,
            path,
            slide,
            config,
            policy,
            media,
            Settings::path(),
        )
    }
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
        let _styles = crate::startup_profile::span("styles_config");
        let mut v = egui::Visuals::dark();
        v.panel_fill = Color32::from_rgb(12, 14, 18);
        v.window_fill = Color32::from_rgb(24, 27, 33);
        v.selection.bg_fill = Color32::from_rgb(90, 73, 43);
        v.selection.stroke.color = GOLD;
        v.widgets.active.fg_stroke.color = GOLD;
        ctx.set_visuals(v);
        ctx.style_mut_of(egui::Theme::Dark, |s| {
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
        let deletion = {
            let _s = crate::startup_profile::span("deletion_worker_start");
            crate::deletion::Worker::new(
                ctx.clone(),
                policy.clone(),
                settings_path.parent().unwrap().to_path_buf(),
            )
        };
        let (send, events) = mpsc::channel();
        let mut app = Self {
            settings_warning: false,
            config,
            settings_path,
            renderer_info,
            unlocked: false,
            policy,
            media,
            library,
            deletion,
            delete_pending: false,
            delete_capture: None,
            feedback: None,
            restore_feedback_path: None,
            undo_generation: None,
            copy_pending: false,
            open_with_path: None,
            open_with_loading: false,
            open_with_entries: Vec::new(),
            open_with_error: None,
            delete_notices: vec![],
            snackbar_visual: None,
            deferred_restores: vec![],
            events,
            send,
            ctx: ctx.clone(),
            hwnd,
            media_keys: {
                let _s = crate::startup_profile::span("media_keys_install");
                MediaKeys::install(hwnd, ctx.clone())
            },
            generation: 0,
            photo_request: 0,
            photo_in_flight: false,
            pending_prefetch: vec![],
            view: None,
            collection_active: false,
            gallery: crate::gallery::State::default(),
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
            crop_session: None,
            crop_serial: 0,
            crop_notice: None,
            sidecar_notice: None,
            source_progress: Vec::new(),
            source_progress_token: 0,
            progress_dialog_open: false,
            path: None,
            displayed_path: None,
            displayed_pixels: None,
            texture: None,
            transition: None,
            navigation_direction: 1,
            photo: None,
            status: "Připraveno".into(),
            busy: false,
            overlay: false,
            dialog: Dialog::None,
            rename: String::new(),
            move_target: String::new(),
            pin: String::new(),
            pin_confirm: String::new(),
            new_private: String::new(),
            browse_generation: 0,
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
            fit: true,
            zoom: 1.0,
            pan: Vec2::ZERO,
            ui_zoom,
            include_exif: false,
            resolving_source_orders: false,
            started: Instant::now(),
            first_drawn: false,
            ui_frames: 0,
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
        app.descending = app.config.descending;
        app.sort = Sort::ALL
            .into_iter()
            .find(|s| format!("{s:?}") == app.config.sort)
            .unwrap_or(Sort::Name);
        if let Some(p) = path {
            let _s = crate::startup_profile::span("initial_open");
            if slide {
                app.open_catalog(p, false)
            } else {
                app.open(p)
            }
        }
        app
    }
    fn allowed(&self, p: &std::path::Path) -> bool {
        self.policy.read().is_ok_and(|s| s.allows(p))
    }
    fn restore_button_ready(&self, ctx: &egui::Context) -> bool {
        if let Some(first_photo_at) = self.first_photo_at {
            let remaining = Duration::from_millis(200).saturating_sub(first_photo_at.elapsed());
            if !remaining.is_zero() {
                ctx.request_repaint_after(remaining);
                return false;
            }
        } else if self.busy || self.photo.is_some() {
            return false;
        }
        true
    }
    fn finish_transition(&mut self) {
        self.transition = None;
    }
    fn tick_transition(&mut self) {
        if let Some(transition) = &self.transition {
            if self.config.reduce_motion
                || motion::elapsed_progress(
                    transition.started.elapsed(),
                    u64::from(self.config.transition_ms.clamp(100, 1000)),
                ) >= 1.0
            {
                self.finish_transition();
            } else {
                self.ctx.request_repaint_after(Duration::from_millis(16));
            }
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
                viewport,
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
                viewport,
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
    fn keyboard_zoom_factor(event: &egui::Event) -> Option<f32> {
        if let egui::Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } = event
            && !modifiers.ctrl
            && !modifiers.alt
            && !modifiers.command
            && !modifiers.mac_cmd
        {
            match key {
                egui::Key::Plus => Some(1.2),
                egui::Key::Minus => Some(1.0 / 1.2),
                _ => None,
            }
        } else {
            None
        }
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
    #[cfg(feature = "motion-benchmark")]
    fn paint_photo(&self, ui: &egui::Ui, viewport: egui::Rect) -> bool {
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
                .map(|t| {
                    motion::sample(
                        t.style,
                        motion::elapsed_progress(
                            t.started.elapsed(),
                            u64::from(self.config.transition_ms.clamp(100, 1000)),
                        ),
                        t.direction,
                        t.opening,
                        self.config.reduce_motion,
                    )
                })
                .unwrap_or_else(|| motion::sample(TransitionStyle::None, 1.0, 1, false, true))
        });
        if self.motion_workload.is_some_and(|w| w.two_layers) {
            let rect = Self::photo_rect(
                viewport,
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
                viewport,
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
                viewport,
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
                viewport,
                photo.original,
                ui.ctx().pixels_per_point(),
                self.fit,
                self.zoom,
                self.pan,
            )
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
        sample.new_alpha > 0.0
    }
    #[cfg(not(feature = "motion-benchmark"))]
    fn paint_photo(&self, ui: &egui::Ui, viewport: egui::Rect) -> bool {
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
            .map(|t| {
                motion::sample(
                    t.style,
                    motion::elapsed_progress(
                        t.started.elapsed(),
                        u64::from(self.config.transition_ms.clamp(100, 1000)),
                    ),
                    t.direction,
                    t.opening,
                    self.config.reduce_motion,
                )
            })
            .unwrap_or_else(|| motion::sample(TransitionStyle::None, 1.0, 1, false, true));
        if let Some(previous) = self
            .transition
            .as_ref()
            .and_then(|t| t.previous.as_ref())
            .filter(|p| self.allowed(&p.path))
        {
            let rect = Self::photo_rect(
                viewport,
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
            viewport,
            photo.original,
            ui.ctx().pixels_per_point(),
            self.fit,
            self.zoom,
            self.pan,
        );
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
        sample.new_alpha > 0.0
    }
    fn gallery_reset(&mut self, context: crate::gallery::Context) {
        self.grid_inflight = None;
        self.grid_continue = None;
        self.grid_click = None;
        self.grid_verifying = false;
        self.gallery.invalidate();
        self.gallery.context = context;
        match context {
            crate::gallery::Context::Playback => {
                self.grid_seed = None;
                self.playback_request = None;
            }
            crate::gallery::Context::Folder => {
                let _ = self.library.tx.send((
                    self.gallery.generation,
                    Command::GalleryFolderSnapshot {
                        path: self.path.clone(),
                        sort: self.sort,
                        descending: self.descending,
                    },
                ));
            }
            crate::gallery::Context::Favorites => {
                self.gallery
                    .set_source(crate::gallery::Source::Favorites(Arc::new(
                        self.config.favorites.clone(),
                    )))
            }
            crate::gallery::Context::Slideshow
                if self.collection_active
                    && self.view.as_ref().is_some_and(|v| v.catalog && !v.mixed) =>
            {
                self.gallery
                    .set_source(crate::gallery::Source::Catalogs(vec![
                        self.view.as_ref().unwrap().root.clone(),
                    ]));
            }
            crate::gallery::Context::Slideshow => {
                self.gallery.set_source(crate::gallery::Source::Catalogs(
                    self.config
                        .slideshow_sources
                        .iter()
                        .filter(|s| s.enabled && s.weight > 0)
                        .map(|s| s.root.clone())
                        .collect(),
                ))
            }
        }
    }
    fn gallery_expand(&mut self) {
        if self.busy || self.gallery_dirty {
            self.gallery_open_pending = true;
            self.gallery.expanded = false;
            self.playing = false;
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
            self.gallery_select(item);
        }
    }
    fn gallery_select(&mut self, item: crate::gallery::Item) {
        let opening_from_grid = self.gallery.expanded;
        if opening_from_grid {
            self.clear();
            self.feedback = None;
            self.restore_feedback_path = None;
            self.busy = true;
        }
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
                    self.status = "Přecházím v pořadí přehrávání…".into();
                }
            } else if opening_from_grid {
                self.request(item.path, vec![]);
            }
            return;
        }
        if self.gallery.context == crate::gallery::Context::Folder
            && self
                .view
                .as_ref()
                .is_some_and(|v| v.catalog || v.mixed || v.root.as_os_str().is_empty())
        {
            self.collection_active = false;
            self.command(Command::Open(item.path, self.sort, self.descending));
            return;
        }
        match self.gallery.context {
            crate::gallery::Context::Favorites => {
                self.collection_active = false;
                self.command(Command::Favorites(self.config.favorites.clone()));
            }
            crate::gallery::Context::Slideshow
                if !self.collection_active || !self.view.as_ref().is_some_and(|v| v.mixed) =>
            {
                let Some(root) = item.root.clone() else {
                    self.status = "Chybí zdroj".into();
                    self.busy = false;
                    return;
                };
                self.collection_active = true;
                self.command(Command::GalleryMix {
                    sources: self.config.slideshow_sources.clone(),
                    exif: self.include_exif,
                    favorites: self.config.favorites.clone(),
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
        if let Err(e) = self.config.save_to(&self.settings_path) {
            self.status = format!("Nastavení nelze uložit: {e}");
        }
    }
    fn command(&mut self, c: Command) {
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
                | Command::Mix { .. }
                | Command::GalleryMix { .. }
                | Command::SourceOrder { .. }
                | Command::StageDelete(..)
                | Command::UndoDelete(..)
                | Command::UndoDeleteKeepingSelection(..)
                | Command::CommitDelete(..)
                | Command::Favorites(..)
                | Command::Sort(..)
                | Command::Star(..)
                | Command::Relocate(..)
                | Command::Clear
        ) {
            let ack = self.gallery.invalidate_release();
            self.gallery_dirty = true;
            self.generation += 1;
            self.busy = true;
            let _ = self.library.tx.send((
                self.generation,
                Command::GalleryGuarded(Box::new(c), std::sync::Mutex::new(ack)),
            ));
            return;
        }
        self.generation += 1;
        self.busy = true;
        let _ = self.library.tx.send((self.generation, c));
    }
    fn draw_crop_ui(
        &mut self,
        ui: &mut egui::Ui,
        viewport: egui::Rect,
        photo_viewport: egui::Rect,
    ) {
        let Some(session) = &mut self.crop_session else {
            return;
        };
        let mut action = crate::crop_ui::Action::None;
        let mut controls = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("crop-editor")
                .max_rect(viewport.shrink(12.0))
                .layout(egui::Layout::top_down(egui::Align::LEFT)),
        );
        controls.label(egui::RichText::new("Ořez · originál zůstane beze změny").strong());
        if session.state.is_none() {
            controls.horizontal(|ui| {
                ui.spinner();
                ui.label("Načítám neoříznutý originál…");
                if ui.button("Zrušit").clicked() {
                    action = crate::crop_ui::Action::Cancel;
                }
            });
        } else if let (Some(state), Some(texture), Some(photo)) =
            (&mut session.state, &self.texture, &self.photo)
        {
            let image_rect = Self::photo_rect(
                photo_viewport,
                photo.original,
                ui.ctx().pixels_per_point(),
                true,
                1.0,
                Vec2::ZERO,
            );
            action = state.show(
                &mut controls,
                texture.id(),
                image_rect,
                session.original,
                photo.pixels.size,
                session.saving,
            );
            if session.saving {
                controls.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Ukládám…");
                    if ui.button("Zrušit ukládání").clicked() {
                        action = crate::crop_ui::Action::Cancel;
                    }
                });
            }
        }
        if let Some(message) = &session.message {
            controls.colored_label(Color32::LIGHT_RED, message);
        }
        controls.small("Táhněte za roh nebo okraj. Alt vypne přichytávání; podržení u hrany umožní přesné doladění. Šipky: 1 px, Shift: 10 px.");
        self.crop_action(action);
    }
    fn begin_crop(&mut self) {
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
            state: None,
            old_view: (self.fit, self.zoom, self.pan, self.overlay),
            token: self.crop_serial,
            cancel: Arc::new(AtomicBool::new(false)),
            saving: false,
            message: None,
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
        self.status = "Načítám originál pro ořez…".into();
    }
    fn cancel_crop(&mut self, reload: bool) {
        let Some(session) = self.crop_session.take() else {
            return;
        };
        session.cancel.store(true, Ordering::Release);
        (self.fit, self.zoom, self.pan, self.overlay) = session.old_view;
        if reload && self.allowed(&session.path) {
            self.reload_cropped_photo(session.path);
        }
    }
    fn reload_cropped_photo(&mut self, path: PathBuf) {
        self.photo_request = self.photo_request.wrapping_add(1);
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
            session.message = Some("Zdroj se změnil; načetl se aktuální originál.".into());
        }
        session.identity = photo.source_identity.clone();
        session.original = photo.source_original;
        session.orientation = photo.source_orientation;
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
            if !policy.read().is_ok_and(|p| p.allows(&path)) {
                return;
            }
            let hints = crate::crop_edges::detect(&pixels, &cancel);
            if !cancel.load(Ordering::Acquire) && policy.read().is_ok_and(|p| p.allows(&path)) {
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
        session.message = None;
        let (path, identity, original, orientation, token, cancel) = (
            session.path.clone(),
            session.identity.clone(),
            session.original,
            session.orientation,
            session.token,
            session.cancel.clone(),
        );
        let (policy, send, ctx) = (self.policy.clone(), self.send.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let result = (|| -> anyhow::Result<CropCompletion> {
                match action {
                    Action::Save(bounds) => {
                        crate::crop_edits::save(
                            &path,
                            &identity,
                            original,
                            orientation,
                            bounds,
                            &policy,
                            &cancel,
                        )?;
                        Ok(CropCompletion::Saved)
                    }
                    Action::Reset => {
                        crate::crop_edits::reset(
                            &path,
                            &identity,
                            original,
                            orientation,
                            &policy,
                            &cancel,
                        )?;
                        Ok(CropCompletion::Reset)
                    }
                    Action::Export(bounds) => {
                        let destination = crate::native_dialog::save_copy_path(&path)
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
        if !self.allowed(&p) {
            self.clear();
            self.status = "Položka je zamčená nebo nedostupná".into();
            return;
        }
        self.photo_request += 1;
        self.finish_transition();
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
    }
    fn clear(&mut self) {
        self.cancel_crop(false);
        self.finish_transition();
        self.animation = None;
        self.photo_request += 1;
        self.photo_in_flight = false;
        self.pending_prefetch.clear();
        self.path = None;
        self.displayed_path = None;
        self.displayed_pixels = None;
        self.photo = None;
        self.texture = None;
        self.pan = Vec2::ZERO;
    }
    fn open(&mut self, p: PathBuf) {
        self.feedback = None;
        self.delete_capture = None;
        self.restore_feedback_path = None;
        self.cancel_crop(false);
        let p = p.canonicalize().unwrap_or(p);
        if !self.allowed(&p) {
            self.status = "Složka je zamčená nebo nedostupná".into();
            self.dialog = Dialog::Unlock;
            return;
        }
        self.library.cancel.store(true, Ordering::Relaxed);
        self.collection_active = false;
        self.playing = false;
        self.view = None;
        if p.is_file() && crate::files::is_image(&p) {
            self.request(p.clone(), vec![]);
        } else if p.file_name().is_some_and(|n| n == ".lumenview.sqlite") {
            if let Some(root) = p.parent() {
                self.open_catalog(root.to_owned(), false);
            }
            return;
        }
        self.command(Command::Open(p, self.sort, self.descending));
    }
    fn open_catalog(&mut self, root: PathBuf, scan: bool) {
        self.feedback = None;
        self.delete_capture = None;
        self.restore_feedback_path = None;
        let root = root.canonicalize().unwrap_or(root);
        if !self.allowed(&root) {
            self.status = "Složka je zamčená nebo nedostupná".into();
            self.dialog = Dialog::Unlock;
            return;
        }
        self.library.cancel.store(true, Ordering::Relaxed);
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
            "Skenování složek…"
        } else {
            "Otevírání indexu…"
        }
        .into();
        self.command(Command::Catalog {
            root,
            scan,
            exif: self.include_exif || source.order == SlideshowOrder::Exif,
            order: source.order,
            descending: source.descending,
            favorites: self.config.favorites.clone(),
        });
    }
    fn mix_sources(&self) -> Vec<SlideshowSource> {
        self.config
            .slideshow_sources
            .iter()
            .filter(|s| s.enabled && s.weight > 0 && self.allowed(&s.root))
            .cloned()
            .collect()
    }
    fn update_mix(&mut self) {
        if self.collection_active {
            let sources = self.mix_sources();
            if sources.is_empty() {
                self.playing = false;
                self.status = "Vyberte alespoň jednu povolenou složku s nenulovou vahou".into();
            }
            self.command(Command::Mix {
                sources,
                exif: self.include_exif,
                favorites: self.config.favorites.clone(),
            });
        }
    }
    fn open_mixed(&mut self) {
        let sources = self.mix_sources();
        if sources.is_empty() {
            self.playing = false;
            self.status = "Vyberte alespoň jednu povolenou složku s nenulovou vahou".into();
            return;
        }
        self.library.cancel.store(true, Ordering::Relaxed);
        self.collection_active = true;
        self.clear();
        self.view = None;
        self.playing = self.config.slideshow_mode == SlideshowMode::Automatic;
        self.slideshow_at = Instant::now();
        self.status = "Otevírání indexů…".into();
        self.command(Command::Mix {
            sources,
            exif: self.include_exif,
            favorites: self.config.favorites.clone(),
        });
    }
    fn add_source(&mut self, root: PathBuf) {
        if !self.allowed(&root) {
            self.status = "Složka je zamčená nebo nedostupná".into();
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
        Settings::remember(&mut self.config.slideshow_roots, root);
        self.save();
        self.update_mix();
        self.refresh_source_progress();
    }
    fn source_order(&mut self, source: SlideshowSource, reshuffle: bool) {
        if self.allowed(&source.root) {
            self.slideshow_at = Instant::now();
            self.command(Command::SourceOrder {
                root: source.root,
                order: source.order,
                descending: source.descending,
                reshuffle,
                exif: self.include_exif,
                favorites: self.config.favorites.clone(),
            });
            self.refresh_source_progress();
        }
    }
    fn refresh_source_progress(&mut self) {
        self.source_progress_token = self.source_progress_token.wrapping_add(1);
        let roots = self
            .config
            .slideshow_sources
            .iter()
            .filter(|s| self.allowed(&s.root))
            .map(|s| s.root.clone())
            .collect();
        let _ = self.library.tx.send((
            self.source_progress_token,
            Command::ReadSourceProgress(roots),
        ));
    }
    fn merge_source_progress(&mut self, progress: Vec<SourceProgress>) {
        for row in progress {
            if !self.allowed(&row.root) {
                continue;
            }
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
        if self.allowed(&root) {
            self.slideshow_at = Instant::now();
            self.command(Command::ResetSource(root));
            self.refresh_source_progress();
        }
    }

    fn resolve_source_orders(&mut self) {
        if self.resolving_source_orders {
            return;
        }
        let roots: Vec<_> = self
            .config
            .slideshow_sources
            .iter()
            .filter(|s| s.order == SlideshowOrder::Stored && self.allowed(&s.root))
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
                if policy.read().is_ok_and(|p| p.allows(&root)) {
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
        if playing {
            self.config.slideshow_mode = SlideshowMode::Automatic;
        }
        self.slideshow_at = Instant::now();
        self.save();
    }
    fn start_selected_slideshow(&mut self) {
        if !self.collection_active || !self.view.as_ref().is_some_and(|v| v.mixed) {
            if self.mix_sources().is_empty() {
                self.playing = false;
                self.status = "Zapněte alespoň jednu složku slideshow s nenulovou vahou".into();
                return;
            }
            self.open_mixed();
        }
        self.set_playing(true);
    }
    fn interval_control(&mut self, ui: &mut egui::Ui) {
        if ui
            .add(
                egui::Slider::new(&mut self.config.slideshow_seconds, 0.5..=60.0)
                    .text("Sekund na fotografii"),
            )
            .changed()
        {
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
        self.browse_clear();
        if folder {
            let token = self.browse_generation;
            let operation = self.operation_generation;
            let initial = self
                .path
                .as_ref()
                .and_then(|p| p.parent())
                .map(|p| p.to_owned());
            let send = self.send.clone();
            let ctx = self.ctx.clone();
            let hwnd = self.hwnd;
            let policy = self.policy.clone();
            std::thread::spawn(move || {
                let result = crate::native_dialog::pick_folder(hwnd, initial)
                    .map_err(|e| e.to_string())
                    .and_then(|picked| {
                        picked
                            .map(|path| {
                                let path = path.canonicalize().map_err(|e| e.to_string())?;
                                if !path.is_dir()
                                    || !policy.read().is_ok_and(|snapshot| snapshot.allows(&path))
                                {
                                    return Err("Složka je zamčená nebo nedostupná".to_owned());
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
        self.source_progress_token = self.source_progress_token.wrapping_add(1);
        self.source_progress.clear();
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
        self.collection_active = false;
        *self.policy.write().unwrap() = privacy::snapshot(&self.config.privacy, false);
        self.library.cancel.store(true, Ordering::Relaxed);
        self.playing = false;
        self.clear();
        self.view = None;
        self.command(Command::Clear);
        self.dialog = Dialog::None;
        self.pin.clear();
        self.pin_confirm.clear();
        self.rename.clear();
        self.move_target.clear();
        self.new_private.clear();
        self.browse_clear();
        self.operation_generation += 1;
        self.status = "Soukromé složky zamčeny".into();
    }
    fn star(&mut self) {
        let Some(p) = self
            .path
            .clone()
            .filter(|p| self.displayed_path.as_ref() == Some(p) && self.allowed(p))
        else {
            return;
        };
        let value = !self.config.favorites.contains(&p);
        if value {
            self.config.favorites.push(p.clone())
        } else {
            self.config.favorites.retain(|x| *x != p)
        }
        self.save();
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
        if !p.extension().is_some_and(|e| {
            e.eq_ignore_ascii_case("jpg")
                || e.eq_ignore_ascii_case("jpeg")
                || e.eq_ignore_ascii_case("jpe")
        }) {
            self.status = "Trvalé otočení bez přepočtu je zatím dostupné pro JPEG".into();
            return;
        }
        if self.busy || self.photo_in_flight || self.delete_pending {
            return;
        }
        let Some(photo) = self.photo.clone() else {
            return;
        };
        self.busy = true;
        let policy = self.policy.clone();
        let send = self.send.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = crate::crop_edits::rotate_jpeg_preserving_crop(
                &p,
                cw,
                &photo.source_identity,
                photo.source_original,
                photo.source_orientation,
                photo.applied_crop,
                &policy,
            )
            .map_err(|error| error.to_string());
            let _ = send.send(Event::Rotated(result));
            ctx.request_repaint();
        });
    }
    fn drain(&mut self) {
        use crate::deletion::Event as DeleteEvent;
        while let Ok(event) = self.deletion.rx.try_recv() {
            match event {
                DeleteEvent::Staged {
                    id,
                    path,
                    permanent,
                    recycle_unavailable,
                    expires,
                } => {
                    self.delete_pending = false;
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
                    self.command(Command::StageDelete(path, self.deletion_roots()));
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
                        self.status = "Fotka obnovena".into();
                    } else {
                        self.deferred_restores.push(path);
                    }
                }
                DeleteEvent::Committed { id, path } => {
                    self.delete_notices.retain(|n| n.id != id);
                    self.config.favorites.retain(|p| !same_folder(p, &path));
                    self.save();
                    self.command(Command::CommitDelete(path.clone(), self.deletion_roots()));
                    self.gallery.restore_deleted(&path);
                    self.refresh_source_progress();
                }
                DeleteEvent::Error {
                    id,
                    path,
                    message,
                    restored,
                } => {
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
                        "Operace se soukromým souborem nebyla dokončena".into()
                    };
                }
            }
        }
        let mut restored = Vec::new();
        self.deferred_restores.retain(|path| {
            if self.policy.read().is_ok_and(|p| p.allows(path)) {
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
            match e {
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
                        Ok(completion @ (CropCompletion::Saved | CropCompletion::Reset)) => {
                            self.cancel_crop(true);
                            self.fit = true;
                            self.pan = Vec2::ZERO;
                            self.crop_notice =
                                Some(if matches!(completion, CropCompletion::Reset) {
                                    "Ořez odstraněn; zobrazuje se celý originál.".into()
                                } else {
                                    "Nedestruktivní ořez uložen; originál se nezměnil.".into()
                                });
                        }
                        Ok(CropCompletion::Exported(path, warnings)) => {
                            self.cancel_crop(false);
                            self.open(path);
                            self.crop_notice =
                                Some(format!("Oříznutá kopie uložena. {}", warnings.join(" ")));
                        }
                        Ok(CropCompletion::Cancelled) => {
                            if let Some(session) = &mut self.crop_session {
                                session.saving = false;
                            }
                        }
                        Err(error) => {
                            if let Some(session) = &mut self.crop_session {
                                session.saving = false;
                                session.message = Some(error);
                            }
                        }
                    }
                }
                Event::OpenWithListed(path, result) => {
                    if self.open_with_path.as_ref() == Some(&path) && self.allowed(&path) {
                        self.open_with_loading = false;
                        match result {
                            Ok(handlers) => {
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
                Event::OpenWithInvoked(Err(error)) => {
                    self.status = format!("Otevření v aplikaci selhalo: {error}")
                }
                Event::OpenWithInvoked(Ok(())) => {}
                Event::Copied(result) => {
                    self.copy_pending = false;
                    self.status = match result {
                        Ok(()) => "Obrázek zkopírován do schránky".into(),
                        Err(e) => format!("Kopírování selhalo: {e}"),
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
                                self.status = "Vyberte složku".into();
                            }
                        }
                        BrowseResult::Error => {
                            self.browse_input = self
                                .browse_path
                                .as_ref()
                                .map(|p| display_path(p))
                                .unwrap_or_default();
                            self.status = "Složka nebo soubor nejsou dostupné".into();
                        }
                    }
                }
                Event::FolderPicked(token, operation, catalog, result)
                    if token == self.browse_generation
                        && operation == self.operation_generation =>
                {
                    match result {
                        Ok(Some(p)) if self.allowed(&p) => {
                            if catalog {
                                self.add_source(p);
                            } else {
                                self.library.cancel.store(true, Ordering::Relaxed);
                                self.collection_active = false;
                                self.playing = false;
                                self.view = None;
                                self.command(Command::Open(p, self.sort, self.descending));
                            }
                        }
                        Ok(Some(_)) => self.status = "Složka je zamčená nebo nedostupná".into(),
                        Ok(None) => {}
                        Err(e) => self.status = e,
                    }
                }
                Event::Moved(token, old, r) if token == self.operation_generation => {
                    self.busy = false;
                    match r {
                        Ok(p) => {
                            {
                                let _ = self.library.tx.send((
                                    self.generation,
                                    Command::Relocate(old.clone(), p.clone()),
                                ));
                                for f in &mut self.config.favorites {
                                    if *f == old {
                                        *f = p.clone();
                                    }
                                }
                            }
                            self.save();
                            if self.path.as_ref() == Some(&old) {
                                if self.view.as_ref().is_some_and(|v| v.mixed) {
                                    self.clear();
                                    self.busy = true;
                                } else {
                                    self.open(p)
                                }
                            }
                        }
                        Err(e) => self.status = e,
                    }
                }
                Event::Rotated(r) => {
                    self.busy = false;
                    if let Err(error) = r {
                        self.status = error.clone();
                        self.crop_notice = Some(format!("Otočení: {error}"));
                    }
                    if let Some(p) = self.path.clone().filter(|p| self.allowed(p)) {
                        self.reload_cropped_photo(p);
                    }
                }
                Event::Unlocked(token, ok) if token == self.operation_generation => {
                    self.busy = false;
                    if ok {
                        self.unlocked = true;
                        *self.policy.write().unwrap() =
                            privacy::snapshot(&self.config.privacy, true);
                        self.dialog = Dialog::None;
                        self.pin.clear();
                        self.attempts = 0;
                        self.status = "Soukromé složky odemčeny pro tuto relaci".into();
                    } else {
                        self.attempts += 1;
                        self.retry_at = Instant::now()
                            + Duration::from_secs((self.attempts as u64 * 2).min(30));
                        self.status = "Odemčení nebylo potvrzeno".into();
                        self.pin.clear();
                    }
                }
                Event::Error(token, e) if token == self.operation_generation => {
                    self.status = e;
                    self.busy = false;
                }
                _ => {}
            }
        }
        while let Ok((token, rows)) = self.library.source_progress_rx.try_recv() {
            if token == self.source_progress_token {
                self.merge_source_progress(rows);
            }
        }
        while let Ok(r) = self.library.rx.try_recv() {
            if r.id != self.generation {
                continue;
            }
            self.busy = false;
            if self.planned_navigation == Some(r.id) {
                self.planned_navigation = None;
            }
            match r.result {
                Ok(mut v) => {
                    if let Some(warning) = v.playback_warning.take() {
                        self.status = warning.clone();
                        self.planned_warning = Some(warning);
                    }
                    self.merge_source_progress(std::mem::take(&mut v.source_progress));
                    let path = v.path.clone();
                    let next = v.next.clone();
                    self.view = Some(v);
                    if self.gallery_dirty {
                        self.gallery_dirty = false;
                        self.gallery_reset(self.gallery.context);
                    }
                    if let Some(p) = path {
                        if !self.allowed(&p) {
                            self.clear();
                            self.status = "Položka je zamčená nebo nedostupná".into();
                        } else if needs_photo_request(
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
                    } else {
                        self.clear();
                        self.status = "Žádné dostupné obrázky".into();
                    }
                }
                Err(e) => {
                    self.playing = false;
                    if self.gallery_dirty {
                        self.gallery_dirty = false;
                        self.gallery_reset(self.gallery.context);
                    }
                    self.status = e;
                }
            }
        }
        while let Ok(r) = self.media.rx.try_recv() {
            if r.id != self.photo_request || !self.allowed(&r.path) {
                continue;
            }
            self.photo_in_flight = false;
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
                    let changed = self.displayed_path.as_ref() != Some(&r.path);
                    let previous = if changed {
                        self.texture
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
                    } else {
                        None
                    };
                    let restore_backdrop = if self.restore_feedback_path.as_ref() == Some(&r.path) {
                        previous.clone()
                    } else {
                        None
                    };
                    let opening = previous.is_none();
                    let animate = !self.config.reduce_motion
                        && changed
                        && if opening {
                            self.config.animate_opening
                        } else {
                            self.config.transition_style != TransitionStyle::None
                        };
                    self.transition = animate.then(|| ImageTransition {
                        started: Instant::now(),
                        style: self.config.transition_style,
                        opening,
                        direction: self.navigation_direction,
                        previous,
                    });
                    self.displayed_path = Some(r.path.clone());
                    self.texture = Some({
                        let _s = crate::startup_profile::span_request("texture_register_cpu", r.id);
                        self.ctx.load_texture(
                            "photo",
                            p.pixels.clone(),
                            egui::TextureOptions::LINEAR,
                        )
                    });
                    self.crop_original_ready(&r.path, &p);
                    self.sidecar_notice = p
                        .sidecar_warning
                        .clone()
                        .map(|message| (message, Instant::now() + Duration::from_secs(8)));
                    self.status = self
                        .crop_notice
                        .take()
                        .or_else(|| p.sidecar_warning.clone())
                        .unwrap_or_else(|| {
                            self.planned_warning
                                .take()
                                .unwrap_or_else(|| format!("Načteno za {:.0} ms", p.elapsed_ms))
                        });
                    self.displayed_pixels = Some(p.pixels.clone());
                    self.photo = Some(p);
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
                    self.animation = self.crop_session.is_none().then(|| {
                        crate::animation::Stream::start(
                            r.path.clone(),
                            self.policy.clone(),
                            self.ctx.clone(),
                        )
                    });
                    self.animation_due = Instant::now();
                    self.animation_count = 0;
                    self.pan = Vec2::ZERO;
                    self.slideshow_at = Instant::now();
                }
                Err(e) => {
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
        }
    }
    fn navigate(&mut self, d: i64) {
        self.restore_feedback_path = None;
        self.navigation_direction = if d < 0 { -1 } else { 1 };
        self.slideshow_at = Instant::now();
        if self.view.as_ref().is_some_and(|v| v.total > 0) {
            self.command(Command::Step(d));
        }
    }
    fn deletion_roots(&self) -> Vec<PathBuf> {
        self.config
            .slideshow_sources
            .iter()
            .filter(|s| self.allowed(&s.root))
            .map(|s| s.root.clone())
            .collect()
    }
    fn delete_photo(&mut self) {
        if self.busy
            || self.delete_pending
            || self.transition.is_some()
            || self.path != self.displayed_path
        {
            return;
        }
        if let Some(path) = self.path.clone().filter(|p| self.allowed(p))
            && self
                .deletion
                .tx
                .send(crate::deletion::Command::Delete {
                    path: path.clone(),
                    permanent: self.config.delete_permanently,
                })
                .is_ok()
        {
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
    fn copy_photo(&mut self) {
        if self.copy_pending || self.path != self.displayed_path {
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
        let now = Instant::now();
        let layer =
            egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("delete-snackbar"));
        // Clear a previous animation transform even when privacy hides the notice immediately.
        ctx.set_transform_layer(layer, egui::emath::TSTransform::IDENTITY);
        self.delete_notices.retain(|n| n.expires > now);
        let active = self
            .delete_notices
            .iter()
            .rev()
            .find(|n| self.allowed(&n.path))
            .cloned();
        if self
            .snackbar_visual
            .as_ref()
            .is_some_and(|v| !self.allowed(&v.notice.path))
        {
            self.snackbar_visual = None;
        }
        if let Some(notice) = active {
            if self
                .snackbar_visual
                .as_ref()
                .is_none_or(|v| v.notice.id != notice.id || v.hiding)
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
        let notice = &visual.notice;
        let (id, permanent, recycle_unavailable, seconds) = (
            notice.id,
            notice.permanent,
            notice.recycle_unavailable,
            notice
                .expires
                .saturating_duration_since(now)
                .as_secs_f64()
                .ceil() as u64,
        );
        let mut undo = false;
        let snackbar = egui::Area::new(egui::Id::unique("delete-snackbar"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_TOP, [0.0, 16.0])
            .show(ctx, |ui| {
                ui.set_opacity(sample.alpha);
                ui.set_max_width((ctx.content_rect().width() - 32.0).max(160.0));
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    let undo_text = format!("Zpět ({seconds} s)");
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
                    ui.horizontal(|ui| {
                        ui.scope(|ui| {
                            ui.set_max_width(
                                (ui.available_width() - button_width - ui.spacing().item_spacing.x)
                                    .max(40.0),
                            );
                            ui.add(
                                egui::Label::new(if recycle_unavailable {
                                    "Koš není dostupný · po odpočtu bude fotka trvale smazána"
                                } else if permanent {
                                    "Fotka odstraněna · trvalé smazání čeká"
                                } else {
                                    "Fotka odstraněna · přesun do koše čeká"
                                })
                                .wrap(),
                            );
                        });
                        undo = ui
                            .add_enabled(
                                !self.delete_pending && !hiding,
                                egui::Button::new(undo_text),
                            )
                            .clicked();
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
        if undo
            && self
                .deletion
                .tx
                .send(crate::deletion::Command::Undo(id))
                .is_ok()
        {
            self.delete_pending = true;
            self.undo_generation = Some(self.generation);
        }
        if sample.finished {
            ctx.request_repaint_after(Duration::from_millis(250));
        } else {
            ctx.request_repaint();
        }
        Some(snackbar.response.rect)
    }
    fn rename_dialog(&mut self) {
        if self.path != self.displayed_path {
            self.status = "Počkejte na načtení vybrané fotografie".into();
            return;
        }
        if let Some(p) = &self.path {
            self.rename = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            self.dialog = Dialog::Rename;
        }
    }
    fn set_fullscreen(&mut self, ctx: &egui::Context, fullscreen: bool) {
        self.config.fullscreen = fullscreen;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(fullscreen));
        self.save();
    }
    fn keyboard(&mut self, ctx: &egui::Context) {
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::L)) {
            self.lock();
            return;
        }
        if self.crop_session.is_some() {
            if ctx.input(|i| i.key_pressed(egui::Key::F11)) {
                self.set_fullscreen(ctx, !self.config.fullscreen);
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.save();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::C)) {
                self.cancel_crop(true);
            }
            return;
        }
        if ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::O)
        }) {
            self.pick(true, false);
        } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::O)) {
            self.pick(false, false);
        }
        if ctx.input(|i| i.key_pressed(egui::Key::F11)) {
            self.set_fullscreen(ctx, !self.config.fullscreen);
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.save();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.gallery.expanded {
            if self.dialog != Dialog::None || ctx.text_edit_focused() {
                return;
            }
            let zoom_steps = ctx.input_mut(|i| {
                let mut steps = Vec::new();
                i.events.retain(|event| {
                    if let Some(factor) = Self::keyboard_zoom_factor(event) {
                        steps.push(factor);
                        false
                    } else {
                        true
                    }
                });
                steps
            });
            for step in zoom_steps {
                self.gallery.zoom_grid(step);
            }
            if ctx.input(|i| i.key_pressed(egui::Key::G)) {
                self.cancel_grid_selection();
                self.gallery.expanded = false;
                return;
            }
            if let Some(item) = self.gallery.key(ctx) {
                self.request_gallery_select(item);
            }
            return;
        }
        if self.dialog != Dialog::None || ctx.egui_wants_keyboard_input() {
            return;
        }
        let key = |k| ctx.input(|i| i.key_pressed(k));
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::C)) {
            self.copy_photo();
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::C)) {
            self.begin_crop();
            return;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::Z))
            && !self.delete_pending
            && let Some(notice) = self
                .delete_notices
                .iter()
                .rev()
                .find(|n| n.expires > Instant::now() && self.allowed(&n.path))
            && self
                .deletion
                .tx
                .send(crate::deletion::Command::Undo(notice.id))
                .is_ok()
        {
            self.delete_pending = true;
            self.undo_generation = Some(self.generation);
        }
        if ctx.input(|i| {
            i.events.iter().any(|e| {
                matches!(
                    e,
                    egui::Event::Key {
                        key: egui::Key::Delete,
                        pressed: true,
                        repeat: false,
                        ..
                    }
                )
            })
        }) {
            self.delete_photo();
        }
        if key(egui::Key::ArrowRight) || key(egui::Key::PageDown) {
            self.navigate(1)
        }
        if key(egui::Key::ArrowLeft) || key(egui::Key::PageUp) {
            self.navigate(-1)
        }
        if key(egui::Key::Home) {
            self.command(Command::Jump(0));
        }
        if key(egui::Key::End) {
            self.command(Command::Jump(u64::MAX));
        }
        if key(egui::Key::H) {
            self.overlay = !self.overlay;
        }
        if key(egui::Key::G) {
            self.gallery_expand();
        }
        if key(egui::Key::F) {
            self.star();
        }
        if key(egui::Key::R) {
            self.rotate(!ctx.input(|i| i.modifiers.shift));
        }
        if key(egui::Key::F2) {
            self.rename_dialog();
        }
        if key(egui::Key::M) {
            self.dialog = Dialog::Move;
        }
        if key(egui::Key::S) {
            self.dialog = Dialog::Slideshow;
        }
        if key(egui::Key::Space) {
            self.set_playing(!self.playing);
        }
        let zoom_steps = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(Self::keyboard_zoom_factor)
                .collect::<Vec<_>>()
        });
        if !zoom_steps.is_empty()
            && let (Some(_), Some(photo)) = (&self.texture, &self.photo)
        {
            if self.fit {
                let native = Vec2::new(photo.original[0] as f32, photo.original[1] as f32)
                    / ctx.pixels_per_point();
                let viewport = ctx.content_rect();
                self.zoom = (viewport.width() / native.x).min(viewport.height() / native.y);
            }
            for step in zoom_steps {
                self.zoom = (self.zoom * step).clamp(0.01, 32.0);
            }
            self.finish_transition();
            self.fit = false;
        }
        if key(egui::Key::Num0) {
            self.finish_transition();
            self.fit = true;
            self.pan = Vec2::ZERO;
        }
        if key(egui::Key::Num1) {
            self.finish_transition();
            self.fit = false;
            self.zoom = 1.0;
            self.pan = Vec2::ZERO;
        }
        if key(egui::Key::F1) {
            self.dialog = Dialog::Help;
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
    fn toolbar(&mut self, ctx: &egui::Context, rect: egui::Rect, snackbar: Option<egui::Rect>) {
        let top = snackbar.map_or(rect.top() + 18.0, |notice| {
            (notice.bottom() + 12.0).max(rect.top() + 18.0)
        });
        let topbar = egui::Area::new(egui::Id::unique("topbar"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(rect.left() + 20.0, top))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_black_alpha(224))
                    .corner_radius(14)
                    .inner_margin(12)
                    .show(ui, |ui| {
                        ui.set_max_width((rect.width() - 64.0).max(100.0));
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(crate::identity::app().display_name.to_uppercase())
                                    .color(GOLD)
                                    .strong(),
                            );
                            ui.separator();
                            if ui.button("Otevřít").on_hover_text("Ctrl+O").clicked() {
                                self.pick(false, false)
                            }
                            let open_path = self.path.clone().filter(|p| {
                                self.displayed_path.as_ref() == Some(p) && self.allowed(p)
                            });
                            ui.add_enabled_ui(open_path.is_some(), |ui| {
                                let open_with_label = if self
                                    .photo
                                    .as_ref()
                                    .is_some_and(|photo| photo.applied_crop.is_some())
                                {
                                    "Otevřít originál v…"
                                } else {
                                    "Otevřít v…"
                                };
                                ui.menu_button(open_with_label, |ui| {
                                    ui.set_min_width(260.0);
                                    ui.set_min_height(320.0);
                                    let Some(path) = open_path.clone() else {
                                        return;
                                    };
                                    if self.open_with_path.as_ref() != Some(&path) {
                                        self.open_with_path = Some(path.clone());
                                        self.open_with_loading = true;
                                        self.open_with_entries.clear();
                                        self.open_with_error = None;
                                        let send = self.send.clone();
                                        let ctx = ctx.clone();
                                        let path = path.clone();
                                        std::thread::spawn(move || {
                                            let result = crate::open_with::enumerate(&path);
                                            let _ = send.send(Event::OpenWithListed(path, result));
                                            ctx.request_repaint();
                                        });
                                    }
                                    if self.open_with_loading {
                                        ui.label("Načítání aplikací…");
                                    } else if let Some(error) = &self.open_with_error {
                                        ui.label(error);
                                        if ui.button("Zkusit znovu").clicked() {
                                            self.open_with_path = None;
                                            ui.ctx().request_repaint();
                                        }
                                    } else if self.open_with_entries.is_empty() {
                                        ui.label("Žádné registrované aplikace");
                                    } else {
                                        let mut selected = None;
                                        egui::ScrollArea::vertical().max_height(320.0).show(
                                            ui,
                                            |ui| {
                                                let mut group = None;
                                                for entry in &self.open_with_entries {
                                                    if group != Some(entry.handler.recommended) {
                                                        group = Some(entry.handler.recommended);
                                                        ui.strong(if entry.handler.recommended {
                                                            "Pro tento formát"
                                                        } else {
                                                            "Další registrované aplikace"
                                                        });
                                                    }
                                                    let button =
                                                        if let Some(texture) = &entry.texture {
                                                            egui::Button::image_and_text(
                                                                egui::Image::new((
                                                                    texture.id(),
                                                                    Vec2::splat(22.0),
                                                                )),
                                                                &entry.handler.name,
                                                            )
                                                        } else {
                                                            egui::Button::new(format!(
                                                                "▣  {}",
                                                                entry.handler.name
                                                            ))
                                                        };
                                                    let clicked = ui
                                                        .add_sized(
                                                            [ui.available_width(), 28.0],
                                                            button,
                                                        )
                                                        .clicked();
                                                    if clicked {
                                                        selected = Some(entry.handler.id.clone());
                                                    }
                                                }
                                            },
                                        );
                                        if let Some(id) = selected {
                                            if self.path.as_ref() == Some(&path)
                                                && self.displayed_path.as_ref() == Some(&path)
                                                && self.allowed(&path)
                                            {
                                                let policy = self.policy.clone();
                                                let send = self.send.clone();
                                                let ctx = ctx.clone();
                                                std::thread::spawn(move || {
                                                    let allowed =
                                                        policy.read().is_ok_and(|snapshot| {
                                                            snapshot.allows(&path)
                                                        });
                                                    let result = if allowed {
                                                        crate::open_with::invoke(&path, &id)
                                                    } else {
                                                        Err("Soubor je zamčený".into())
                                                    };
                                                    let _ =
                                                        send.send(Event::OpenWithInvoked(result));
                                                    ctx.request_repaint();
                                                });
                                            }
                                            ui.close();
                                        }
                                    }
                                });
                            });
                            if ui.button("Složka").on_hover_text("Ctrl+Shift+O").clicked() {
                                self.pick(true, false)
                            }
                            if ui.button("Galerie").on_hover_text("G").clicked() {
                                self.gallery_expand();
                            }
                            if ui.button("Slideshow").on_hover_text("S").clicked() {
                                self.dialog = Dialog::Slideshow;
                            }
                            if ui.button("Oblíbené").clicked() {
                                self.playing = false;
                                self.command(Command::Favorites(self.config.favorites.clone()));
                            }
                            if ui
                                .button(if self.unlocked {
                                    "Zamknout"
                                } else {
                                    "Odemknout"
                                })
                                .on_hover_text("Ctrl+L · okamžitě zamknout")
                                .clicked()
                            {
                                if self.unlocked {
                                    self.lock()
                                } else {
                                    self.dialog = Dialog::Unlock;
                                }
                            }
                            if ui.button("Nastavení").clicked() {
                                self.dialog = Dialog::Settings;
                            }
                            if ui.button("?").on_hover_text("F1").clicked() {
                                self.dialog = Dialog::Help;
                            }
                        });
                    });
            });
        if let Some(path) = self.displayed_path.as_ref().filter(|p| self.allowed(p)) {
            let available = rect.right() - 32.0 - topbar.response.rect.right();
            let beside = available >= 220.0;
            let width = if beside {
                available
            } else {
                (rect.width() - 64.0).max(100.0)
            };
            let y = if beside {
                topbar.response.rect.top()
            } else {
                topbar.response.rect.bottom() + 8.0
            };
            egui::Area::new(egui::Id::unique("photo-full-path"))
                .order(egui::Order::Middle)
                .movable(false)
                .interactable(false)
                .pivot(egui::Align2::RIGHT_TOP)
                .fixed_pos(egui::pos2(rect.right() - 20.0, y))
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(Color32::from_black_alpha(224))
                        .corner_radius(12)
                        .inner_margin(10)
                        .show(ui, |ui| {
                            ui.set_max_width(width);
                            ui.add(
                                egui::Label::new(RichText::new(display_path(path)).size(16.0))
                                    .wrap(),
                            );
                        });
                });
        }
        egui::Area::new(egui::Id::unique("bottombar"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(0.0, if self.dialog == Dialog::None { -158.0 } else { -18.0 }))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_black_alpha(228))
                    .corner_radius(14)
                    .inner_margin(12)
                    .show(ui, |ui| {
                        ui.set_max_width((rect.width() - 50.0).max(240.0));
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("‹").on_hover_text("Předchozí · ←").clicked() {
                                self.navigate(-1)
                            }
                            if ui
                                .button(if self.playing { "Pauza" } else { "Spustit" })
                                .on_hover_text("Slideshow · mezerník")
                                .clicked()
                            {
                                self.set_playing(!self.playing);
                            }
                            if ui.button("›").on_hover_text("Další · →").clicked() {
                                self.navigate(1)
                            }
                            let star = self
                                .path
                                .as_ref()
                                .is_some_and(|p| self.config.favorites.contains(p));
                            if ui
                                .button(
                                    RichText::new(if star { "Oblíbená" } else { "Oblíbit" })
                                        .color(GOLD),
                                )
                                .on_hover_text("Oblíbená · F")
                                .clicked()
                            {
                                self.star()
                            }
                            if ui
                                .button(if self.fit { "Fit" } else { "1:1" })
                                .on_hover_text("0 = Fit · 1 = skutečné pixely")
                                .clicked()
                            {
                                self.finish_transition();
                                self.fit = !self.fit;
                                self.zoom = 1.0;
                                self.pan = Vec2::ZERO;
                            }
                            if ui.button("Otočit").on_hover_text("JPEG EXIF · R").clicked() {
                                self.rotate(true)
                            }
                            if ui.add_enabled(!self.busy && !self.delete_pending && self.path == self.displayed_path && self.photo.is_some(), egui::Button::new("Ořez")).on_hover_text("C · nedestruktivní ořez statického JPEG / PNG").clicked() {
                                self.begin_crop();
                            }
                            if ui.button("Název").on_hover_text("F2").clicked() {
                                self.rename_dialog()
                            }
                            if ui.button("Přesun").on_hover_text("M").clicked() {
                                self.dialog = Dialog::Move;
                            }
                            if ui.add_enabled(!self.busy && !self.delete_pending && self.transition.is_none() && self.path.is_some() && self.path == self.displayed_path, egui::Button::new("Smazat")).on_hover_text("Delete · po smazání lze krátce použít Zpět").clicked() { self.delete_photo(); }
                            if ui.add_enabled(!self.copy_pending && self.displayed_pixels.is_some() && self.path == self.displayed_path, egui::Button::new("Kopírovat")).on_hover_text("Ctrl+C · obrázek do schránky; u animace aktuální snímek").clicked() { self.copy_photo(); }
                            if self.collection_active {
                                if ui.button("Řazení složek").clicked() {
                                    self.dialog = Dialog::Slideshow;
                                }
                            } else {
                                let old = self.sort;
                                egui::ComboBox::from_id_salt("sort")
                                    .selected_text(self.sort.label())
                                    .width(150.0)
                                    .show_ui(ui, |ui| {
                                        for s in Sort::ALL {
                                            ui.selectable_value(&mut self.sort, s, s.label());
                                        }
                                    });
                                let flipped = ui
                                    .button(if self.descending { "Sest." } else { "Vzest." })
                                    .clicked();
                                if flipped {
                                    self.descending = !self.descending;
                                }
                                if old != self.sort || flipped {
                                    self.config.sort = format!("{:?}", self.sort);
                                    self.config.descending = self.descending;
                                    self.save();
                                    self.command(Command::Sort(self.sort, self.descending));
                                }
                            }
                            if ui.button("Celá obrazovka").on_hover_text("F11").clicked() {
                                self.set_fullscreen(ctx, !self.config.fullscreen);
                            }
                            if ui.button("Skrýt").on_hover_text("H").clicked() {
                                self.overlay = false;
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            if let Some(v) = &self.view {
                                if let Some(total) = v.collection_total {
                                    ui.label(RichText::new(format!("Kolekce: {total} fotek")).color(GOLD))
                                        .on_hover_text("Součet položek v indexech zapnutých zdrojů; váha počet fotografií nemění.");
                                }
                                ui.label(
                                    RichText::new(format!(
                                        "{}{} / {}",
                                        if v.mixed { "Ve zdroji: " } else { "" },
                                        v.position + u64::from(v.total > 0),
                                        v.total
                                    ))
                                    .color(GOLD),
                                );
                            }
                            if let Some(p) = &self.path {
                                ui.add(
                                    egui::Label::new(
                                        p.file_name().unwrap_or_default().to_string_lossy(),
                                    )
                                    .truncate(),
                                );
                            }
                            if let Some(p) = &self.photo {
                                ui.label(
                                    RichText::new(format!("{} × {}", p.original[0], p.original[1]))
                                        .weak(),
                                );
                            }
                            if self.busy {
                                ui.spinner();
                                let n = self.library.progress.load(Ordering::Relaxed);
                                if n > 0 {
                                    ui.label(format!("{n} položek"));
                                }
                            }
                            ui.label(RichText::new(&self.status).weak().size(12.0));
                        });
                    });
            });
    }
    fn unlock(&mut self) {
        if self.busy || Instant::now() < self.retry_at {
            return;
        }
        self.busy = true;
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
    fn dialogs(&mut self, ctx: &egui::Context) {
        if self.dialog == Dialog::None {
            return;
        }
        let mut open = true;
        let title = match self.dialog {
            Dialog::Settings => "Nastavení",
            Dialog::Rename => "Přejmenovat fotografii",
            Dialog::Move => "Přesunout fotografii",
            Dialog::Slideshow => "Slideshow a uložené indexy",
            Dialog::Unlock => "Soukromý režim",
            Dialog::Help => "Ovládání",
            Dialog::Browse => "Otevřít",
            _ => "",
        };
        egui::Window::new(title).id(egui::Id::unique("dialog")).open(&mut open).collapsible(false).resizable(true).vscroll(true).max_height((ctx.content_rect().height() - 80.0).max(200.0)).default_width(510.0).anchor(egui::Align2::CENTER_CENTER,Vec2::ZERO).show(ctx,|ui|{match self.dialog{
            Dialog::Browse=>{
                ui.horizontal_wrapped(|ui|{if ui.button("↑ Nadřazená").clicked()&& let Some(p)=self.browse_path.as_ref().and_then(|p|p.parent()).map(|p|p.to_owned()){self.browse_to(p)}
                    let response=ui.add(egui::TextEdit::singleline(&mut self.browse_input).desired_width(320.0).hint_text("Cesta ke složce nebo obrázku"));
                    if ui.button("Přejít").clicked()||(response.lost_focus()&&ui.input(|i|i.key_pressed(egui::Key::Enter))){let p=self.browse_path.as_ref().filter(|p|display_path(p)==self.browse_input.trim()).cloned().unwrap_or_else(||PathBuf::from(self.browse_input.trim()));self.browse_input=self.browse_path.as_ref().map(|p|display_path(p)).unwrap_or_default();self.browse_to(p);}
                });
                if self.browse_loading{ui.spinner();}
                let mut chosen=None;egui::ScrollArea::vertical().max_height(320.0).show(ui,|ui|{for entry in &self.browse_entries{if ui.selectable_label(false,format!("{}  {}",if entry.directory{"📁"}else{"▧"},entry.name)).clicked(){chosen=Some(entry.path.clone());}}});
                if let Some(p)=chosen{self.browse_to(p)}
                if self.browse_folder&&ui.add_enabled(!self.browse_loading&&self.browse_path.is_some(),egui::Button::new("Použít tuto složku")).clicked()&& let Some(p)=self.browse_path.clone(){let catalog=self.browse_catalog;self.browse_clear();self.dialog=Dialog::None;if catalog{self.open_catalog(p,false)}else{self.open(p)}}
            },
            Dialog::Settings=>{
                ui.heading("Vzhled a ovládání");if ui.add(egui::Slider::new(&mut self.config.ui_zoom,0.65..=2.5).text("Velikost celého UI")).changed(){self.save();}ui.label("Měřítko UI doplňuje systémové DPI Windows.");self.interval_control(ui);
                ui.separator(); ui.heading("Vykreslování");
                let old_renderer = self.config.renderer;
                egui::ComboBox::from_id_salt("renderer-preference").selected_text(old_renderer.label()).show_ui(ui, |ui| {
                    for value in [crate::settings::RendererPreference::Auto, crate::settings::RendererPreference::OpenGL, crate::settings::RendererPreference::DirectX12] { ui.selectable_value(&mut self.config.renderer, value, value.label()); }
                });
                if self.config.renderer != old_renderer { self.save(); }
                ui.label("Změna se projeví po restartování aplikace.");
                ui.label(format!("Aktuální adaptér: {}", self.renderer_info));
                ui.separator();ui.heading("Náhledy");
                if ui.checkbox(&mut self.config.thumbnail_fill, "Vyplnit náhledy ořezem").changed() { self.save(); }
                ui.label("Platí pro mřížku i pás náhledů. Ořez mění pouze zobrazení, původní fotografie zůstávají beze změny.");
                ui.separator();ui.heading("Animace fotografií");
                let mut motion_changed = ui.checkbox(&mut self.config.animate_opening, "Úvodní zobrazení z černé s jemným přiblížením").changed();
                motion_changed |= ui.checkbox(&mut self.config.reduce_motion, "Omezit pohyb — vypnout animace").changed();
                ui.add_enabled_ui(!self.config.reduce_motion, |ui| {
                    ui.label("Při přepínání fotografií:");
                    let old = self.config.transition_style;
                    egui::ComboBox::from_id_salt("transition-style").selected_text(old.label()).show_ui(ui, |ui| {
                        for style in TransitionStyle::ALL { ui.selectable_value(&mut self.config.transition_style, style, style.label()); }
                    });
                    motion_changed |= old != self.config.transition_style;
                    self.config.transition_ms = self.config.transition_ms.clamp(100, 1000);
                    motion_changed |= ui.add(egui::Slider::new(&mut self.config.transition_ms, 100..=1000).text("Délka přechodu (ms)")).changed();
                });
                if motion_changed { self.finish_transition(); self.feedback = None; self.delete_capture = None; self.restore_feedback_path = None; self.save(); }
                ui.separator();ui.heading("Mazání fotografií");
                if ui.checkbox(&mut self.config.delete_permanently, "Mazat trvale (bez koše)").changed() { self.save(); }
                ui.add(egui::Label::new("Delete odstraní fotku bez dotazu. Po dobu 10 sekund ji lze vrátit tlačítkem Zpět; pak se přesune do koše, nebo smaže trvale podle této volby. Pokud koš není dostupný, trvalé smazání čeká 30 sekund.").wrap());
                if ui.button("Zaregistrovat podporované formáty ve Windows").clicked(){self.status=match crate::windows::register(){Ok(())=>"Registrace hotová. Výchozí aplikaci zvolte v Nastavení Windows.".into(),Err(e)=>e.to_string()};}
if ui.button("Otevřít výchozí aplikace Windows").clicked()&& let Err(e)=crate::windows::open_default_apps(){self.status=e.to_string();}
                ui.separator();ui.heading("Soukromé složky");
                if self.config.privacy.pin_hash.is_none(){ui.label("Nejprve nastavte záložní PIN (alespoň 6 číslic).");ui.add(egui::TextEdit::singleline(&mut self.pin).password(true).hint_text("Nový PIN"));ui.add(egui::TextEdit::singleline(&mut self.pin_confirm).password(true).hint_text("PIN znovu"));
                    if ui.button("Nastavit PIN").clicked(){if self.pin==self.pin_confirm{match privacy::set_pin(&mut self.config.privacy,&self.pin){Ok(())=>{self.unlocked=true;self.pin.clear();self.pin_confirm.clear();*self.policy.write().unwrap()=privacy::snapshot(&self.config.privacy,true);self.save();},Err(e)=>self.status=e.to_string()}}else{self.status="PINy se neshodují".into();}}
                }else if self.unlocked{if ui.checkbox(&mut self.config.privacy.use_windows_hello,"Nabízet Windows Hello").changed(){self.save();}ui.label("Chráněné složky včetně všech podsložek:");let mut remove=None;for(i,p)in self.config.privacy.protected_folders.iter().enumerate(){ui.horizontal(|ui|{ui.label(display_path(p));if ui.small_button("Odebrat").clicked(){remove=Some(i);}});}
if let Some(i)=remove{self.config.privacy.protected_folders.remove(i);self.save();}
                    ui.add(egui::TextEdit::singleline(&mut self.new_private).hint_text("Úplná cesta ke složce"));if ui.button("Přidat chráněnou složku").clicked(){match privacy::validate_directory(std::path::Path::new(&self.new_private)){Ok(p)=>{if !self.config.privacy.protected_folders.contains(&p){self.config.privacy.protected_folders.push(p);}self.new_private.clear();self.save();},Err(e)=>self.status=e.to_string()};}*self.policy.write().unwrap()=privacy::snapshot(&self.config.privacy,true);if ui.button("Zamknout nyní · Ctrl+L").clicked(){self.lock();}
                }else{ui.label("Seznam chráněných složek je skrytý.");if ui.button("Odemknout pro úpravy").clicked(){self.dialog=Dialog::Unlock;}}ui.small("Ochrana platí uvnitř LumenView. Nešifruje soubory ani nenahrazuje oprávnění Windows.");
            },
            Dialog::Unlock=>{if self.config.privacy.pin_hash.is_none(){ui.label("Soukromý režim ještě není nastavený.");if ui.button("Nastavit").clicked(){self.dialog=Dialog::Settings;}}else{ui.label("Odemčení platí pouze pro tuto relaci.");let r=ui.add(egui::TextEdit::singleline(&mut self.pin).password(true).hint_text("PIN"));if ui.add_enabled(!self.busy&&Instant::now()>=self.retry_at,egui::Button::new("Odemknout PINem")).clicked()||(r.lost_focus()&&ui.input(|i|i.key_pressed(egui::Key::Enter))){self.unlock();}
                if self.config.privacy.use_windows_hello&&ui.add_enabled(!self.busy,egui::Button::new("Windows Hello")).clicked(){self.busy=true;let send=self.send.clone();let ctx=ctx.clone();let hwnd=self.hwnd;let token=self.operation_generation;std::thread::spawn(move||{let r=privacy::hello_verify(hwnd);let _=send.send(match r{Ok(b)=>Event::Unlocked(token,b),Err(e)=>Event::Error(token,format!("Windows Hello: {e}"))});ctx.request_repaint();});}
if Instant::now()<self.retry_at{ui.label("Před dalším pokusem chvíli vyčkejte.");}}},
            Dialog::Rename=>{ui.label("Změní se jen název souboru; příponu zachovejte.");let r=ui.add(egui::TextEdit::singleline(&mut self.rename).desired_width(f32::INFINITY));if (ui.button("Přejmenovat").clicked()||(r.lost_focus()&&ui.input(|i|i.key_pressed(egui::Key::Enter))))&& let Some(p)=self.path.clone().filter(|p|self.displayed_path.as_ref()==Some(p)&&self.allowed(p)){let name=self.rename.clone();let send=self.send.clone();let ctx=ctx.clone();self.busy=true;let token=self.operation_generation;std::thread::spawn(move||{let _=send.send(Event::Moved(token,p.clone(),crate::files::rename_photo(&p,&name).map_err(|e|e.to_string())));ctx.request_repaint();});self.dialog=Dialog::None;}},
            Dialog::Move=>{ui.label("Existující soubor se nikdy nepřepíše.");ui.add(egui::TextEdit::singleline(&mut self.move_target).hint_text("Cílová složka"));let recent=self.config.move_folders.clone();for p in recent.into_iter().filter(|p|self.allowed(p)).collect::<Vec<_>>(){if ui.button(display_path(&p)).clicked(){self.move_target=display_path(&p);}}
                if ui.button("Přesunout").clicked()&& let Some(p)=self.path.clone().filter(|p|self.displayed_path.as_ref()==Some(p)&&self.allowed(p)){let folder=self.config.move_folders.iter().find(|p|display_path(p)==self.move_target).cloned().unwrap_or_else(||PathBuf::from(&self.move_target));if !self.allowed(&folder){self.status="Cílová složka je zamčená".into();}else{Settings::remember(&mut self.config.move_folders,folder.clone());self.save();let send=self.send.clone();let ctx=ctx.clone();self.busy=true;let token=self.operation_generation;std::thread::spawn(move||{let _=send.send(Event::Moved(token,p.clone(),crate::files::move_photo(&p,&folder).map_err(|e|e.to_string())));ctx.request_repaint();});self.dialog=Dialog::None;}}},
            Dialog::Slideshow=>{
                if !self.progress_dialog_open { self.progress_dialog_open = true; self.refresh_source_progress(); }
                ui.horizontal(|ui| {
                    let old = self.config.slideshow_mode;
                    ui.selectable_value(&mut self.config.slideshow_mode, SlideshowMode::Manual, "Ručně");
                    ui.selectable_value(&mut self.config.slideshow_mode, SlideshowMode::Automatic, "Automaticky");
                    if old != self.config.slideshow_mode { if self.config.slideshow_mode == SlideshowMode::Automatic { self.start_selected_slideshow(); } else { self.playing = false; self.slideshow_at = Instant::now(); self.save(); } }
                    if ui.button(if self.playing && self.collection_active { "Pauza" } else { "Spustit" }).clicked() { if self.playing && self.collection_active { self.set_playing(false); } else { self.start_selected_slideshow(); } }
                });
                self.interval_control(ui);
                let rows: Vec<_> = self.config.slideshow_sources.iter().map(|s| self.source_progress.iter().find(|p| same_folder(&s.root, &p.root)).cloned()).collect();
                let (mut position, mut count, mut remaining, mut unknown) = (0u64, 0u64, 0u64, 0usize);
                for (source, row) in self.config.slideshow_sources.iter().zip(&rows) {
                    if !source.enabled || source.weight == 0 || !self.allowed(&source.root) { continue; }
                    if let Some(row) = row && let Some(total) = row.total {
                        position = position.saturating_add(row.position);
                        count = count.saturating_add(total);
                        remaining = remaining.saturating_add(row.remaining().unwrap_or(0));
                    } else { unknown += 1; }
                }
                ui.label(RichText::new(format!("Součet pozic: {position}/{count} · Zbývá: {remaining} fotek")).color(GOLD));
                if unknown > 0 { ui.label(format!("Nezjištěné zdroje: {unknown}. Souhrn zahrnuje jen známé indexy.")); }
                ui.add(egui::Label::new(RichText::new("Pozice není počet zhlédnutých fotek. Zbývá = další položky do konce indexu.").weak()).wrap()).on_hover_text("0/N = ještě nezačato. Po změně řazení se zachovává poslední soubor, takže se jeho pozice může posunout. Po konci indexu se zdroj opakuje.");
                if let Some(p) = &self.path && let Some(parent) = p.parent() { ui.label(format!("Aktivní složka: {}", display_path(parent))); }
                ui.separator();
                if ui.button("Přidat složku…").clicked() { self.pick(true,true); }
                let allowed: Vec<bool> = self.config.slideshow_sources.iter().map(|s| self.allowed(&s.root)).collect();
                let total: u64 = self.config.slideshow_sources.iter().zip(&allowed).filter(|(s, allowed)| **allowed && s.enabled).map(|(s, _)| s.weight as u64).sum();
                if !allowed.iter().any(|a| *a) { ui.label("Přidejte složku pro prezentaci."); }
                let mut changed = false; let mut remove = None; let mut orders = Vec::new(); let mut rescan = None; let mut reset = None;
                egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| { for (i, source) in self.config.slideshow_sources.iter_mut().enumerate() {
                    if !allowed[i] { continue; }
                    ui.separator();
                    ui.add(egui::Label::new(display_path(&source.root)).wrap());
                    ui.label(match rows[i].as_ref() {
                        Some(row) if row.total.is_some() => format!("Pozice v indexu: {}/{} · Zbývá: {} fotek", row.position, row.total.unwrap(), row.remaining().unwrap_or(0)),
                        Some(_) => "Index není připravený nebo dostupný".into(),
                        None => "Zjišťování počtu fotografií…".into(),
                    });
                    ui.horizontal_wrapped(|ui| {
                        changed |= ui.checkbox(&mut source.enabled, "Zapnuto").changed();
                        ui.label("Váha:");
                        changed |= ui.add(egui::DragValue::new(&mut source.weight).range(0..=1000)).changed();
                        let percent = if source.enabled && total > 0 { 100.0 * source.weight as f64 / total as f64 } else { 0.0 };
                        ui.label(format!("{percent:.1} %"));
                        let previous = (source.order, source.descending);
                        ui.label("Řazení:");
                        egui::ComboBox::from_id_salt(("source_order", i)).selected_text(source.order.label()).show_ui(ui, |ui| {
                            for order in SlideshowOrder::ALL { ui.selectable_value(&mut source.order, order, order.label()); }
                        });
                        let can_descend = !matches!(source.order, SlideshowOrder::Stored | SlideshowOrder::Random | SlideshowOrder::Favorites);
                        if previous.0 != source.order && !can_descend { source.descending = false; }
                        ui.add_enabled(can_descend, egui::Checkbox::new(&mut source.descending, "Sestupně"));
                        if previous != (source.order, source.descending) { orders.push((source.clone(), false)); }
                        if source.order == SlideshowOrder::Random && ui.small_button("Zamíchat").clicked() { orders.push((source.clone(), true)); }
                        if ui.small_button("Od začátku").on_hover_text("Vynuluje uloženou pozici této složky bez změny pořadí. Příští výběr začne první položkou; právě otevřený samostatný index zobrazí první fotku hned.").clicked() { reset = Some(source.root.clone()); }
                        if ui.small_button("Přeskenovat složku").on_hover_text("Pozastaví současnou prezentaci a otevře tuto složku").clicked() { rescan = Some(source.root.clone()); }
                        if ui.small_button("Odebrat").clicked() { remove = Some(i); }
                    });
                }});
                if let Some(i) = remove {
                    let root = self.config.slideshow_sources.remove(i).root;
                    self.config.slideshow_roots.retain(|p| !same_folder(p, &root));
                    changed = true;
                }
                if changed || !orders.is_empty() { self.save(); }
                if changed { self.update_mix(); }
                for (source, reshuffle) in orders { self.source_order(source, reshuffle); }
                if let Some(root) = reset { self.reset_source_position(root); }
                if let Some(root) = rescan { self.open_catalog(root, true); self.dialog = Dialog::None; }
                if total == 0 { ui.label("Zaškrtněte alespoň jednu složku a nastavte jí nenulovou váhu."); }
                if ui.add_enabled(total > 0, egui::Button::new("Otevřít / použít zapnuté složky")).clicked() { self.open_mixed(); self.dialog = Dialog::None; }
                ui.checkbox(&mut self.include_exif,"Nový sken: číst EXIF data pořízení (pomalejší)");
                if ui.button("Zrušit probíhající sken").clicked(){self.library.cancel.store(true,Ordering::Relaxed);}
            },
            Dialog::Help=>{egui::Grid::new("shortcuts").striped(true).show(ui,|ui|{for(k,a)in[("Ctrl+O / Ctrl+Shift+O","Obrázek / složka"),("← → / Page Up, Down","Předchozí / další"),("Home / End","První / poslední"),("0 / 1","Fit / skutečné 1:1"),("+ / − / kolečko / tažení","Zoom obrázku / posun"),("Levé / pravé tlačítko myši","Předchozí / další fotografie"),("Mediální předchozí / další","Předchozí / další fotografie"),("F / F2 / M","Oblíbená / název / přesun"),("Delete / Ctrl+Z","Smazat / vrátit během 10 s (nedostupný koš 30 s)"),("Ctrl+C","Obrázek do schránky"),("R / Shift+R","JPEG EXIF vpravo / vlevo"),("Mezerník / S","Přehrávat / indexy"),("H / F11 / Esc","Overlay / fullscreen / zavřít"),("Ctrl+L","Zamknout soukromé složky"),("Tab / Shift+Tab / Enter","Fokus / aktivace")]{ui.label(RichText::new(k).color(GOLD));ui.label(a);ui.end_row();}});ui.separator();ui.label("ATomImageViewer · ATomSoft · bez záruky");ui.hyperlink_to("GPL-3.0-or-later", "https://www.gnu.org/licenses/gpl-3.0.html");ui.label("Zdrojové soubory a sestavení: SOURCE.zip vedle aplikace.");},_=>{}
        }ui.separator();ui.label(RichText::new(&self.status).weak());});
        if !open {
            self.dialog = Dialog::None;
            self.browse_clear();
            self.pin.clear();
            self.pin_confirm.clear();
            self.save();
        }
    }
}
impl eframe::App for Viewer {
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
        self.drain();
        if self.gallery_open_pending && !self.busy && !self.gallery_dirty {
            self.gallery_expand();
        }
        while let Ok((generation, source)) = self.library.gallery_folder_rx.try_recv() {
            if generation == self.gallery.generation
                && self.gallery.context == crate::gallery::Context::Folder
            {
                self.gallery.set_source(source);
            }
        }
        if (self.overlay || self.gallery.expanded) && self.gallery.sync_policy(&self.policy) {
            self.grid_seed = None;
            let context = if self.gallery.context == crate::gallery::Context::Playback {
                crate::gallery::Context::Folder
            } else {
                self.gallery.context
            };
            self.gallery_reset(context);
        }
        if (self.overlay || self.gallery.expanded) && self.gallery_current != self.path {
            self.grid_seed = None;
            let changed_folder = self.gallery_current.as_ref().and_then(|p| p.parent())
                != self.path.as_ref().and_then(|p| p.parent());
            self.gallery_current = self.path.clone();
            if self.gallery.is_playback_grid() {
                // A different current photo invalidates the planner version and all old offsets.
                self.gallery_reset(crate::gallery::Context::Folder);
            } else if self.collection_active && !self.gallery.expanded {
                // Playback source is refreshed from the library actor below; preserve textures.
            } else if changed_folder && self.gallery.context == crate::gallery::Context::Folder {
                self.gallery_reset(self.gallery.context);
            } else {
                self.gallery.set_current(self.path.as_ref());
            }
        }
        let playback_active = playback_preview_needed(
            self.overlay,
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
                && reply.result.as_ref().map_or(true, |preview| {
                    self.policy.read().is_ok_and(|policy| {
                        preview
                            .photos
                            .iter()
                            .all(|photo| policy.allows(&photo.root) && policy.allows(&photo.path))
                    })
                })
                && current.as_ref() == self.playback_request.as_ref()
            {
                // Keep the existing window until the new one is complete. Small
                // progressive prefixes would clamp the scroll offset on every step.
                if !accept_playback_preview(&self.gallery, reply.complete) {
                    continue;
                }
                match reply.result {
                    Ok(snapshot) => apply_playback_preview(
                        &mut self.gallery,
                        &mut self.grid_seed,
                        snapshot,
                        reply.version,
                    ),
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
        if !playback_active && self.gallery.is_playback() && !self.gallery.is_playback_grid() {
            self.playback_request = None;
            self.gallery_reset(self.gallery.context);
        }
        while let Ok(reply) = self.library.playback_grid_rx.try_recv() {
            if self.gallery.is_playback_grid()
                && self.gallery.expanded
                && !self.busy
                && self.grid_inflight == Some((reply.id, reply.start))
            {
                self.grid_inflight = None;
                if let Some(error) = reply.error {
                    self.grid_click = None;
                    self.grid_verifying = false;
                    self.gallery.grid_error(error);
                } else if self.gallery.playback_version() != Some(reply.version) {
                    self.grid_seed = None;
                    self.grid_click = None;
                    self.grid_verifying = false;
                    self.grid_continue = None;
                    self.gallery
                        .grid_error("Pořadí přehrávání se změnilo; otevřete galerii znovu.".into());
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
                    self.gallery.accept_grid_page(
                        reply.version,
                        reply.start,
                        reply.known_end,
                        reply.items,
                        reply.truncated,
                        reply.complete,
                    );
                    if reply.pending && !reply.truncated {
                        self.grid_continue = Some(reply.start);
                        ctx.request_repaint();
                    } else if verification_failed {
                        self.status =
                            "Výběr se změnil nebo jej nelze ověřit; zkuste to znovu.".into();
                    } else if let Some(item) = verified_pick {
                        self.gallery_select(item);
                    }
                }
            }
        }
        self.tick_transition();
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
        self.keyboard(&ctx);
        while let Some(command) = self.media_keys.poll() {
            if ctx.input(|i| i.viewport().focused == Some(true))
                && matches!(self.dialog, Dialog::None | Dialog::Slideshow)
                && self.crop_session.is_none()
            {
                match command {
                    MediaCommand::Next => self.navigate(1),
                    MediaCommand::Previous => self.navigate(-1),
                    MediaCommand::TogglePlayback => self.set_playing(!self.playing),
                }
            }
        }
        self.tick_animation();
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
                .next()
        });
        if let Some(p) = dropped {
            self.open(p);
        }
        let rect = ui.max_rect();
        let photo_viewport = if self.crop_session.is_some() {
            egui::Rect::from_min_max(
                rect.min + egui::vec2(16.0, 112.0),
                rect.max - egui::vec2(16.0, 24.0),
            )
        } else {
            rect
        };
        ui.painter().rect_filled(rect, 0, Color32::BLACK);
        let r = ui.allocate_rect(rect, egui::Sense::click_and_drag());
        if !self.gallery.expanded
            && self.crop_session.is_none()
            && self.dialog == Dialog::None
            && (r.dragged() || r.hovered() && ctx.input(|i| i.smooth_scroll_delta.y) != 0.0)
        {
            self.finish_transition();
        }
        if !self.gallery.expanded
            && let (Some(_texture), Some(photo)) = (&self.texture, &self.photo)
        {
            let native = Vec2::new(photo.original[0] as f32, photo.original[1] as f32)
                / ctx.pixels_per_point();
            let fit = (rect.width() / native.x).min(rect.height() / native.y);
            if r.hovered()
                && self.dialog == Dialog::None
                && !self.gallery.expanded
                && self.crop_session.is_none()
            {
                let scroll = ctx.input(|i| i.smooth_scroll_delta.y);
                if scroll != 0.0 {
                    if self.fit {
                        self.zoom = fit;
                        self.fit = false;
                    }
                    self.zoom = (self.zoom * (scroll * 0.002).exp()).clamp(0.01, 32.0);
                }
            }
            if r.dragged()
                && self.dialog == Dialog::None
                && !self.gallery.expanded
                && self.crop_session.is_none()
            {
                self.pan += r.drag_delta();
            }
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
                self.first_drawn = true;
                self.first_photo_at = Some(Instant::now());
                if let Some(path) = std::env::var_os("LUMENVIEW_METRICS") {
                    let _=std::fs::write(path,serde_json::json!({"first_drawable_ms":self.started.elapsed().as_secs_f64()*1000.0,"position":self.view.as_ref().map(|v|v.position),"total":self.view.as_ref().map(|v|v.total)}).to_string());
                }
            }
        } else if !self.busy && !self.gallery.expanded {
            let c = rect.center();
            let p = ui.painter();
            p.text(
                c - Vec2::new(0.0, 94.0),
                egui::Align2::CENTER_CENTER,
                "AT",
                egui::FontId::proportional(68.0),
                GOLD,
            );
            p.text(
                c - Vec2::new(0.0, 10.0),
                egui::Align2::CENTER_CENTER,
                "Fotografie v hlavní roli.",
                egui::FontId::proportional(30.0),
                Color32::from_rgb(237, 236, 229),
            );
            p.text(
                c + Vec2::new(0.0, 36.0),
                egui::Align2::CENTER_CENTER,
                "Otevřete obrázek nebo jej přetáhněte sem.  Ctrl+O",
                egui::FontId::proportional(16.0),
                Color32::from_gray(150),
            );
            p.text(
                c + Vec2::new(0.0, 78.0),
                egui::Align2::CENTER_CENTER,
                "Rychlé prohlížení  ·  Uložené slideshow  ·  Vaše soukromí",
                egui::FontId::proportional(13.0),
                Color32::from_gray(100),
            );
        }
        self.paint_feedback(ui, photo_viewport);
        if self.photo.is_some()
            && self.crop_session.is_none()
            && !self.gallery.expanded
            && self.dialog == Dialog::None
            && !ctx.egui_wants_keyboard_input()
            && let Some(direction) = photo_click_direction(&r)
        {
            self.navigate(direction);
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
                        if ui.small_button("Skrýt oznámení").clicked() {
                            self.sidecar_notice = None;
                        }
                    });
                });
        }
        if self.crop_session.is_none() && self.overlay {
            self.toolbar(&ctx, rect, snackbar)
        } else if self.crop_session.is_none()
            && (self.dialog != Dialog::None || self.restore_button_ready(&ctx))
        {
            if !self.restore_marked {
                crate::startup_profile::mark("first_ui_restore_paint");
                self.restore_marked = true;
            }
            egui::Area::new(egui::Id::unique("restore-ui"))
                .anchor(egui::Align2::LEFT_TOP, [16.0, 16.0_f32.max(below_snackbar)])
                .show(&ctx, |ui| {
                    if ui.small_button("Ovládání · H").clicked() {
                        self.overlay = true;
                    }
                });
        }
        if (self.overlay || self.gallery.expanded)
            && self.crop_session.is_none()
            && self.dialog == Dialog::None
            && !self.gallery_dirty
        {
            self.gallery.grid_available =
                self.grid_seed.is_some() && self.view.as_ref().is_some_and(|v| v.mixed);
            let was_expanded = self.gallery.expanded;
            let (item, context) = self.gallery.show(
                &ctx,
                &self.policy,
                self.path.clone(),
                self.config.reduce_motion,
                self.config.thumbnail_fill,
            );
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
                self.grid_inflight = Some((id, start));
                let _ = self.library.tx.send((
                    id,
                    Command::PlaybackGrid {
                        start,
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
                            ui.label("Ověřuji vybranou fotografii…");
                            if ui.button("Zrušit výběr").clicked() {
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
                            ui.label("Přecházím v pořadí přehrávání…");
                            if ui.button("Zrušit").clicked() {
                                self.library.cancel.store(true, Ordering::Relaxed);
                            }
                        });
                    });
                });
        }
        self.dialogs(&ctx);
        if self.settings_warning {
            egui::Window::new("Obnova nastavení")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .show(&ctx, |ui| {
                    ui.label("Nastavení nebylo možné načíst. Byla použita poslední platná záloha, pokud byla dostupná; jinak výchozí hodnoty.");
                    ui.label("Původní soubor bude před dalším uložením zachován v adresáři settings.json.backups.");
                    if ui.button("Rozumím").clicked() {
                        self.settings_warning = false;
                    }
                });
        }
        if snackbar.is_some() {
            // A full gallery is another foreground area; keep Undo above it as well.
            ctx.move_to_top(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique("delete-snackbar"),
            ));
        }
        if self.playing
            && (self.busy
                || self.delete_pending
                || self.transition.is_some()
                || (self.dialog != Dialog::None && self.dialog != Dialog::Slideshow))
        {
            self.slideshow_at = Instant::now();
        }
        if self.playing
            && !self.busy
            && !self.delete_pending
            && self.transition.is_none()
            && (self.dialog == Dialog::None || self.dialog == Dialog::Slideshow)
            && self.slideshow_at.elapsed().as_secs_f32() >= self.config.slideshow_seconds
        {
            self.navigate(1);
            self.slideshow_at = Instant::now();
        }
        if self.playing || self.busy {
            ctx.request_repaint_after(Duration::from_millis(30));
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
impl Drop for Viewer {
    fn drop(&mut self) {
        if let Some(session) = &self.crop_session {
            session.cancel.store(true, Ordering::Release);
        }
        self.library.cancel.store(true, Ordering::Relaxed);
        // Keep the library worker alive until pending filesystem rollbacks have
        // repaired their indexes as well. Dropping the actor later would lose
        // these final notifications when the UI has already stopped polling.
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
                D::Committed { path, .. } if self.allowed(&path) => {
                    self.config.favorites.retain(|p| !same_folder(p, &path));
                    Some(Command::CommitDelete(path, roots.clone()))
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
        let _ = self.config.save_to(&self.settings_path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        app.gallery.expanded = true;
        let mut output = ctx.run_ui(
            egui::RawInput {
                events: vec![plus()],
                ..Default::default()
            },
            |ui| {
                ui.button("thumbnail").request_focus();
                assert!(ui.ctx().egui_wants_keyboard_input());
                app.keyboard(ui.ctx());
            },
        );
        output.textures_delta.clear();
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
    fn keyboard_zoom_accepts_repeats_and_shift_but_not_shortcuts_or_equals() {
        let event = |key, modifiers, pressed, repeat| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat,
            modifiers,
        };
        assert_eq!(
            Viewer::keyboard_zoom_factor(&event(
                egui::Key::Plus,
                egui::Modifiers::SHIFT,
                true,
                true
            )),
            Some(1.2)
        );
        assert_eq!(
            Viewer::keyboard_zoom_factor(&event(
                egui::Key::Minus,
                egui::Modifiers::NONE,
                true,
                false
            )),
            Some(1.0 / 1.2)
        );
        for modifiers in [
            egui::Modifiers::CTRL,
            egui::Modifiers::ALT,
            egui::Modifiers::COMMAND,
        ] {
            assert_eq!(
                Viewer::keyboard_zoom_factor(&event(egui::Key::Plus, modifiers, true, false)),
                None
            );
        }
        assert_eq!(
            Viewer::keyboard_zoom_factor(&event(
                egui::Key::Equals,
                egui::Modifiers::NONE,
                true,
                false
            )),
            None
        );
        assert_eq!(
            Viewer::keyboard_zoom_factor(&event(
                egui::Key::Plus,
                egui::Modifiers::NONE,
                false,
                false
            )),
            None
        );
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
}
