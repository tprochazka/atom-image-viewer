//! Latest-request worker with a small CPU cache. Never waits for folder indexing.
use eframe::egui;
use image::{ImageDecoder, ImageReader};
use std::{
    io::BufReader,
    path::{Path, PathBuf},
    sync::{Arc, RwLock, mpsc},
    time::Instant,
};

pub struct Photo {
    pub pixels: Arc<egui::ColorImage>,
    pub reduced_preview: bool,
    pub original: [u32; 2],
    pub source_original: [u32; 2],
    pub source_orientation: u8,
    pub source_identity: crate::crop::SourceIdentity,
    pub applied_crop: Option<crate::crop::Bounds>,
    pub sidecar_warning: Option<String>,
    pub sidecar_present: bool,
    pub metadata: crate::metadata::PhotoMetadata,
    pub elapsed_ms: f64,
}
pub struct Request {
    pub id: u64,
    pub path: PathBuf,
    pub prefetch: Vec<PathBuf>,
}
pub enum Command {
    Load(Request),
    LoadOriginal(Request),
    LoadHighQuality(Request),
    LoadFresh(Request),
    Prefetch(Vec<PathBuf>),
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
    pub id: u64,
    pub path: PathBuf,
    pub photo: Result<Arc<Photo>, String>,
}
pub struct Worker {
    pub tx: mpsc::Sender<Command>,
    pub rx: mpsc::Receiver<Ready>,
    context: Arc<RwLock<Option<egui::Context>>>,
}
fn load(
    path: &Path,
    id: u64,
    prefetch: bool,
    original_mode: bool,
    high_quality: bool,
    policy: &RwLock<crate::privacy::PrivacySnapshot>,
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
        anyhow::bail!("Ořez je dostupný pouze pro statický JPEG nebo PNG");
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
    let is_jpeg = reader.format() == Some(image::ImageFormat::Jpeg);
    let sidecar = crate::crop_edits::sidecar_path(path)?;
    let has_sidecar = match std::fs::symlink_metadata(&sidecar) {
        Ok(_) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => true,
    };
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(384 * 1024 * 1024);
    limits.max_image_width = Some(32768);
    limits.max_image_height = Some(32768);
    reader.limits(limits);
    let (decoder, orientation) = {
        let _s = span_request("decoder_create_orientation", id);
        let mut decoder = reader.into_decoder()?;
        let orientation = decoder.orientation()?;
        (decoder, orientation)
    };
    let dimensions = decoder.dimensions();
    let eligible = is_jpeg
        && !original_mode
        && !high_quality
        && !has_sidecar
        && dimensions.0 <= 32768
        && dimensions.1 <= 32768
        && (u64::from(dimensions.0) * u64::from(dimensions.1) >= 32_000_000
            || dimensions.0 > 8192
            || dimensions.1 > 8192);
    #[cfg(windows)]
    let preview = if eligible {
        let _s = span_request("jpeg_native_preview", id);
        crate::jpeg_native::decode(path, dimensions).ok()
    } else {
        None
    };
    #[cfg(not(windows))]
    let preview: Option<image::DynamicImage> = {
        let _ = eligible;
        None
    };
    let reduced_preview = preview.is_some();
    let mut decoded = {
        let _s = span_request("pixel_decode", id);
        match preview {
            Some(image) => image,
            None => image::DynamicImage::from_decoder(decoder)?,
        }
    };
    {
        let _s = span_request("orientation_apply", id);
        decoded.apply_orientation(orientation);
    }
    let source_original = if matches!(orientation.to_exif(), 5..=8) {
        [dimensions.1, dimensions.0]
    } else {
        [dimensions.0, dimensions.1]
    };
    let source_orientation = orientation.to_exif();
    let mut sidecar_warning = None;
    let sidecar_present = has_sidecar && crate::crop_edits::is_owned(path, policy).unwrap_or(false);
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
                    sidecar_warning = Some(format!("Úpravu ořezu nelze načíst: {error}"));
                    None
                }
            },
            Ok(false) => {
                sidecar_warning = Some("Úpravu lze použít pouze na statický JPEG nebo PNG".into());
                None
            }
            Err(error) => {
                sidecar_warning = Some(format!("Formát úpravy nelze ověřit: {error}"));
                None
            }
        }
    };
    if let Some(b) = applied_crop {
        decoded = decoded.crop_imm(b.x, b.y, b.width, b.height);
    }
    anyhow::ensure!(
        crate::crop::SourceIdentity::from_metadata(&opened_file.metadata()?) == source_identity,
        "Zdrojový obrázek se během načítání změnil"
    );
    let current = std::fs::symlink_metadata(path)?;
    anyhow::ensure!(
        current.is_file()
            && !current.file_type().is_symlink()
            && crate::crop::SourceIdentity::from_metadata(&current) == source_identity,
        "Zdrojový obrázek se během načítání změnil"
    );
    if reduced_preview {
        anyhow::ensure!(
            matches!(std::fs::symlink_metadata(&sidecar), Err(ref e) if e.kind() == std::io::ErrorKind::NotFound),
            "Úprava ořezu se během načítání změnila"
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
        source_identity,
        applied_crop,
        sidecar_warning,
        sidecar_present,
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
    let sidecar_path = crate::crop_edits::sidecar_path(path)?;
    let sidecar = match std::fs::symlink_metadata(sidecar_path) {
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
fn prefetch_one(
    path: PathBuf,
    policy: &RwLock<crate::privacy::PrivacySnapshot>,
    cache: &mut Vec<Cached>,
) {
    if !policy.read().is_ok_and(|p| p.allows(&path)) {
        return;
    }
    let stamp = cache_stamp(&path).ok();
    if stamp
        .as_ref()
        .is_some_and(|v| cache.iter().any(|c| c.path == path && c.stamp == *v))
    {
        return;
    }
    if let (Some(before), Ok(photo)) = (stamp, load(&path, u64::MAX, true, false, false, policy))
        && policy.read().is_ok_and(|p| p.allows(&path))
        && cache_stamp(&path).ok().as_ref() == Some(&before)
    {
        cache.retain(|c| c.path != path);
        cache.push(Cached {
            path,
            stamp: before,
            photo: Arc::new(photo),
        });
    }
}
impl Worker {
    pub fn new(ctx: egui::Context, policy: Arc<RwLock<crate::privacy::PrivacySnapshot>>) -> Self {
        let worker = Self::start(policy);
        worker.attach_context(ctx);
        worker
    }
    pub fn start(policy: Arc<RwLock<crate::privacy::PrivacySnapshot>>) -> Self {
        let (tx, requests) = mpsc::channel::<Command>();
        let (results, rx) = mpsc::channel();
        let context = Arc::new(RwLock::new(None::<egui::Context>));
        let worker_context = context.clone();
        std::thread::Builder::new()
            .name("photo-decoder".into())
            .spawn(move || {
                let mut cache: Vec<Cached> = vec![];
                let mut pending = None;
                while let Some(mut command) = pending.take().or_else(|| requests.recv().ok()) {
                    while let Ok(new) = requests.try_recv() {
                        // A prefetch hint must never replace an image load.
                        command = coalesce(command, new);
                    }
                    let (request, original_mode, fresh, high_quality) = match command {
                        Command::Load(r) => (Some(r), false, false, false),
                        Command::LoadOriginal(r) => (Some(r), true, true, true),
                        Command::LoadHighQuality(r) => (Some(r), false, false, true),
                        Command::LoadFresh(r) => (Some(r), false, true, false),
                        Command::Prefetch(paths) => {
                            for path in paths {
                                if let Ok(new) = requests.try_recv() {
                                    pending = Some(new);
                                    break;
                                }
                                prefetch_one(path, &policy, &mut cache);
                                while cache.len() > 3
                                    || cache
                                        .iter()
                                        .map(|c| c.photo.pixels.pixels.len() * 4)
                                        .sum::<usize>()
                                        > 192 * 1024 * 1024
                                {
                                    if cache.len() <= 1 {
                                        break;
                                    }
                                    cache.pop();
                                }
                            }
                            continue;
                        }
                    };
                    let prefetch = if let Some(mut request) = request {
                        let allowed = {
                            let _s = crate::startup_profile::span_request(
                                "requested_path_resolve_and_policy",
                                request.id,
                            );
                            request.path = request.path.canonicalize().unwrap_or(request.path);
                            policy.read().is_ok_and(|p| p.allows(&request.path))
                        };
                        if !allowed {
                            cache.clear();
                            continue;
                        }
                        let before = cache_stamp(&request.path).ok();
                        let cached = if fresh {
                            None
                        } else {
                            cache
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
                            .map_err(|e| e.to_string())
                        });
                        if !policy.read().is_ok_and(|p| p.allows(&request.path)) {
                            cache.clear();
                            continue;
                        }
                        if !original_mode
                            && let (Ok(p), Some(stamp)) = (&photo, before)
                            && cache_stamp(&request.path).ok().as_ref() == Some(&stamp)
                        {
                            cache.retain(|c| c.path != request.path);
                            cache.insert(
                                0,
                                Cached {
                                    path: request.path.clone(),
                                    stamp,
                                    photo: p.clone(),
                                },
                            );
                        }
                        while cache.len() > 3
                            || cache
                                .iter()
                                .map(|c| c.photo.pixels.pixels.len() * 4)
                                .sum::<usize>()
                                > 192 * 1024 * 1024
                        {
                            if cache.len() <= 1 {
                                break;
                            }
                            cache.pop();
                        }
                        crate::startup_profile::mark_request(
                            "photo_ready_channel_send",
                            request.id,
                        );
                        if results
                            .send(Ready {
                                id: request.id,
                                path: request.path,
                                photo,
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
                        request.prefetch
                    } else {
                        unreachable!()
                    };
                    for path in prefetch {
                        if let Ok(new) = requests.try_recv() {
                            pending = Some(new);
                            break;
                        }
                        prefetch_one(path, &policy, &mut cache);
                        while cache.len() > 3
                            || cache
                                .iter()
                                .map(|c| c.photo.pixels.pixels.len() * 4)
                                .sum::<usize>()
                                > 192 * 1024 * 1024
                        {
                            if cache.len() <= 1 {
                                break;
                            }
                            cache.pop();
                        }
                    }
                }
            })
            .expect("photo worker");
        Self { tx, rx, context }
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
    use super::*;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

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
    #[cfg(windows)]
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
        assert!(worker.rx.recv_timeout(Duration::from_millis(100)).is_err());
        // A public request establishes that the worker has passed the locked request.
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
}
