//! Latest-request worker with a small CPU cache. Never waits for folder indexing.
use crate::localization::{format as trf, text as tr};
use eframe::egui;
use image::{ImageDecoder, ImageReader};
use std::{
    io::{BufRead, BufReader, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock, mpsc},
    time::Instant,
};

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
pub(crate) mod jpeg_preview;

const MAX_IMAGE_DIMENSION: u32 = 32768;
const MAX_DECODE_BYTES: u64 = 384 * 1024 * 1024;

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn large_jpeg((width, height): (u32, u32)) -> bool {
    width <= MAX_IMAGE_DIMENSION
        && height <= MAX_IMAGE_DIMENSION
        && (u64::from(width) * u64::from(height) >= 32_000_000 || width > 8192 || height > 8192)
}

struct DecodedFrame {
    pixels: image::DynamicImage,
    dimensions: (u32, u32),
    orientation: image::metadata::Orientation,
    reduced: bool,
}

fn decode_standard(
    mut reader: ImageReader<impl BufRead + Seek>,
    _path: &Path,
    _preview_allowed: bool,
    id: u64,
) -> anyhow::Result<DecodedFrame> {
    use crate::startup_profile::span_request;

    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    limits.max_image_width = Some(MAX_IMAGE_DIMENSION);
    limits.max_image_height = Some(MAX_IMAGE_DIMENSION);
    reader.limits(limits);
    let (decoder, orientation) = {
        let _s = span_request("decoder_create_orientation", id);
        let mut decoder = reader.into_decoder()?;
        let orientation = decoder.orientation()?;
        (decoder, orientation)
    };
    let dimensions = decoder.dimensions();
    #[cfg(windows)]
    if _preview_allowed && large_jpeg(dimensions) {
        let _s = span_request("jpeg_native_preview", id);
        if let Ok(pixels) = crate::jpeg_native::decode(_path, dimensions) {
            return Ok(DecodedFrame {
                pixels,
                dimensions,
                orientation,
                reduced: true,
            });
        }
    }

    let _s = span_request("pixel_decode", id);
    Ok(DecodedFrame {
        pixels: image::DynamicImage::from_decoder(decoder)?,
        dimensions,
        orientation,
        reduced: false,
    })
}

pub struct Photo {
    pub pixels: Arc<egui::ColorImage>,
    pub reduced_preview: bool,
    pub original: [u32; 2],
    pub source_original: [u32; 2],
    pub source_orientation: u8,
    pub crop_supported: bool,
    pub rotate_supported: bool,
    pub source_identity: crate::crop::SourceIdentity,
    pub applied_crop: Option<crate::crop::Bounds>,
    pub sidecar_warning: Option<String>,
    pub sidecar_present: bool,
    pub(crate) editor_edit: Option<crate::crop_edits::EditorEdit>,
    pub metadata: crate::metadata::PhotoMetadata,
    pub elapsed_ms: f64,
}
pub struct Request {
    pub id: u64,
    pub path: PathBuf,
    pub prefetch: Vec<PathBuf>,
}

#[cfg(windows)]
struct ForegroundDecodePriority;

#[cfg(windows)]
impl ForegroundDecodePriority {
    fn enter() -> Option<Self> {
        use windows::Win32::System::Threading::{
            GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
            THREAD_PRIORITY_NORMAL,
        };
        // These calls operate on the current thread's pseudo-handle. Leave any
        // existing priority override alone.
        unsafe {
            let thread = GetCurrentThread();
            if GetThreadPriority(thread) != THREAD_PRIORITY_NORMAL.0 {
                return None;
            }
            SetThreadPriority(thread, THREAD_PRIORITY_ABOVE_NORMAL).ok()?;
        }
        Some(Self)
    }
}

#[cfg(windows)]
impl Drop for ForegroundDecodePriority {
    fn drop(&mut self) {
        use windows::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_NORMAL,
        };
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL) };
    }
}

pub enum Command {
    Load(Request),
    LoadOriginal(Request),
    LoadHighQuality(Request),
    LoadFresh(Request),
    Prefetch(Vec<PathBuf>),
}
impl Command {
    fn request(&self) -> Option<&Request> {
        match self {
            Self::Load(r)
            | Self::LoadOriginal(r)
            | Self::LoadHighQuality(r)
            | Self::LoadFresh(r) => Some(r),
            Self::Prefetch(_) => None,
        }
    }
}
fn coalesce(current: Command, next: Command) -> Command {
    match (current, next) {
        (
            _,
            load @ (Command::Load(_)
            | Command::LoadOriginal(_)
            | Command::LoadHighQuality(_)
            | Command::LoadFresh(_)),
        ) => load,
        (
            load @ (Command::Load(_)
            | Command::LoadOriginal(_)
            | Command::LoadHighQuality(_)
            | Command::LoadFresh(_)),
            Command::Prefetch(_),
        ) => load,
        (_, hint @ Command::Prefetch(_)) => hint,
    }
}
pub struct Ready {
    pub authorization: Option<crate::privacy::Authorization>,
    pub id: u64,
    pub path: PathBuf,
    pub photo: Result<Arc<Photo>, String>,
}
pub struct Worker {
    pub tx: RequestSender,
    pub rx: mpsc::Receiver<Ready>,
    context: Arc<RwLock<Option<egui::Context>>>,
}

pub struct RequestSender {
    local: mpsc::Sender<Command>,
    network: mpsc::Sender<Command>,
    drives: Option<DriveLanes>,
}
struct DriveLanes {
    system: Option<u8>,
    senders: Mutex<std::collections::HashMap<u8, mpsc::Sender<Command>>>,
    results: mpsc::Sender<Ready>,
    context: Arc<RwLock<Option<egui::Context>>>,
    policy: Arc<RwLock<crate::privacy::PrivacySnapshot>>,
    cache: Arc<Mutex<Cache>>,
}
impl RequestSender {
    pub fn send(&self, command: Command) -> Result<(), mpsc::SendError<Command>> {
        use std::path::{Component, Prefix};
        let Some(request) = command.request() else {
            return self.local.send(command);
        };
        // Classify from path syntax alone. A Windows drive-type probe can
        // block, so isolate each non-system drive without probing it here.
        let Some(Component::Prefix(prefix)) = request.path.components().next() else {
            return self.local.send(command);
        };
        match prefix.kind() {
            Prefix::UNC(..) | Prefix::VerbatimUNC(..) => self.network.send(command),
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)
                if let Some(drives) = &self.drives
                    && Some(letter) != drives.system =>
            {
                let mut senders = drives.senders.lock().expect("photo drive lanes");
                senders
                    .entry(letter)
                    .or_insert_with(|| {
                        Worker::start_lane(
                            "photo-decoder-drive",
                            drives.results.clone(),
                            drives.context.clone(),
                            drives.policy.clone(),
                            drives.cache.clone(),
                        )
                    })
                    .send(command)
            }
            _ => self.local.send(command),
        }
    }

    #[cfg(test)]
    pub(crate) fn single_for_test(tx: mpsc::Sender<Command>) -> Self {
        Self {
            local: tx.clone(),
            network: tx,
            drives: None,
        }
    }
}
fn source_capabilities(
    path: &Path,
    format: Option<image::ImageFormat>,
    static_png: bool,
) -> (bool, bool) {
    // Platform decoders supply viewing pixels. A RAW image can share TIFF's
    // signature while having no safe round trip through the TIFF writer.
    if crate::system_codecs::needs_fallback(path, format) {
        return (false, false);
    }
    let jpeg = format == Some(image::ImageFormat::Jpeg);
    let crop = jpeg || (format == Some(image::ImageFormat::Png) && static_png);
    let rotate = crate::rotation::supports(path, format);
    (crop, rotate)
}
/// Full-quality, orientation- and edit-aware decode for the collision comparison.
pub(crate) fn comparison_original(
    path: &Path,
    policy: &RwLock<crate::privacy::PrivacySnapshot>,
    compare_pixels: bool,
) -> anyhow::Result<(Photo, Option<ComparisonPixels>)> {
    let mut pixels = None;
    let photo = load_with_comparison(
        path,
        0,
        false,
        false,
        true,
        policy,
        compare_pixels.then_some(&mut pixels),
    )?;
    Ok((photo, pixels))
}

#[derive(PartialEq, Eq)]
pub(crate) struct ComparisonPixels {
    dimensions: (u32, u32),
    color: image::ColorType,
    digest: [u8; 32],
}

fn comparison_pixels(decoded: &image::DynamicImage) -> ComparisonPixels {
    use blake2::{Blake2s256, Digest};
    let color = decoded.color();
    let (color, digest) = if color.bytes_per_pixel() == color.channel_count() {
        let rgba = decoded.as_rgba8();
        let converted;
        let bytes = match rgba {
            Some(pixels) => pixels.as_raw(),
            None => {
                converted = decoded.to_rgba8();
                converted.as_raw()
            }
        };
        (image::ColorType::Rgba8, Blake2s256::digest(bytes).into())
    } else {
        (color, Blake2s256::digest(decoded.as_bytes()).into())
    };
    ComparisonPixels {
        dimensions: (decoded.width(), decoded.height()),
        color,
        digest,
    }
}
fn load(
    path: &Path,
    id: u64,
    prefetch: bool,
    original_mode: bool,
    high_quality: bool,
    policy: &RwLock<crate::privacy::PrivacySnapshot>,
) -> anyhow::Result<Photo> {
    load_with_comparison(
        path,
        id,
        prefetch,
        original_mode,
        high_quality,
        policy,
        None,
    )
}
fn load_with_comparison(
    path: &Path,
    id: u64,
    prefetch: bool,
    original_mode: bool,
    high_quality: bool,
    policy: &RwLock<crate::privacy::PrivacySnapshot>,
    pixels: Option<&mut Option<ComparisonPixels>>,
) -> anyhow::Result<Photo> {
    use crate::startup_profile::span_request;
    let _load = span_request(
        if prefetch {
            "prefetch_load"
        } else {
            "media_load"
        },
        id,
    );
    let time = Instant::now();
    if original_mode && !crate::crop_edits::is_supported_static(path)? {
        anyhow::bail!(tr("cropping-is-supported-only-for-static-jpeg-and"));
    }
    let reader = {
        let _s = span_request("reader_open_guess", id);
        let file = std::fs::File::open(path)?;
        let metadata = file.metadata()?;
        let source_identity = crate::crop::SourceIdentity::from_metadata(&metadata);
        let check = file.try_clone()?;
        (
            ImageReader::new(BufReader::new(file)).with_guessed_format()?,
            source_identity,
            check,
        )
    };
    let (mut reader, source_identity, opened_file) = reader;
    let format = reader.format();
    let is_jpeg = format == Some(image::ImageFormat::Jpeg);
    let static_png = if format == Some(image::ImageFormat::Png) {
        let mut buffered = reader.into_inner();
        let position = buffered.stream_position()?;
        let supported =
            crate::crop_edits::is_supported_static_reader(&mut buffered).unwrap_or(false);
        buffered.seek(SeekFrom::Start(position))?;
        reader = ImageReader::with_format(buffered, image::ImageFormat::Png);
        supported
    } else {
        false
    };
    let (crop_supported, rotate_supported) = source_capabilities(path, format, static_png);
    let has_sidecar = crate::crop_edits::has_sidecar(path)?;
    let preview_allowed = is_jpeg && !original_mode && !high_quality && !has_sidecar;
    let frame = if crate::system_codecs::needs_fallback(path, format) {
        let _span = span_request("system_codec_decode", id);
        let (pixels, orientation) = crate::system_codecs::decode(&opened_file, path, None)?;
        DecodedFrame {
            dimensions: (pixels.width(), pixels.height()),
            pixels,
            orientation,
            reduced: false,
        }
    } else {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            match preview_allowed
                .then(|| jpeg_preview::try_decode(&opened_file, source_identity.len, id))
                .flatten()
            {
                Some(Ok(frame)) => frame,
                Some(Err(bytes)) => decode_standard(
                    ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Jpeg),
                    path,
                    false,
                    id,
                )?,
                None => decode_standard(reader, path, false, id)?,
            }
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        decode_standard(reader, path, preview_allowed, id)?
    };
    let DecodedFrame {
        pixels: mut decoded,
        dimensions,
        orientation,
        reduced: reduced_preview,
    } = frame;
    {
        let _s = span_request("orientation_apply", id);
        decoded.apply_orientation(orientation);
    }
    if let Some(pixels) = pixels
        && (static_png
            || matches!(
                format,
                Some(image::ImageFormat::Jpeg | image::ImageFormat::Bmp | image::ImageFormat::Qoi)
            ))
    {
        *pixels = Some(comparison_pixels(&decoded));
    }
    let source_original = if matches!(orientation.to_exif(), 5..=8) {
        [dimensions.1, dimensions.0]
    } else {
        [dimensions.0, dimensions.1]
    };
    let source_orientation = orientation.to_exif();
    let mut sidecar_warning = None;
    let sidecar_present = has_sidecar && crate::crop_edits::is_owned(path, policy).unwrap_or(false);
    let editor_edit = original_mode
        .then(|| {
            crate::crop_edits::read_editor_edit(
                path,
                &source_identity,
                source_original,
                source_orientation,
                policy,
            )
            .ok()
        })
        .flatten();
    let applied_crop = if original_mode || !has_sidecar {
        None
    } else {
        match crate::crop_edits::is_supported_static(path) {
            Ok(true) => match crate::crop_edits::load(
                path,
                &source_identity,
                source_original,
                source_orientation,
                policy,
            ) {
                Ok(bounds) => bounds,
                Err(error) => {
                    sidecar_warning = Some(trf(
                        "could-not-load-the-crop-edit",
                        &[("error", (error).to_string())],
                    ));
                    None
                }
            },
            Ok(false) => {
                sidecar_warning = Some(tr("edits-are-supported-only-for-static-jpeg-and").into());
                None
            }
            Err(error) => {
                sidecar_warning = Some(trf(
                    "could-not-verify-the-edit-format",
                    &[("error", (error).to_string())],
                ));
                None
            }
        }
    };
    if let Some(b) = applied_crop {
        decoded = decoded.crop_imm(b.x, b.y, b.width, b.height);
    }
    anyhow::ensure!(
        crate::crop::SourceIdentity::from_metadata(&opened_file.metadata()?) == source_identity,
        tr("the-source-image-changed-while-loading")
    );
    let current = std::fs::symlink_metadata(path)?;
    anyhow::ensure!(
        current.is_file()
            && !current.file_type().is_symlink()
            && crate::crop::SourceIdentity::from_metadata(&current) == source_identity,
        tr("the-source-image-changed-while-loading")
    );
    if reduced_preview {
        anyhow::ensure!(
            !crate::crop_edits::has_sidecar(path)?,
            tr("the-crop-edit-changed-while-loading")
        );
    }
    let original = if reduced_preview {
        source_original
    } else {
        [decoded.width(), decoded.height()]
    };
    // Stay below guaranteed GPU limits; preserve aspect ratio for panoramas.
    if decoded.width() > 8192 || decoded.height() > 8192 {
        let _s = span_request("preview_resize", id);
        decoded = decoded.resize(8192, 8192, image::imageops::FilterType::Triangle);
    }
    let rgba = {
        let _s = span_request("rgba_conversion", id);
        decoded.into_rgba8()
    };
    let pixels = {
        let _s = span_request("colorimage_conversion", id);
        Arc::new(egui::ColorImage::from_rgba_unmultiplied(
            [rgba.width() as usize, rgba.height() as usize],
            rgba.as_raw(),
        ))
    };
    let metadata = {
        let _s = span_request("metadata_read", id);
        crate::metadata::read(path)
    };
    Ok(Photo {
        pixels,
        reduced_preview,
        original,
        source_original,
        source_orientation,
        crop_supported,
        rotate_supported,
        source_identity,
        applied_crop,
        sidecar_warning,
        sidecar_present,
        editor_edit,
        metadata,
        elapsed_ms: time.elapsed().as_secs_f64() * 1000.0,
    })
}
#[derive(Clone, PartialEq, Eq)]
struct CacheStamp {
    source: crate::crop::SourceIdentity,
    sidecar: Option<(crate::crop::SourceIdentity, bool)>,
}
fn cache_stamp(path: &Path) -> anyhow::Result<CacheStamp> {
    let source = crate::crop::source_identity(path)?;
    let (_, sidecar_metadata) = crate::crop_edits::sidecar_metadata(path)?;
    let sidecar = match sidecar_metadata {
        Ok(m) => Some((
            crate::crop::SourceIdentity::from_metadata(&m),
            m.file_type().is_symlink() || !m.is_file(),
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    Ok(CacheStamp { source, sidecar })
}
struct Cached {
    path: PathBuf,
    stamp: CacheStamp,
    photo: Arc<Photo>,
}
const CACHE_BYTES: usize = 192 * 1024 * 1024;

#[derive(Default)]
struct Cache {
    entries: Vec<Cached>,
    generation: u64,
    // A queued request in a blocked mount lane may start after a newer
    // foreground request has already finished on the other lane.
    latest_mount_request: Option<u64>,
}
impl Cache {
    fn superseded(&self, id: u64) -> bool {
        self.latest_mount_request.is_some_and(|latest| latest != id)
    }
    fn advance(&mut self, clear: bool) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        if clear {
            self.entries.clear();
        }
        self.generation
    }
    fn insert(&mut self, item: Cached, foreground: bool) {
        self.entries.retain(|c| c.path != item.path);
        let index = if foreground || self.entries.is_empty() {
            0
        } else {
            1
        };
        self.entries.insert(index, item);
        while self.entries.len() > 3
            || self
                .entries
                .iter()
                .map(|c| c.photo.pixels.pixels.len() * 4)
                .sum::<usize>()
                > CACHE_BYTES
        {
            if self.entries.len() <= 1 {
                break;
            }
            self.entries.pop();
        }
    }
}
#[cfg(test)]
type PrefetchTestHook = (PathBuf, mpsc::Sender<()>, mpsc::Receiver<()>);
#[cfg(test)]
static PREFETCH_TEST_HOOK: std::sync::OnceLock<Mutex<Option<PrefetchTestHook>>> =
    std::sync::OnceLock::new();

fn resolve_media_path(
    requested: PathBuf,
    policy: &RwLock<crate::privacy::PrivacySnapshot>,
    request_id: Option<u64>,
) -> (PathBuf, bool) {
    let _total = request_id
        .map(|id| crate::startup_profile::span_request("requested_path_resolve_and_policy", id));
    let canonical = {
        let _resolve =
            request_id.map(|id| crate::startup_profile::span_request("requested_path_resolve", id));
        requested.canonicalize()
    };
    let _check =
        request_id.map(|id| crate::startup_profile::span_request("requested_path_policy", id));
    match canonical {
        Ok(path) => {
            let allowed = crate::privacy::allows_resolved_worker(policy, &requested, &path);
            (path, allowed)
        }
        Err(_) => {
            let allowed = crate::privacy::allows_worker(policy, &requested);
            (requested, allowed)
        }
    }
}

fn prefetch_one(
    path: PathBuf,
    generation: u64,
    policy: &RwLock<crate::privacy::PrivacySnapshot>,
    cache: &Mutex<Cache>,
) {
    if !cache.lock().is_ok_and(|c| c.generation == generation) {
        return;
    }
    let (path, allowed) = resolve_media_path(path, policy, None);
    if !allowed {
        return;
    }
    let Some(before) = cache_stamp(&path).ok() else {
        return;
    };
    if cache.lock().is_ok_and(|c| {
        c.generation != generation
            || c.entries
                .iter()
                .any(|entry| entry.path == path && entry.stamp == before)
    }) {
        return;
    }
    #[cfg(test)]
    {
        let hook = PREFETCH_TEST_HOOK.get_or_init(|| Mutex::new(None));
        let mut guard = hook.lock().unwrap();
        let hook = if guard.as_ref().is_some_and(|h| h.0 == path) {
            guard.take()
        } else {
            None
        };
        drop(guard);
        if let Some((_, entered, release)) = hook {
            let _ = entered.send(());
            let _ = release.recv_timeout(std::time::Duration::from_secs(10));
        }
    }
    let Ok(photo) = load(&path, u64::MAX, true, false, false, policy) else {
        return;
    };
    if !crate::privacy::allows_worker(policy, &path)
        || cache_stamp(&path).ok().as_ref() != Some(&before)
    {
        return;
    }
    if let Ok(mut cache) = cache.lock()
        && cache.generation == generation
    {
        cache.insert(
            Cached {
                path,
                stamp: before,
                photo: Arc::new(photo),
            },
            false,
        );
    }
}
type PrefetchJob = (u64, Vec<PathBuf>);
struct PrefetchQueue {
    wake: mpsc::SyncSender<()>,
    latest: Arc<Mutex<Option<PrefetchJob>>>,
}
fn bounded_prefetch_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut unique = Vec::with_capacity(2);
    for path in paths {
        if !unique.contains(&path) {
            unique.push(path);
            if unique.len() == 2 {
                break;
            }
        }
    }
    unique
}
fn schedule_prefetch(
    sender: &mut Option<PrefetchQueue>,
    generation: u64,
    paths: Vec<PathBuf>,
    cache: &Arc<Mutex<Cache>>,
    policy: &Arc<RwLock<crate::privacy::PrivacySnapshot>>,
) {
    let paths = bounded_prefetch_paths(paths);
    if paths.is_empty() {
        return;
    }
    let sender = sender.get_or_insert_with(|| {
        let (tx, rx) = mpsc::sync_channel::<()>(1);
        let latest = Arc::new(Mutex::new(None::<PrefetchJob>));
        let worker_latest = latest.clone();
        let cache = cache.clone();
        let policy = policy.clone();
        std::thread::Builder::new()
            .name("photo-prefetch".into())
            .spawn(move || {
                while rx.recv().is_ok() {
                    let job = worker_latest.lock().expect("prefetch queue").take();
                    if let Some((generation, paths)) = job {
                        for path in paths {
                            prefetch_one(path, generation, &policy, &cache);
                        }
                    }
                }
            })
            .expect("photo prefetch worker");
        PrefetchQueue { wake: tx, latest }
    });
    *sender.latest.lock().expect("prefetch queue") = Some((generation, paths));
    let _ = sender.wake.try_send(());
}
fn receive_latest(requests: &mpsc::Receiver<Command>) -> Option<Command> {
    let first = requests.recv().ok()?;
    Some(requests.try_iter().fold(first, coalesce))
}

// Unix mount discovery may inspect local symlinks. Do it on one dispatcher
// before any potentially blocking resolution or decode in the two workers.
#[cfg(any(test, target_os = "linux", target_os = "macos"))]
fn dispatch_mounts(
    local: mpsc::Sender<Command>,
    network: mpsc::Sender<Command>,
    cache: Arc<Mutex<Cache>>,
    is_network: impl Fn(&Path) -> bool + Send + 'static,
) -> mpsc::Sender<Command> {
    let (tx, requests) = mpsc::channel();
    std::thread::Builder::new()
        .name("photo-mount-dispatch".into())
        .spawn(move || {
            while let Some(command) = receive_latest(&requests) {
                let sender = if let Some(request) = command.request() {
                    cache.lock().expect("cache").latest_mount_request = Some(request.id);
                    if is_network(&request.path) {
                        &network
                    } else {
                        &local
                    }
                } else {
                    // Hints already run on a separate, latest-only prefetch worker.
                    &local
                };
                if sender.send(command).is_err() {
                    break;
                }
            }
        })
        .expect("photo mount dispatcher");
    tx
}

impl Worker {
    pub fn new(ctx: egui::Context, policy: Arc<RwLock<crate::privacy::PrivacySnapshot>>) -> Self {
        let worker = Self::start(policy);
        worker.attach_context(ctx);
        worker
    }
    pub fn start(policy: Arc<RwLock<crate::privacy::PrivacySnapshot>>) -> Self {
        let (results, rx) = mpsc::channel();
        let context = Arc::new(RwLock::new(None::<egui::Context>));
        let cache = Arc::new(Mutex::new(Cache::default()));
        // A synchronously blocked network request must not serialize unrelated
        // local requests. Each lane still coalesces to the latest pending work.
        let local = Self::start_lane(
            "photo-decoder",
            results.clone(),
            context.clone(),
            policy.clone(),
            cache.clone(),
        );
        let network = Self::start_lane(
            "photo-decoder-network",
            results.clone(),
            context.clone(),
            policy.clone(),
            cache.clone(),
        );
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let local = dispatch_mounts(local, network.clone(), cache.clone(), |path| {
            let mut mounts = crate::network_mounts::Mounts::read();
            std::path::absolute(path).map_or(true, |path| mounts.is_network(&path))
        });
        let system = std::env::var("SystemDrive")
            .ok()
            .and_then(|drive| drive.as_bytes().first().copied())
            .map(|letter| letter.to_ascii_uppercase());
        let drives = DriveLanes {
            system,
            senders: Mutex::new(std::collections::HashMap::new()),
            results,
            context: context.clone(),
            policy,
            cache,
        };
        Self {
            tx: RequestSender {
                local,
                network,
                drives: Some(drives),
            },
            rx,
            context,
        }
    }

    fn start_lane(
        name: &str,
        results: mpsc::Sender<Ready>,
        worker_context: Arc<RwLock<Option<egui::Context>>>,
        policy: Arc<RwLock<crate::privacy::PrivacySnapshot>>,
        cache: Arc<Mutex<Cache>>,
    ) -> mpsc::Sender<Command> {
        let (tx, requests) = mpsc::channel::<Command>();
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let mut prefetch_tx: Option<PrefetchQueue> = None;
                while let Some(command) = receive_latest(&requests) {
                    let (request, original_mode, fresh, high_quality) = match command {
                        Command::Load(r) => (Some(r), false, false, false),
                        Command::LoadOriginal(r) => (Some(r), true, true, true),
                        Command::LoadHighQuality(r) => (Some(r), false, false, true),
                        Command::LoadFresh(r) => (Some(r), false, true, false),
                        Command::Prefetch(paths) => {
                            let generation = cache.lock().expect("cache").advance(false);
                            schedule_prefetch(&mut prefetch_tx, generation, paths, &cache, &policy);
                            continue;
                        }
                    };
                    if let Some(mut request) = request {
                        let generation = {
                            let mut cache = cache.lock().expect("cache");
                            if cache.superseded(request.id) {
                                continue;
                            }
                            cache.advance(fresh)
                        };
                        // Raise priority only while the user is waiting for
                        // this response. The separate prefetch worker stays normal.
                        #[cfg(windows)]
                        let priority = ForegroundDecodePriority::enter();
                        let (path, allowed) =
                            resolve_media_path(request.path, &policy, Some(request.id));
                        request.path = path;
                        #[cfg(any(test, target_os = "linux", target_os = "macos"))]
                        if cache.lock().expect("cache").superseded(request.id) {
                            continue;
                        }
                        if !allowed {
                            {
                                let mut cache = cache.lock().expect("cache");
                                if cache.generation == generation {
                                    cache.advance(true);
                                }
                            }
                            if results
                                .send(Ready {
                                    authorization: None,
                                    id: request.id,
                                    path: request.path,
                                    photo: Err(tr("the-item-is-locked-or-unavailable").into()),
                                })
                                .is_err()
                            {
                                break;
                            }
                            if let Ok(context) = worker_context.read()
                                && let Some(ctx) = context.as_ref()
                            {
                                ctx.request_repaint();
                            }
                            continue;
                        }
                        let before = {
                            let _span = crate::startup_profile::span_request(
                                "media_source_metadata",
                                request.id,
                            );
                            cache_stamp(&request.path).ok()
                        };
                        let cached = if fresh {
                            None
                        } else {
                            cache
                                .lock()
                                .expect("cache")
                                .entries
                                .iter()
                                .find(|c| {
                                    c.path == request.path
                                        && before.as_ref() == Some(&c.stamp)
                                        && (!high_quality || !c.photo.reduced_preview)
                                })
                                .map(|c| c.photo.clone())
                        };
                        if cached.is_some() {
                            crate::startup_profile::mark_request("cache_hit", request.id);
                        }
                        let photo = cached.map(Ok).unwrap_or_else(|| {
                            load(
                                &request.path,
                                request.id,
                                false,
                                original_mode,
                                high_quality,
                                &policy,
                            )
                            .map(Arc::new)
                            .map_err(|e| {
                                crate::support_log::record(
                                    crate::support_log::Level::Error,
                                    "Media",
                                    || {
                                        let reason =
                                            if let Some(io) = e.downcast_ref::<std::io::Error>() {
                                                format!("I/O ({})", io.kind())
                                            } else if let Some(image) =
                                                e.downcast_ref::<image::ImageError>()
                                            {
                                                match image {
                                                    image::ImageError::IoError(io) => {
                                                        format!("I/O ({})", io.kind())
                                                    }
                                                    image::ImageError::Decoding(_) => {
                                                        "decoding".to_owned()
                                                    }
                                                    image::ImageError::Unsupported(_) => {
                                                        "unsupported format".to_owned()
                                                    }
                                                    image::ImageError::Limits(_) => {
                                                        "image limits".to_owned()
                                                    }
                                                    _ => "image processing".to_owned(),
                                                }
                                            } else {
                                                "image processing".to_owned()
                                            };
                                        format!(
                                            "Photo load failed: {reason} (request {})",
                                            request.id
                                        )
                                    },
                                );
                                e.to_string()
                            })
                        });
                        let authorization =
                            crate::privacy::authorize_worker(&policy, &request.path);
                        if authorization.is_none() {
                            {
                                let mut cache = cache.lock().expect("cache");
                                if cache.superseded(request.id) {
                                    continue;
                                }
                                if cache.generation == generation {
                                    cache.advance(true);
                                }
                            }
                            if results
                                .send(Ready {
                                    authorization: None,
                                    id: request.id,
                                    path: request.path,
                                    photo: Err(tr("the-item-is-locked-or-unavailable").into()),
                                })
                                .is_err()
                            {
                                break;
                            }
                            if let Ok(context) = worker_context.read()
                                && let Some(ctx) = context.as_ref()
                            {
                                ctx.request_repaint();
                            }
                            continue;
                        }
                        if !original_mode
                            && let (Ok(p), Some(stamp)) = (&photo, before)
                            && cache_stamp(&request.path).ok().as_ref() == Some(&stamp)
                        {
                            let mut cache = cache.lock().expect("cache");
                            if cache.superseded(request.id) {
                                continue;
                            }
                            if cache.generation == generation {
                                cache.insert(
                                    Cached {
                                        path: request.path.clone(),
                                        stamp,
                                        photo: p.clone(),
                                    },
                                    true,
                                );
                            }
                        }
                        #[cfg(any(test, target_os = "linux", target_os = "macos"))]
                        if cache.lock().expect("cache").superseded(request.id) {
                            continue;
                        }
                        crate::startup_profile::mark_request(
                            "photo_ready_channel_send",
                            request.id,
                        );
                        let diagnostic_name_path =
                            crate::support_log::photo_names_enabled().then(|| request.path.clone());
                        if results
                            .send(Ready {
                                authorization,
                                id: request.id,
                                path: request.path,
                                photo,
                            })
                            .is_err()
                        {
                            break;
                        }
                        #[cfg(windows)]
                        drop(priority);
                        if let Ok(context) = worker_context.read()
                            && let Some(ctx) = context.as_ref()
                        {
                            ctx.request_repaint();
                        }
                        if let Some(path) = diagnostic_name_path {
                            crate::support_log::record_photo_name(&policy, &path, request.id);
                        }
                        schedule_prefetch(
                            &mut prefetch_tx,
                            generation,
                            request.prefetch,
                            &cache,
                            &policy,
                        );
                    }
                }
            })
            .expect("photo worker");
        tx
    }
    pub fn attach_context(&self, ctx: egui::Context) {
        if let Ok(mut context) = self.context.write() {
            *context = Some(ctx.clone());
        }
        // A result may have arrived before the context was attached.
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn selected_photo_priority_is_elevated_only_within_the_guard() {
        use super::ForegroundDecodePriority;
        use windows::Win32::System::Threading::{
            GetCurrentThread, GetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
            THREAD_PRIORITY_NORMAL,
        };

        std::thread::spawn(|| {
            let priority = || unsafe { GetThreadPriority(GetCurrentThread()) };
            assert_eq!(priority(), THREAD_PRIORITY_NORMAL.0);
            {
                let _guard = ForegroundDecodePriority::enter().expect("raise decoder priority");
                assert_eq!(priority(), THREAD_PRIORITY_ABOVE_NORMAL.0);
                assert!(ForegroundDecodePriority::enter().is_none());
            }
            assert_eq!(priority(), THREAD_PRIORITY_NORMAL.0);
        })
        .join()
        .unwrap();
    }
    use super::*;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    #[cfg(windows)]
    #[test]
    #[ignore = "requires a JPEG XL sample and the optional DLL next to the test executable"]
    fn optional_jpeg_xl_decodes_detail_and_thumbnail() {
        let path =
            PathBuf::from(std::env::var_os("ATOM_CODEC_JXL_SAMPLE").expect("JPEG XL sample"));
        let (detail, thumbnail) = verify_optional_codec(&path, true);
        println!("JPEG XL detail: {detail:?}; thumbnail: {thumbnail:?}");
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires the optional JPEG 2000 DLL next to the test executable"]
    fn optional_jpeg2000_decodes_detail_and_thumbnail() {
        let dir = tempfile::tempdir().unwrap();
        let fixtures: [(&str, &[u8]); 2] = [
            (
                "jp2",
                include_bytes!("../codecs/tests/fixtures/synthetic.jp2"),
            ),
            (
                "j2k",
                include_bytes!("../codecs/tests/fixtures/synthetic.j2k"),
            ),
        ];
        for (extension, fixture) in fixtures {
            let path = dir.path().join(format!("image.{extension}"));
            std::fs::write(&path, fixture).unwrap();
            let (detail, thumbnail) = verify_optional_codec(&path, true);
            assert_eq!(detail, [256, 160]);
            assert_eq!(thumbnail, [192, 120]);
            println!("{extension}: detail {detail:?}; thumbnail {thumbnail:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires the size-aware SVG DLL next to the test executable"]
    fn optional_svg_renders_viewbox_at_detail_and_thumbnail_size() {
        let dir = tempfile::tempdir().unwrap();
        let fixture = dir.path().join("viewbox.svg");
        std::fs::write(
            &fixture,
            br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 104 94">
                <circle cx="52" cy="47" r="44" fill="green"/>
            </svg>"#,
        )
        .unwrap();
        let path = std::env::var_os("ATOM_CODEC_SYNC_SVG")
            .map(PathBuf::from)
            .unwrap_or(fixture);
        let (detail, thumbnail) = verify_optional_codec(&path, false);
        assert_eq!(detail, [4096, 3703]);
        assert_eq!(thumbnail, [192, 174]);
        println!("SVG: detail {detail:?}; thumbnail {thumbnail:?}");
    }

    #[cfg(windows)]
    fn verify_optional_codec(path: &Path, decode_only: bool) -> ([u32; 2], [usize; 2]) {
        let policy = RwLock::new(crate::privacy::PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        });
        assert!(crate::files::is_image(path));
        let detail = load(path, 1, false, false, true, &policy).unwrap();
        let thumbnail =
            crate::thumbnails::comparison_thumbnail(path, 192, decode_only, &policy).unwrap();
        assert!(detail.original.iter().all(|side| *side > 0));
        assert!(thumbnail.size.iter().all(|side| (1..=192).contains(side)));
        assert!(
            detail
                .pixels
                .pixels
                .iter()
                .any(|pixel| pixel.r() != pixel.g())
        );
        assert!(thumbnail.pixels.iter().any(|pixel| pixel.r() != pixel.g()));
        (detail.original, thumbnail.size)
    }

    #[test]
    fn source_capabilities_distinguish_static_and_animated_formats() {
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("still.png");
        image::RgbaImage::from_pixel(2, 2, image::Rgba([1, 2, 3, 255]))
            .save(&png)
            .unwrap();
        assert_eq!(
            source_capabilities(
                &png,
                Some(image::ImageFormat::Png),
                crate::crop_edits::is_supported_static(&png).unwrap()
            ),
            (true, true)
        );
        let apng = dir.path().join("animated.png");
        let mut bytes = std::fs::read(&png).unwrap();
        bytes.splice(8..8, [0, 0, 0, 0, b'a', b'c', b'T', b'L', 0, 0, 0, 0]);
        std::fs::write(&apng, bytes).unwrap();
        assert_eq!(
            source_capabilities(
                &apng,
                Some(image::ImageFormat::Png),
                crate::crop_edits::is_supported_static(&apng).unwrap()
            ),
            (false, true)
        );
        assert_eq!(
            source_capabilities(&png, Some(image::ImageFormat::Gif), false),
            (false, false)
        );
        assert_eq!(
            source_capabilities(
                Path::new("photo.jpg"),
                Some(image::ImageFormat::Jpeg),
                false
            ),
            (true, true)
        );
        assert_eq!(
            source_capabilities(
                Path::new("photo.png"),
                Some(image::ImageFormat::Jpeg),
                false
            ),
            (true, false)
        );
        for extension in ["dng", "cr2", "nef"] {
            assert_eq!(
                source_capabilities(
                    Path::new(&format!("photo.{extension}")),
                    Some(image::ImageFormat::Tiff),
                    false,
                ),
                (false, false)
            );
        }
    }

    #[test]
    fn denied_decode_emits_terminal_reply() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("photo.jpg");
        std::fs::write(&path, b"fixture").unwrap();
        let policy = Arc::new(RwLock::new(crate::privacy::PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![temp.path().to_path_buf()],
            unlocked: false,
        }));
        let worker = Worker::start(policy);
        worker
            .tx
            .send(Command::Load(Request {
                id: 7,
                path,
                prefetch: vec![],
            }))
            .unwrap();
        let result = worker
            .rx
            .recv_timeout(Duration::from_secs(3))
            .expect("denied request must terminate");
        assert_eq!(result.id, 7);
        assert!(result.photo.is_err());
    }

    #[test]
    fn mount_dispatch_isolates_local_loads_and_skips_stale_queued_network_work() {
        let dir = tempfile::tempdir().unwrap();
        let local_path = dir.path().join("photo.png");
        image::RgbaImage::new(2, 2).save(&local_path).unwrap();
        let cache = Arc::new(Mutex::new(Cache::default()));
        let policy = Arc::new(RwLock::new(crate::privacy::snapshot(
            &Default::default(),
            false,
        )));
        let (results, rx) = mpsc::channel();
        let decoder = Worker::start_lane(
            "test-local",
            results,
            Arc::new(RwLock::new(None)),
            policy,
            cache.clone(),
        );
        // Hold the remote queue until the next local request has finished.
        let (network, blocked) = mpsc::channel();
        let caller = std::thread::current().id();
        let dispatch = dispatch_mounts(decoder.clone(), network, cache, move |path| {
            assert_ne!(std::thread::current().id(), caller);
            path.starts_with("/mnt/share")
        });
        dispatch
            .send(Command::LoadFresh(Request {
                id: 1,
                path: "/mnt/share/stalled.png".into(),
                prefetch: vec![],
            }))
            .unwrap();
        let stale = blocked.recv_timeout(Duration::from_secs(3)).unwrap();
        dispatch
            .send(Command::LoadHighQuality(Request {
                id: 2,
                path: local_path,
                prefetch: vec![],
            }))
            .unwrap();
        let ready = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(ready.id, 2);
        assert!(ready.photo.is_ok());
        decoder.send(stale).unwrap();
        drop(dispatch);
        drop(decoder);
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(3)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
    }

    #[test]
    fn prefetch_cannot_replace_a_queued_load() {
        let load = || {
            Command::Load(Request {
                id: 7,
                path: "photo".into(),
                prefetch: vec![],
            })
        };
        assert!(matches!(
            coalesce(load(), Command::Prefetch(vec![])),
            Command::Load(Request { id: 7, .. })
        ));
        assert!(matches!(
            coalesce(Command::Prefetch(vec![]), load()),
            Command::Load(Request { id: 7, .. })
        ));
        let req = |id| Request {
            id,
            path: "photo".into(),
            prefetch: vec![],
        };
        assert!(matches!(
            coalesce(Command::LoadOriginal(req(8)), Command::Prefetch(vec![])),
            Command::LoadOriginal(Request { id: 8, .. })
        ));
        assert!(matches!(
            coalesce(Command::LoadOriginal(req(8)), Command::LoadFresh(req(9))),
            Command::LoadFresh(Request { id: 9, .. })
        ));
        assert!(matches!(
            coalesce(Command::LoadFresh(req(9)), Command::LoadOriginal(req(10))),
            Command::LoadOriginal(Request { id: 10, .. })
        ));
    }

    #[test]
    fn prefetch_hints_are_bounded_and_deduplicated() {
        let paths = ["next", "next", "previous", "other"]
            .into_iter()
            .map(PathBuf::from)
            .collect();
        assert_eq!(
            bounded_prefetch_paths(paths),
            vec![PathBuf::from("next"), PathBuf::from("previous")]
        );
    }

    #[test]
    fn blocked_prefetch_does_not_block_foreground() {
        let dir = tempfile::tempdir().unwrap();
        let neighbor = dir.path().join("neighbor.png");
        let foreground = dir.path().join("foreground.png");
        let image = image::RgbaImage::from_pixel(2, 2, image::Rgba([1, 2, 3, 255]));
        image.save(&neighbor).unwrap();
        image.save(&foreground).unwrap();
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        *PREFETCH_TEST_HOOK
            .get_or_init(|| Mutex::new(None))
            .lock()
            .unwrap() = Some((neighbor.canonicalize().unwrap(), entered_tx, release_rx));
        let policy = Arc::new(RwLock::new(crate::privacy::PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        }));
        let worker = Worker::start(policy);
        worker.tx.send(Command::Prefetch(vec![neighbor])).unwrap();
        entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        worker
            .tx
            .send(Command::Load(Request {
                id: 42,
                path: foreground,
                prefetch: vec![],
            }))
            .unwrap();
        let ready = worker.rx.recv_timeout(Duration::from_secs(5));
        // Release even if the assertion fails, so the background thread never leaks.
        drop(release_tx);
        let ready = ready.expect("foreground blocked behind prefetch");
        assert_eq!(ready.id, 42);
        assert!(ready.photo.is_ok());
    }

    #[test]
    fn prefetch_retains_neighbors_and_respects_invalidation_and_privacy() {
        let dir = tempfile::tempdir().unwrap();
        let paths: Vec<_> = (0..4)
            .map(|i| {
                let path = dir.path().join(format!("{i}.png"));
                image::RgbaImage::from_pixel(2, 2, image::Rgba([i, 0, 0, 255]))
                    .save(&path)
                    .unwrap();
                path.canonicalize().unwrap()
            })
            .collect();
        let policy = RwLock::new(crate::privacy::PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        });
        let cache = Mutex::new(Cache::default());
        let stamp = cache_stamp(&paths[0]).unwrap();
        let photo = Arc::new(load(&paths[0], 1, false, false, false, &policy).unwrap());
        cache.lock().unwrap().insert(
            Cached {
                path: paths[0].clone(),
                stamp,
                photo,
            },
            true,
        );
        prefetch_one(paths[1].clone(), 0, &policy, &cache);
        prefetch_one(paths[2].clone(), 0, &policy, &cache);
        assert_eq!(cache.lock().unwrap().entries.len(), 3);
        prefetch_one(paths[3].clone(), 0, &policy, &cache);
        let c = cache.lock().unwrap();
        assert_eq!(c.entries.len(), 3);
        assert!(c.entries.iter().any(|entry| entry.path == paths[0]));
        assert!(c.entries.iter().any(|entry| entry.path == paths[3]));
        drop(c);
        cache.lock().unwrap().advance(true);
        prefetch_one(paths[1].clone(), 0, &policy, &cache);
        assert!(cache.lock().unwrap().entries.is_empty());
        *policy.write().unwrap() = crate::privacy::PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![dir.path().canonicalize().unwrap()],
            unlocked: false,
        };
        prefetch_one(paths[1].clone(), 1, &policy, &cache);
        assert!(cache.lock().unwrap().entries.is_empty());
    }

    #[test]
    fn sidecar_cache_and_original_mode_preserve_source_pixels() {
        use crate::crop::{Bounds, source_identity};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.png");
        let mut image = image::RgbaImage::new(4, 2);
        for (x, _, pixel) in image.enumerate_pixels_mut() {
            *pixel = if x < 2 {
                image::Rgba([255, 0, 0, 255])
            } else {
                image::Rgba([0, 0, 255, 255])
            };
        }
        image.save(&path).unwrap();
        let source_bytes = std::fs::read(&path).unwrap();
        let policy = Arc::new(RwLock::new(crate::privacy::PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        }));
        let id = source_identity(&path).unwrap();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let crop = Bounds {
            x: 2,
            y: 0,
            width: 2,
            height: 2,
        };
        crate::crop_edits::save(&path, &id, [4, 2], 1, crop, &policy, &cancel).unwrap();
        let worker = Worker::start(policy.clone());
        let req = |id| Request {
            id,
            path: path.clone(),
            prefetch: vec![],
        };
        worker.tx.send(Command::Load(req(1))).unwrap();
        let cropped = worker
            .rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .photo
            .unwrap();
        assert_eq!(
            (
                cropped.original,
                cropped.source_original,
                cropped.applied_crop,
                cropped.source_orientation
            ),
            ([2, 2], [4, 2], Some(crop), 1)
        );
        assert!(cropped.sidecar_present && cropped.sidecar_warning.is_none());
        assert!(cropped.pixels.pixels[0].b() > cropped.pixels.pixels[0].r());
        worker.tx.send(Command::Load(req(2))).unwrap();
        let cached = worker
            .rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .photo
            .unwrap();
        assert!(Arc::ptr_eq(&cropped, &cached));
        worker.tx.send(Command::LoadOriginal(req(3))).unwrap();
        let raw = worker
            .rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .photo
            .unwrap();
        assert_eq!(raw.original, [4, 2]);
        assert!(raw.applied_crop.is_none());
        assert!(raw.pixels.pixels[0].r() > raw.pixels.pixels[0].b());
        let new = Bounds {
            x: 0,
            y: 0,
            width: 1,
            height: 2,
        };
        crate::crop_edits::save(&path, &id, [4, 2], 1, new, &policy, &cancel).unwrap();
        worker.tx.send(Command::LoadFresh(req(4))).unwrap();
        let changed = worker
            .rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .photo
            .unwrap();
        assert_eq!(
            (changed.original, changed.applied_crop),
            ([1, 2], Some(new))
        );
        assert!(changed.pixels.pixels[0].r() > changed.pixels.pixels[0].b());
        assert_eq!(std::fs::read(&path).unwrap(), source_bytes);
    }
    #[cfg(windows)]
    #[test]
    #[ignore = "optional private large JPEG timing sample"]
    fn private_sample_preview_cpu_timing() {
        let path_text = std::fs::read_to_string(".local/jpeg-preview-sample-path.txt").unwrap();
        let path = std::path::PathBuf::from(path_text.trim_start_matches('\u{feff}').trim());
        let source_bytes = std::fs::metadata(&path).unwrap().len();
        let policy = RwLock::new(crate::privacy::PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        });
        let mut preview_ms = Vec::new();
        let mut full_ms = Vec::new();
        let mut source_dimensions = [0, 0];
        let mut preview_dimensions = [0, 0];
        let mut full_dimensions = [0, 0];
        let mut runs = Vec::new();
        for repetition in 0..3 {
            for high_quality in if repetition % 2 == 0 {
                [false, true]
            } else {
                [true, false]
            } {
                let photo = load(&path, repetition, false, false, high_quality, &policy)
                    .expect("sample load failed");
                assert_eq!(photo.reduced_preview, !high_quality);
                source_dimensions = photo.source_original;
                if high_quality {
                    full_ms.push(photo.elapsed_ms);
                    full_dimensions = photo.pixels.size;
                } else {
                    preview_ms.push(photo.elapsed_ms);
                    preview_dimensions = photo.pixels.size;
                }
                runs.push(serde_json::json!({
                    "repetition": repetition + 1,
                    "method": if high_quality { "full_resize" } else { "native_preview" },
                    "cpu_ready_ms": photo.elapsed_ms,
                }));
            }
        }
        preview_ms.sort_by(f64::total_cmp);
        full_ms.sort_by(f64::total_cmp);
        let report = serde_json::json!({
            "source_bytes": source_bytes,
            "source_dimensions": source_dimensions,
            "preview_dimensions": preview_dimensions,
            "full_dimensions": full_dimensions,
            "cache_state": "unknown, not flushed; alternating order",
            "timing": "CPU-side ready, excludes GPU upload and first paint",
            "runs": runs,
            "median_preview_ms": preview_ms[1],
            "median_full_ms": full_ms[1],
        });
        let serialized = serde_json::to_string_pretty(&report).unwrap();
        println!("{serialized}");
        if let Some(destination) = std::env::var_os("ATOMIMAGEVIEWER_JPEG_TIMING_REPORT") {
            std::fs::write(destination, serialized).expect("unable to write timing report");
        }
    }
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn native_preview_orientations_sidecar_and_high_quality_cache() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large.jpg");
        let mut image = image::RgbImage::new(8193, 32);
        for (x, y, p) in image.enumerate_pixels_mut() {
            *p = image::Rgb([
                if x < 4096 { 220 } else { 20 },
                if y < 16 { 220 } else { 20 },
                20,
            ]);
        }
        image.save(&path).unwrap();
        let base = std::fs::read(&path).unwrap();
        let policy = Arc::new(RwLock::new(crate::privacy::PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        }));
        for orientation in 1..=8u8 {
            let mut exif = [
                0xff, 0xe1, 0x00, 0x22, b'E', b'x', b'i', b'f', 0, 0, b'I', b'I', 0x2a, 0, 8, 0, 0,
                0, 1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            ];
            exif[28] = orientation;
            let mut bytes = base[..2].to_vec();
            bytes.extend(exif);
            bytes.extend(&base[2..]);
            std::fs::write(&path, bytes).unwrap();
            let preview = load(&path, 1, false, false, false, &policy).unwrap();
            let full = load(&path, 2, false, false, true, &policy).unwrap();
            assert!(preview.reduced_preview);
            assert!(!full.reduced_preview);
            assert_eq!(preview.source_orientation, orientation);
            assert_eq!(preview.original, full.original);
            assert!(preview.pixels.size[0].max(preview.pixels.size[1]) <= 4096);
            let a = &preview.pixels;
            let b = &full.pixels;
            for (px, py) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let ac = a.pixels[(if py == 0 { 0 } else { a.size[1] - 1 }) * a.size[0]
                    + if px == 0 { 0 } else { a.size[0] - 1 }];
                let bc = b.pixels[(if py == 0 { 0 } else { b.size[1] - 1 }) * b.size[0]
                    + if px == 0 { 0 } else { b.size[0] - 1 }];
                assert_eq!(
                    (ac.r() > 100, ac.g() > 100),
                    (bc.r() > 100, bc.g() > 100),
                    "orientation {orientation}"
                );
            }
        }
        let worker = Worker::start(policy.clone());
        let req = |id| Request {
            id,
            path: path.clone(),
            prefetch: vec![],
        };
        worker.tx.send(Command::Load(req(1))).unwrap();
        let first = worker
            .rx
            .recv_timeout(Duration::from_secs(30))
            .unwrap()
            .photo
            .unwrap();
        assert!(first.reduced_preview);
        worker.tx.send(Command::LoadHighQuality(req(2))).unwrap();
        let hq = worker
            .rx
            .recv_timeout(Duration::from_secs(30))
            .unwrap()
            .photo
            .unwrap();
        assert!(!hq.reduced_preview);
        worker.tx.send(Command::Load(req(3))).unwrap();
        let cached = worker
            .rx
            .recv_timeout(Duration::from_secs(30))
            .unwrap()
            .photo
            .unwrap();
        assert!(Arc::ptr_eq(&hq, &cached));
        std::fs::write(
            crate::crop_edits::sidecar_path(&path).unwrap(),
            b"malformed",
        )
        .unwrap();
        let with_sidecar = load(&path, 4, false, false, false, &policy).unwrap();
        assert!(!with_sidecar.reduced_preview);
        assert!(with_sidecar.sidecar_warning.is_some());
    }
    #[test]
    fn crop_coordinates_follow_exif_oriented_full_resolution() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("oriented.jpg");
        let mut image = image::RgbImage::new(8, 4);
        for (x, _, p) in image.enumerate_pixels_mut() {
            *p = if x < 4 {
                image::Rgb([250, 0, 0])
            } else {
                image::Rgb([0, 0, 250])
            };
        }
        image.save(&path).unwrap();
        let encoded = std::fs::read(&path).unwrap();
        let exif = [
            0xff, 0xe1, 0x00, 0x22, b'E', b'x', b'i', b'f', 0, 0, b'I', b'I', 0x2a, 0, 8, 0, 0, 0,
            1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0,
        ];
        let mut bytes = encoded[..2].to_vec();
        bytes.extend(exif);
        bytes.extend(&encoded[2..]);
        std::fs::write(&path, bytes).unwrap();
        let identity = crate::crop::source_identity(&path).unwrap();
        let policy = RwLock::new(crate::privacy::PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        });
        let bounds = crate::crop::Bounds {
            x: 0,
            y: 4,
            width: 4,
            height: 4,
        };
        crate::crop_edits::save(
            &path,
            &identity,
            [4, 8],
            6,
            bounds,
            &policy,
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        let photo = load(&path, 1, false, false, false, &policy).unwrap();
        assert_eq!(
            (
                photo.source_original,
                photo.source_orientation,
                photo.original,
                photo.applied_crop
            ),
            ([4, 8], 6, [4, 4], Some(bounds))
        );
        assert!(photo.pixels.pixels[0].b() > photo.pixels.pixels[0].r());
    }
    #[test]
    fn unsupported_edits_are_never_applied_and_original_mode_rejects_gif() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.gif");
        image::RgbaImage::from_pixel(4, 2, image::Rgba([4, 5, 6, 255]))
            .save(&path)
            .unwrap();
        let identity = crate::crop::source_identity(&path).unwrap();
        let edit = crate::crop_edits::Sidecar {
            app: "ATomImageViewer".into(),
            version: 1,
            source_identity: identity,
            original: [4, 2],
            orientation: 1,
            crop: crate::crop::Bounds {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            },
        };
        std::fs::write(
            crate::crop_edits::sidecar_path(&path).unwrap(),
            serde_json::to_vec(&edit).unwrap(),
        )
        .unwrap();
        let policy = RwLock::new(crate::privacy::PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        });
        let photo = load(&path, 1, false, false, false, &policy).unwrap();
        assert_eq!(photo.original, [4, 2]);
        assert!(photo.applied_crop.is_none());
        assert!(photo.sidecar_warning.is_some());
        assert!(load(&path, 2, false, true, true, &policy).is_err());
    }
    #[test]
    fn worker_buffers_before_context_and_reuses_prime_cache() {
        let dir = std::env::temp_dir().join(format!(
            "atom-media-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let private_dir = dir.join("private");
        std::fs::create_dir_all(&private_dir).unwrap();
        let path = private_dir.join("photo.png");
        image::RgbaImage::new(2, 2).save(&path).unwrap();
        let public = dir.join("public.png");
        image::RgbaImage::new(2, 2).save(&public).unwrap();
        let policy = Arc::new(RwLock::new(crate::privacy::PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![private_dir],
            unlocked: false,
        }));
        let worker = Worker::start(policy.clone());
        let request = |id| Request {
            id,
            path: path.clone(),
            prefetch: vec![],
        };
        worker.tx.send(Command::Load(request(0))).unwrap();
        let denied = worker.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(denied.id, 0);
        assert_eq!(denied.path, path.canonicalize().unwrap());
        assert!(
            denied.photo.is_err(),
            "a locked request must never return cached pixels"
        );
        assert!(
            worker.rx.recv_timeout(Duration::from_millis(100)).is_err(),
            "one terminal reply per request"
        );
        // A public request still works after the locked request.
        worker
            .tx
            .send(Command::Load(Request {
                id: 99,
                path: public,
                prefetch: vec![],
            }))
            .unwrap();
        assert_eq!(
            worker.rx.recv_timeout(Duration::from_secs(5)).unwrap().id,
            99
        );
        policy.write().unwrap().unlocked = true;
        worker.tx.send(Command::Load(request(1))).unwrap();
        let first = worker
            .rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .photo
            .unwrap();
        worker.attach_context(egui::Context::default());
        worker.tx.send(Command::Load(request(2))).unwrap();
        let second = worker
            .rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .photo
            .unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn local_photo_load_ignores_unavailable_saved_network_root_and_denies_junction() {
        let temp = tempfile::tempdir().unwrap();
        let private = temp.path().join("private");
        let link = temp.path().join("alias");
        let public = temp.path().join("public.png");
        std::fs::create_dir(&private).unwrap();
        for path in [private.join("hidden.png"), public.clone()] {
            image::RgbaImage::new(2, 2).save(path).unwrap();
        }
        let result = std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "$ErrorActionPreference='Stop'; New-Item -ItemType Junction -Path $env:ATOM_TEST_JUNCTION -Target $env:ATOM_TEST_JUNCTION_TARGET | Out-Null",
            ])
            .env("ATOM_TEST_JUNCTION", &link)
            .env("ATOM_TEST_JUNCTION_TARGET", &private)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        let config = crate::privacy::PrivacyConfig {
            protected_folders: vec![
                PathBuf::from(format!(
                    r"\\?\UNC\127.0.0.1\atom-missing-{:032x}",
                    rand::random::<u128>()
                )),
                crate::privacy::validate_directory(&private).unwrap(),
            ],
            ..Default::default()
        };
        let policy = Arc::new(RwLock::new(crate::privacy::snapshot(&config, false)));
        let worker = Worker::start(policy);
        for (id, path, allowed) in [
            (0, public, true),
            (1, link.join("hidden.png"), false),
            (2, private.join("hidden.png"), false),
        ] {
            worker
                .tx
                .send(Command::Load(Request {
                    id,
                    path,
                    prefetch: vec![],
                }))
                .unwrap();
            let reply = worker.rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(reply.id, id);
            assert_eq!(reply.photo.is_ok(), allowed);
            assert_eq!(reply.authorization.is_some(), allowed);
        }
        std::fs::remove_dir(&link).unwrap();
    }
}
