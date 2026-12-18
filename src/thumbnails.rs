//! Lazy, bounded thumbnail work. Filesystem and desktop thumbnail access stay on the worker.
use crate::privacy::PrivacySnapshot;
use eframe::egui::{self, ColorImage};
use image::ImageDecoder;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, RwLock},
    thread,
};

const MAX_BATCH: usize = crate::gallery::MAX_VISIBLE_THUMBNAILS;
// Each lane holds at most 64 MiB of pixel storage; the two queues are independent.
const MAX_READY: usize = 64;
const MAX_SIZE: u32 = 512;

pub struct Ready {
    pub generation: u64,
    pub path: PathBuf,
    pub size: u32,
    pub image: Result<Arc<ColorImage>, String>,
    policy: PrivacySnapshot,
}
struct Batch {
    generation: u64,
    epoch: u64,
    items: VecDeque<(PathBuf, u32)>,
}
impl Batch {
    fn new(generation: u64, epoch: u64, items: Vec<(PathBuf, u32)>) -> Self {
        Self {
            generation,
            epoch,
            items: items
                .into_iter()
                .take(MAX_BATCH)
                .map(|(path, size)| (path, size.clamp(1, MAX_SIZE)))
                .collect(),
        }
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn split(self, mut is_network: impl FnMut(&Path) -> bool) -> [Option<Self>; 2] {
        let (local, network): (VecDeque<_>, VecDeque<_>) = self
            .items
            .into_iter()
            .partition(|(path, _)| !is_network(path));
        [local, network].map(|items| {
            (!items.is_empty()).then_some(Self {
                generation: self.generation,
                epoch: self.epoch,
                items,
            })
        })
    }
}
#[derive(Default)]
struct State {
    batches: [Option<Batch>; 2],
    generation: u64,
    epoch: u64,
    results: [VecDeque<Ready>; 2],
    stopped: bool,
}
type DispatchLane = Arc<(Mutex<Option<Batch>>, Condvar)>;

pub struct Worker {
    shared: Arc<(Mutex<State>, Condvar)>,
    policy: Arc<RwLock<PrivacySnapshot>>,
    ctx: egui::Context,
    started: bool,
    dispatchers: std::collections::HashMap<usize, DispatchLane>,
    #[cfg(windows)]
    classify: Arc<dyn Fn(&Path) -> bool + Send + Sync>,
}
impl Worker {
    pub fn new(ctx: egui::Context, policy: Arc<RwLock<PrivacySnapshot>>) -> Self {
        Self {
            shared: Arc::new((Mutex::new(State::default()), Condvar::new())),
            policy,
            ctx,
            started: false,
            dispatchers: std::collections::HashMap::new(),
            #[cfg(windows)]
            classify: Arc::new(is_network_path),
        }
    }
    /// Replaces outstanding work. Supply visible items in priority order. Empty batch cancels.
    pub fn request(&mut self, generation: u64, items: Vec<(PathBuf, u32)>) {
        if !self.started && !items.is_empty() {
            self.started = true;
            let local_workers = thread::available_parallelism()
                .map_or(2, usize::from)
                .clamp(1, 4);
            for lane in (0..local_workers).map(|_| 0).chain(std::iter::once(1)) {
                let shared = self.shared.clone();
                let policy = self.policy.clone();
                let ctx = self.ctx.clone();
                thread::Builder::new()
                    .name(
                        if lane == 0 {
                            "thumbnail-local"
                        } else {
                            "thumbnail-network"
                        }
                        .into(),
                    )
                    .spawn(move || {
                        run_lane(shared, policy, ctx, lane, move |path, size, policy| {
                            load_inner(path, size, false, policy, lane == 0)
                        });
                    })
                    .expect("thumbnail worker creation failed");
            }
        }
        let mut groups: std::collections::HashMap<usize, Vec<(PathBuf, u32)>> =
            std::collections::HashMap::new();
        for (path, size) in items.into_iter().take(MAX_BATCH) {
            groups
                .entry(path_lane(&path))
                .or_default()
                .push((path, size));
        }
        let epoch = {
            let Ok(mut state) = self.shared.0.lock() else {
                return;
            };
            state.generation = generation;
            state.epoch = state.epoch.wrapping_add(1);
            state.results.iter_mut().for_each(VecDeque::clear);
            state.batches = [None, None];
            self.shared.1.notify_all();
            state.epoch
        };
        for (key, items) in groups {
            let shared = self.shared.clone();
            #[cfg(windows)]
            let classify = self.classify.clone();
            let dispatcher = self.dispatchers.entry(key).or_insert_with(|| {
                let lane: DispatchLane = Arc::new((Mutex::new(None), Condvar::new()));
                let worker_lane = lane.clone();
                thread::Builder::new()
                    .name("thumbnail-dispatch".into())
                    .spawn(move || {
                        loop {
                            let batch = {
                                let Ok(mut pending) = worker_lane.0.lock() else {
                                    return;
                                };
                                while pending.is_none() {
                                    let Ok(next) = worker_lane.1.wait(pending) else {
                                        return;
                                    };
                                    pending = next;
                                }
                                pending.take().unwrap()
                            };
                            if batch.generation == u64::MAX {
                                return;
                            }
                            let (generation, epoch) = (batch.generation, batch.epoch);
                            #[cfg(windows)]
                            let routed = {
                                let lane = usize::from(
                                    batch.items.front().is_some_and(|(path, _)| classify(path)),
                                );
                                let mut routed = [None, None];
                                routed[lane] = Some(batch);
                                routed
                            };
                            #[cfg(any(target_os = "linux", target_os = "macos"))]
                            let routed = {
                                let mut mounts = crate::network_mounts::Mounts::read();
                                batch.split(|path| mounts.is_network(path))
                            };
                            #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
                            let routed = [Some(batch), None];
                            let Ok(mut state) = shared.0.lock() else {
                                return;
                            };
                            if state.stopped {
                                return;
                            }
                            if state.generation != generation || state.epoch != epoch {
                                continue;
                            }
                            for (lane, batch) in routed.into_iter().enumerate() {
                                if let Some(batch) = batch {
                                    if let Some(existing) = state.batches[lane].as_mut() {
                                        existing.items.extend(batch.items);
                                    } else {
                                        state.batches[lane] = Some(batch);
                                    }
                                }
                            }
                            shared.1.notify_all();
                        }
                    })
                    .expect("thumbnail dispatcher creation failed");
                lane
            });
            if let Ok(mut pending) = dispatcher.0.lock() {
                *pending = Some(Batch::new(generation, epoch, items));
                dispatcher.1.notify_one();
            }
        }
    }
    /// No filesystem access: discard a result if the policy changed since the worker checked it.
    pub fn poll(&mut self) -> Option<Ready> {
        loop {
            let ready = {
                let mut state = self.shared.0.lock().ok()?;
                let ready = state.results[0]
                    .pop_front()
                    .or_else(|| state.results[1].pop_front())?;
                self.shared.1.notify_all();
                ready
            };
            let current = self.policy.read().ok()?;
            if crate::privacy::same_policy(&current, &ready.policy) {
                return Some(ready);
            }
        }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        if let Ok(mut s) = self.shared.0.lock() {
            s.stopped = true;
            self.shared.1.notify_all();
        }
        for dispatcher in self.dispatchers.values() {
            if let Ok(mut pending) = dispatcher.0.lock() {
                *pending = Some(Batch::new(u64::MAX, 0, vec![]));
                dispatcher.1.notify_one();
            }
        }
    }
}
fn run_lane<L>(
    shared: Arc<(Mutex<State>, Condvar)>,
    policy: Arc<RwLock<PrivacySnapshot>>,
    ctx: egui::Context,
    lane: usize,
    loader: L,
) where
    L: Fn(&Path, u32, &RwLock<PrivacySnapshot>) -> anyhow::Result<ColorImage>
        + Send
        + Sync
        + 'static,
{
    #[cfg(windows)]
    let _apartment = shell::Apartment::new();
    loop {
        let (generation, epoch, path, size) = {
            let Ok(mut s) = shared.0.lock() else { return };
            loop {
                if s.stopped {
                    return;
                }
                if let Some(batch) = s.batches[lane].as_mut() {
                    if let Some((path, size)) = batch.items.pop_front() {
                        break (batch.generation, batch.epoch, path, size);
                    }
                    s.batches[lane] = None;
                }
                let Ok(next) = shared.1.wait(s) else { return };
                s = next;
            }
        };
        let snapshot = match policy.read() {
            Ok(p) => p.clone(),
            Err(_) => continue,
        };
        if !snapshot.allows(&path) {
            continue;
        }
        // Authorization controls loading and publication independently of where
        // the thumbnail comes from. Even a cache hit must pass both checks.
        let image = loader(&path, size, &policy)
            .map(Arc::new)
            .map_err(|e| e.to_string());
        let current = match policy.read() {
            Ok(p) => p.clone(),
            Err(_) => continue,
        };
        if !crate::privacy::same_policy(&snapshot, &current) || !current.allows(&path) {
            continue;
        }
        let Ok(mut s) = shared.0.lock() else { return };
        if s.stopped || s.generation != generation || s.epoch != epoch {
            continue;
        }
        while s.results[lane].len() >= MAX_READY
            && !s.stopped
            && s.generation == generation
            && s.epoch == epoch
        {
            let Ok(next) = shared.1.wait(s) else { return };
            s = next;
        }
        if s.stopped || s.generation != generation || s.epoch != epoch {
            continue;
        }
        s.results[lane].push_back(Ready {
            generation,
            path,
            size,
            image,
            policy: current,
        });
        drop(s);
        ctx.request_repaint();
    }
}

/// A bounded lexical routing key only; workers still perform canonical privacy checks.
pub(crate) fn path_lane(path: &Path) -> usize {
    let text = path.as_os_str().to_string_lossy();
    let drive = text.strip_prefix(r"\\?\").unwrap_or(&text);
    let bytes = drive.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return usize::from(bytes[0].to_ascii_uppercase() - b'A');
    }
    if text.starts_with(r"\\") || text.starts_with("//") {
        26
    } else {
        27
    }
}

/// Classifies network locations without opening or probing the target filesystem.
/// Unknown Windows drive types are treated as network so they cannot stall local work.
#[cfg(windows)]
pub(crate) fn is_network_path(path: &Path) -> bool {
    let text = path.as_os_str().to_string_lossy();
    // Canonicalized local Windows paths commonly use the verbatim prefix;
    // verbatim UNC paths remain network paths.
    let drive_path = text.strip_prefix(r"\\?\").unwrap_or(&text);
    if drive_path
        .as_bytes()
        .get(..4)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"UNC\\"))
    {
        return true;
    }
    if drive_path == text && (text.starts_with("\\\\") || text.starts_with("//")) {
        return true;
    }
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    if drive_path.len() >= 2
        && drive_path.as_bytes()[1] == b':'
        && drive_path.as_bytes()[0].is_ascii_alphabetic()
    {
        let root = format!("{}:\\", &drive_path[..1]);
        let wide: Vec<u16> = root.encode_utf16().chain(Some(0)).collect();
        let kind = unsafe { GetDriveTypeW(windows::core::PCWSTR(wide.as_ptr())) };
        return !matches!(kind, 2 | 3 | 5 | 6); // removable, fixed, CD-ROM, RAM disk
    }
    true
}
#[cfg(test)]
pub(crate) static PROBE_CALLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
#[cfg(test)]
pub(crate) static PROBE_NANOS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
#[cfg(test)]
pub(crate) static PROBE_SHELL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
#[cfg(test)]
pub(crate) static PROBE_FALLBACK: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
#[cfg(test)]
struct ProbeTimer(std::time::Instant);
#[cfg(test)]
impl Drop for ProbeTimer {
    fn drop(&mut self) {
        PROBE_NANOS.fetch_add(
            self.0.elapsed().as_nanos().min(u64::MAX as u128) as u64,
            std::sync::atomic::Ordering::Relaxed,
        );
    }
}
fn load(
    path: &Path,
    size: u32,
    decode_only: bool,
    policy: &RwLock<PrivacySnapshot>,
) -> anyhow::Result<ColorImage> {
    load_inner(path, size, decode_only, policy, false)
}

fn load_inner(
    path: &Path,
    size: u32,
    decode_only: bool,
    policy: &RwLock<PrivacySnapshot>,
    _local_gallery: bool,
) -> anyhow::Result<ColorImage> {
    #[cfg(test)]
    let _timer = {
        PROBE_CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        ProbeTimer(std::time::Instant::now())
    };
    let has_sidecar = crate::crop_edits::has_sidecar(path)?;
    #[cfg(windows)]
    if !decode_only
        && !has_sidecar
        && let Some(image) = shell::thumbnail(path, size)
    {
        #[cfg(test)]
        PROBE_SHELL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        return Ok(image);
    }
    #[cfg(target_os = "linux")]
    if !decode_only
        && !has_sidecar
        && !crate::codec_plugins::prefers_plugin(path)
        && let Some(image) = linux_cache::load(path, size)
    {
        return Ok(thumbnail_pixels(image, size));
    }
    #[cfg(target_os = "macos")]
    if _local_gallery
        && !decode_only
        && !has_sidecar
        && let Some(image) = quick_look::thumbnail(path, size)
    {
        return Ok(thumbnail_pixels(image, size));
    }
    #[cfg(test)]
    PROBE_FALLBACK.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    let _ = decode_only;
    let mut reader = image::ImageReader::open(path)?.with_guessed_format()?;
    if crate::system_codecs::needs_fallback(path, reader.format()) {
        let file = reader.into_inner().into_inner();
        let (mut pixels, orientation) = crate::system_codecs::decode(&file, path, Some(size))?;
        pixels.apply_orientation(orientation);
        return Ok(thumbnail_pixels(pixels, size));
    }
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    if !has_sidecar && reader.format() == Some(image::ImageFormat::Jpeg) {
        use std::io::Seek;
        let mut bytes = reader.into_inner();
        if let Some(pixels) = crate::media::jpeg_preview::try_thumbnail(&mut bytes, size) {
            return Ok(thumbnail_pixels(pixels, size));
        }
        bytes.rewind()?;
        reader = image::ImageReader::with_format(bytes, image::ImageFormat::Jpeg);
    }
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(384 * 1024 * 1024);
    limits.max_image_width = Some(32768);
    limits.max_image_height = Some(32768);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut image = image::DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    if has_sidecar
        && let Ok(identity) = crate::crop::source_identity(path)
        && let Ok(Some(b)) = crate::crop_edits::load(
            path,
            &identity,
            [image.width(), image.height()],
            orientation.to_exif(),
            policy,
        )
    {
        image = image.crop_imm(b.x, b.y, b.width, b.height);
    }
    Ok(thumbnail_pixels(image, size))
}

fn thumbnail_pixels(image: image::DynamicImage, size: u32) -> ColorImage {
    let rgba = image.thumbnail(size, size).into_rgba8();
    ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        rgba.as_raw(),
    )
}
/// Load a comparison thumbnail on a standalone worker with its own COM apartment.
pub(crate) fn comparison_thumbnail(
    path: &Path,
    size: u32,
    decode_only: bool,
    policy: &RwLock<PrivacySnapshot>,
) -> anyhow::Result<ColorImage> {
    #[cfg(windows)]
    let _apartment = shell::Apartment::new();
    load(path, size, decode_only, policy)
}
#[cfg(target_os = "linux")]
mod linux_cache;
#[cfg(target_os = "macos")]
mod quick_look;
#[cfg(windows)]
mod shell {
    use super::*;
    use std::mem::size_of;
    use windows::{
        Win32::{
            Foundation::SIZE,
            Graphics::Gdi::{
                self, BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, HBITMAP,
                HGDIOBJ,
            },
            System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            UI::Shell::{
                IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_INCACHEONLY,
                SIIGBF_THUMBNAILONLY,
            },
        },
        core::PCWSTR,
    };
    pub struct Apartment(bool);
    impl Apartment {
        pub fn new() -> Self {
            Self(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() })
        }
    }
    impl Drop for Apartment {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() }
            }
        }
    }
    struct Bitmap(HBITMAP);
    impl Drop for Bitmap {
        fn drop(&mut self) {
            unsafe {
                let _ = Gdi::DeleteObject(HGDIOBJ(self.0.0));
            }
        }
    }
    struct Dc(Gdi::HDC);
    impl Drop for Dc {
        fn drop(&mut self) {
            unsafe {
                Gdi::ReleaseDC(None, self.0);
            }
        }
    }
    pub fn thumbnail(path: &Path, size: u32) -> Option<ColorImage> {
        let prefer_plugin = crate::codec_plugins::prefers_plugin(path);
        if prefer_plugin && !crate::codec_plugins::is_jpeg_xr(path) {
            return None;
        }
        let wide = crate::path_display::shell_path(path)?;
        unsafe {
            let factory: IShellItemImageFactory =
                SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?;
            let dimensions = SIZE {
                cx: size as i32,
                cy: size as i32,
            };
            let cached = factory.GetImage(dimensions, SIIGBF_THUMBNAILONLY | SIIGBF_INCACHEONLY);
            // Reuse a ready JPEG XR thumbnail. On a miss, let the installed plugin
            // produce it so its HDR conversion matches the detail view.
            let bitmap = if prefer_plugin {
                cached
            } else {
                cached.or_else(|_| factory.GetImage(dimensions, SIIGBF_THUMBNAILONLY))
            }
            .ok()?;
            let bitmap = Bitmap(bitmap);
            let mut info = BITMAP::default();
            if Gdi::GetObjectW(
                HGDIOBJ(bitmap.0.0),
                size_of::<BITMAP>() as i32,
                Some((&mut info as *mut BITMAP).cast()),
            ) == 0
            {
                return None;
            }
            let w = info.bmWidth;
            let h = info.bmHeight.abs();
            if w <= 0 || h <= 0 || w > MAX_SIZE as i32 || h > MAX_SIZE as i32 {
                return None;
            }
            let mut dib = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let dc = Dc(Gdi::GetDC(None));
            if dc.0.0.is_null() {
                return None;
            }
            let mut bgra = vec![0u8; w as usize * h as usize * 4];
            if Gdi::GetDIBits(
                dc.0,
                bitmap.0,
                0,
                h as u32,
                Some(bgra.as_mut_ptr().cast()),
                &mut dib,
                DIB_RGB_COLORS,
            ) != h
            {
                return None;
            }
            let opaque = bgra.as_chunks::<4>().0.iter().all(|p| p[3] == 0);
            for p in bgra.as_chunks_mut::<4>().0 {
                p.swap(0, 2);
                if opaque {
                    p[3] = 255;
                }
            }
            Some(ColorImage::from_rgba_premultiplied(
                [w as usize, h as usize],
                &bgra,
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgb, Rgba};

    #[test]
    fn lazy_start_batch_limit_and_stale_policy_filter() {
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        }));
        let mut worker = Worker::new(egui::Context::default(), policy.clone());
        assert!(!worker.started);
        worker.request(1, vec![]);
        assert!(!worker.started);
        // Inspect a bounded pending batch without starting a background thread.
        let items = (0..MAX_BATCH + 1)
            .map(|n| (PathBuf::from(n.to_string()), 999))
            .collect::<Vec<_>>();
        let batch = Batch::new(2, 0, items);
        assert_eq!(batch.items.len(), MAX_BATCH);
        assert!(batch.items.iter().all(|(_, size)| *size == 512));
        let old = policy.read().unwrap().clone();
        worker.shared.0.lock().unwrap().results[0].push_back(Ready {
            generation: 1,
            path: "private.jpg".into(),
            size: 1,
            image: Ok(Arc::new(ColorImage::from_rgba_unmultiplied(
                [1, 1],
                &[1, 2, 3, 255],
            ))),
            policy: old,
        });
        policy.write().unwrap().unlocked = true;
        assert!(worker.poll().is_none());
        worker.shared.0.lock().unwrap().results[0].push_back(Ready {
            generation: 1,
            path: "old.jpg".into(),
            size: 1,
            image: Err("old".into()),
            policy: policy.read().unwrap().clone(),
        });
        worker.request(2, vec![]);
        assert!(worker.poll().is_none());
        assert_eq!(worker.shared.0.lock().unwrap().generation, 2);
    }

    #[test]
    fn locking_discards_an_in_flight_thumbnail_and_skips_remaining_protected_items() {
        use std::{sync::mpsc, time::Duration};

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("protected");
        std::fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let first = root.join("first.jpg");
        let second = root.join("second.jpg");
        let public = dir.path().join("public.jpg");
        for path in [&first, &second, &public] {
            std::fs::write(path, []).unwrap();
        }

        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 1,
            folders: vec![root],
            unlocked: true,
        }));
        let mut worker = Worker::new(egui::Context::default(), policy.clone());
        let shared = worker.shared.clone();
        shared.0.lock().unwrap().batches[0] = Some(Batch::new(
            0,
            0,
            vec![(first.clone(), 32), (second, 32), (public.clone(), 32)],
        ));
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let release_rx = Mutex::new(Some(release_rx));
        let lane = thread::spawn({
            let policy = policy.clone();
            move || {
                run_lane(
                    shared,
                    policy,
                    egui::Context::default(),
                    0,
                    move |path, _, _| {
                        entered_tx.send(path.to_path_buf()).unwrap();
                        if let Some(release) = release_rx.lock().unwrap().take() {
                            release.recv_timeout(Duration::from_secs(5)).unwrap();
                        }
                        Ok(ColorImage::from_rgba_unmultiplied([1, 1], &[1, 2, 3, 255]))
                    },
                );
            }
        });
        assert_eq!(
            entered_rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            first
        );
        {
            let mut snapshot = policy.write().unwrap();
            snapshot.epoch += 1;
            snapshot.unlocked = false;
        }
        release_tx.send(()).unwrap();
        assert_eq!(
            entered_rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            public
        );
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let ready = loop {
            if let Some(ready) = worker.poll() {
                break ready;
            }
            assert!(std::time::Instant::now() < deadline);
            thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(ready.path, public);
        assert!(ready.image.is_ok());
        assert!(worker.poll().is_none());
        drop(worker);
        lane.join().unwrap();
    }

    #[test]
    fn sidecar_uses_oriented_crop_instead_of_shell_thumbnail() {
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
        let policy = RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        });
        let identity = crate::crop::source_identity(&path).unwrap();
        let crop = crate::crop::Bounds {
            x: 2,
            y: 0,
            width: 2,
            height: 2,
        };
        crate::crop_edits::save(
            &path,
            &identity,
            [4, 2],
            1,
            crop,
            &policy,
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        let thumb = load(&path, 40, false, &policy).unwrap();
        assert_eq!(thumb.size[0], thumb.size[1]);
        assert!(thumb.pixels[0].b() > thumb.pixels[0].r());
    }
    #[test]
    fn fallback_decode_applies_exif_orientation_and_rejects_excessive_width() {
        let dir = tempfile::tempdir().unwrap();
        let jpeg = dir.path().join("oriented.jpg");
        ImageBuffer::from_pixel(80, 40, Rgb([220u8, 30, 10]))
            .save(&jpeg)
            .unwrap();
        let encoded = std::fs::read(&jpeg).unwrap();
        // APP1 Exif, TIFF little endian, orientation 6 = rotate 90 degrees clockwise.
        let exif = [
            0xff, 0xe1, 0x00, 0x22, b'E', b'x', b'i', b'f', 0, 0, b'I', b'I', 0x2a, 0, 8, 0, 0, 0,
            1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0,
        ];
        let mut with_exif = encoded[..2].to_vec();
        with_exif.extend_from_slice(&exif);
        with_exif.extend_from_slice(&encoded[2..]);
        std::fs::write(&jpeg, with_exif).unwrap();
        let thumb = load(
            &jpeg,
            40,
            true,
            &RwLock::new(PrivacySnapshot {
                canonical_locations: Default::default(),
                epoch: 0,
                folders: vec![],
                unlocked: false,
            }),
        )
        .unwrap();
        assert_eq!(thumb.size, [20, 40]);
        assert!(thumb.pixels[0].r() > thumb.pixels[0].g());
        let png = dir.path().join("too-wide.png");
        ImageBuffer::from_pixel(32769, 1, Rgba([4u8, 8, 12, 255]))
            .save(&png)
            .unwrap();
        assert!(
            load(
                &png,
                64,
                true,
                &RwLock::new(PrivacySnapshot {
                    canonical_locations: Default::default(),
                    epoch: 0,
                    folders: vec![],
                    unlocked: false
                })
            )
            .is_err()
        );
    }

    #[cfg(windows)]
    #[test]
    fn verbatim_local_drive_is_not_classified_as_unc() {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path().canonicalize().unwrap();
        assert!(!is_network_path(&local));
        assert!(is_network_path(Path::new(r"\\?\UNC\fake\share\photo.jpg")));
        assert!(is_network_path(Path::new(r"\\fake\share\photo.jpg")));
    }

    #[cfg(windows)]
    #[test]
    fn blocked_drive_classification_does_not_block_request_or_local_work() {
        use std::{
            sync::mpsc,
            time::{Duration, Instant},
        };
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path().join("local.png");
        image::RgbImage::new(2, 2).save(&local).unwrap();
        let local_drive = path_lane(&local);
        let blocked_drive = if local_drive == 25 { "Y" } else { "Z" };
        let blocked = PathBuf::from(format!("{blocked_drive}:\\offline.png"));
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let release_rx = Mutex::new(release_rx);
        let mut worker = Worker::new(
            egui::Context::default(),
            Arc::new(RwLock::new(PrivacySnapshot {
                canonical_locations: Default::default(),
                epoch: 0,
                folders: vec![],
                unlocked: true,
            })),
        );
        worker.classify = Arc::new(move |path| {
            if path_lane(path) != local_drive {
                entered_tx.send(()).unwrap();
                release_rx.lock().unwrap().recv().unwrap();
                true
            } else {
                false
            }
        });
        let start = Instant::now();
        worker.request(1, vec![(blocked, 8), (local.clone(), 8)]);
        assert!(start.elapsed() < Duration::from_secs(1));
        entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(ready) = worker.poll() {
                assert_eq!(ready.path, local);
                assert!(ready.image.is_ok());
                break;
            }
            assert!(
                Instant::now() < deadline,
                "local work waited for classification"
            );
            thread::sleep(Duration::from_millis(5));
        }
        release_tx.send(()).unwrap();
    }

    #[test]
    fn local_workers_share_priority_queue_without_duplicate_loads() {
        use std::{sync::mpsc, time::Duration};
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: true,
        }));
        let shared = Arc::new((Mutex::new(State::default()), Condvar::new()));
        {
            let mut state = shared.0.lock().unwrap();
            state.generation = 1;
            state.batches[0] = Some(Batch::new(
                1,
                0,
                vec![
                    ("first".into(), 8),
                    ("second".into(), 8),
                    ("third".into(), 8),
                ],
            ));
        }
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let release_rx = Arc::new(Mutex::new(release_rx));
        let mut workers = Vec::new();
        for _ in 0..2 {
            let shared = shared.clone();
            let policy = policy.clone();
            let entered_tx = entered_tx.clone();
            let release_rx = release_rx.clone();
            workers.push(thread::spawn(move || {
                run_lane(
                    shared,
                    policy,
                    egui::Context::default(),
                    0,
                    move |path, _, _| {
                        entered_tx.send(path.to_path_buf()).unwrap();
                        release_rx.lock().unwrap().recv().unwrap();
                        Ok(ColorImage::from_rgba_unmultiplied([1, 1], &[1, 2, 3, 255]))
                    },
                )
            }));
        }
        let first = entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let second = entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_ne!(first, second);
        assert!([first, second].contains(&PathBuf::from("first")));
        release_tx.send(()).unwrap();
        let third = entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(third, PathBuf::from("third"));
        release_tx.send(()).unwrap();
        release_tx.send(()).unwrap();
        {
            let mut state = shared.0.lock().unwrap();
            state.stopped = true;
            shared.1.notify_all();
        }
        for worker in workers {
            worker.join().unwrap();
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires an isolated FUSE mount that blocks a file lookup"]
    fn native_stalled_mount_does_not_delay_local_thumbnail() {
        use std::time::{Duration, Instant};

        let mount = PathBuf::from(std::env::var_os("ATOMVIEWER_FUSE_MOUNT").unwrap());
        let entered = PathBuf::from(std::env::var_os("ATOMVIEWER_FUSE_ENTERED").unwrap());
        let alias = mount.with_file_name("alias");
        std::os::unix::fs::symlink(&mount, &alias).unwrap();
        let remote = alias.join("slow.jpg");
        assert!(!entered.exists());
        assert!(crate::network_mounts::Mounts::read().is_network(&remote));
        assert!(
            !entered.exists(),
            "classifying a volume accessed a remote file"
        );

        let temp = tempfile::tempdir().unwrap();
        let local = temp.path().canonicalize().unwrap().join("local.png");
        image::RgbImage::new(4, 4).save(&local).unwrap();
        let mut worker = Worker::new(
            egui::Context::default(),
            Arc::new(RwLock::new(PrivacySnapshot {
                canonical_locations: Default::default(),
                epoch: 0,
                folders: vec![],
                unlocked: true,
            })),
        );
        worker.request(1, vec![(remote, 16), (local.clone(), 16)]);

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut local_ready = false;
        while Instant::now() < deadline {
            if let Some(ready) = worker.poll() {
                assert_eq!(ready.path, local);
                assert!(ready.image.is_ok());
                local_ready = true;
            }
            if local_ready && entered.exists() {
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("local result or blocked remote request missing");
    }

    #[test]
    fn blocked_network_lane_does_not_delay_local_thumbnail() {
        use std::{
            sync::mpsc,
            time::{Duration, Instant},
        };

        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: true,
        }));
        let shared = Arc::new((Mutex::new(State::default()), Condvar::new()));
        {
            let mut state = shared.0.lock().unwrap();
            state.generation = 1;
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            {
                state.batches = Batch::new(
                    1,
                    0,
                    vec![
                        ("nas://fake/share/image.png".into(), 8),
                        ("local-fake.png".into(), 8),
                    ],
                )
                .split(|path| path.to_string_lossy().starts_with("nas://"));
            }
            #[cfg(not(any(target_os = "linux", target_os = "macos")))]
            {
                state.batches = [
                    Some(Batch::new(1, 0, vec![("local-fake.png".into(), 8)])),
                    Some(Batch::new(
                        1,
                        0,
                        vec![("nas://fake/share/image.png".into(), 8)],
                    )),
                ];
            }
        }

        let (network_entered_tx, network_entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let release_rx = Arc::new(Mutex::new(release_rx));
        let loaded = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
        type TestLoader = dyn Fn(&Path, u32, &RwLock<PrivacySnapshot>) -> anyhow::Result<ColorImage>
            + Send
            + Sync;
        let loader: Arc<TestLoader> = Arc::new({
            let release_rx = release_rx.clone();
            let loaded = loaded.clone();
            let network_entered_tx = network_entered_tx.clone();
            move |path: &Path, _size: u32, _policy: &RwLock<PrivacySnapshot>| {
                loaded.lock().unwrap().push(path.to_path_buf());
                if path.to_string_lossy().starts_with("nas://") {
                    network_entered_tx.send(()).unwrap();
                    release_rx.lock().unwrap().recv().unwrap();
                }
                Ok(ColorImage::from_rgba_unmultiplied(
                    [1, 1],
                    &[10, 20, 30, 255],
                ))
            }
        });
        let local = {
            let shared = shared.clone();
            let policy = policy.clone();
            let ctx = egui::Context::default();
            let loader = loader.clone();
            thread::spawn(move || run_lane(shared, policy, ctx, 0, move |p, s, l| loader(p, s, l)))
        };
        let network = {
            let shared = shared.clone();
            let policy = policy.clone();
            let ctx = egui::Context::default();
            thread::spawn(move || run_lane(shared, policy, ctx, 1, move |p, s, l| loader(p, s, l)))
        };

        network_entered_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("fake network loader did not block");
        let deadline = Instant::now() + Duration::from_secs(2);
        let result = loop {
            if let Some(result) = shared.0.lock().unwrap().results[0].pop_front() {
                break result;
            }
            assert!(Instant::now() < deadline, "local lane waited for fake NAS");
            thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(result.path, PathBuf::from("local-fake.png"));
        assert!(result.image.is_ok());
        let loaded = loaded.lock().unwrap();
        assert_eq!(loaded.len(), 2);
        assert!(loaded.contains(&PathBuf::from("local-fake.png")));
        assert!(loaded.contains(&PathBuf::from("nas://fake/share/image.png")));
        drop(loaded);

        release_tx.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while shared.0.lock().unwrap().results[1].is_empty() {
            assert!(
                Instant::now() < deadline,
                "fake network lane did not finish after release"
            );
            thread::sleep(Duration::from_millis(5));
        }
        {
            let mut state = shared.0.lock().unwrap();
            state.stopped = true;
            shared.1.notify_all();
        }
        local.join().unwrap();
        network.join().unwrap();
    }
    #[test]
    fn empty_replacement_cancels_blocked_network_batch_at_same_generation() {
        use std::{sync::mpsc, time::Duration};

        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: true,
        }));
        let mut worker = Worker::new(egui::Context::default(), policy.clone());
        worker.started = true; // The test supplies its own lane workers and fake loader.
        let shared = worker.shared.clone();
        {
            let mut state = shared.0.lock().unwrap();
            state.generation = 7;
            state.epoch = 1;
            state.batches = [
                Some(Batch::new(7, 1, vec![("local".into(), 8)])),
                Some(Batch::new(
                    7,
                    1,
                    vec![("network-first".into(), 8), ("network-next".into(), 8)],
                )),
            ];
        }
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (loaded_tx, loaded_rx) = mpsc::channel();
        let release_rx = Arc::new(Mutex::new(release_rx));
        let mut threads = Vec::new();
        for lane in 0..2 {
            let shared = shared.clone();
            let policy = policy.clone();
            let entered_tx = entered_tx.clone();
            let loaded_tx = loaded_tx.clone();
            let release_rx = release_rx.clone();
            threads.push(thread::spawn(move || {
                run_lane(
                    shared,
                    policy,
                    egui::Context::default(),
                    lane,
                    move |path, _, _| {
                        loaded_tx.send(path.to_path_buf()).unwrap();
                        if path == Path::new("network-first") {
                            entered_tx.send(()).unwrap();
                            release_rx.lock().unwrap().recv().unwrap();
                        }
                        Ok(ColorImage::from_rgba_unmultiplied([1, 1], &[1, 2, 3, 255]))
                    },
                );
            }));
        }
        entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let first = loaded_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let second = loaded_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(
            [first, second].contains(&PathBuf::from("local")),
            "local lane was blocked"
        );
        worker.request(7, vec![]);
        release_tx.send(()).unwrap();
        // Give the worker an opportunity to publish or continue obsolete work before shutdown.
        assert!(
            loaded_rx.recv_timeout(Duration::from_millis(300)).is_err(),
            "obsolete network work continued"
        );
        assert!(
            shared
                .0
                .lock()
                .unwrap()
                .results
                .iter()
                .all(VecDeque::is_empty)
        );
        drop(worker);
        for thread in threads {
            thread.join().unwrap();
        }
    }

    #[test]
    fn full_queue_backpressure_unblocks_for_cancel_and_drop() {
        use std::time::{Duration, Instant};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("thumb.png");
        ImageBuffer::from_pixel(8, 4, Rgba([20u8, 50, 80, 255]))
            .save(&path)
            .unwrap();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![dir.path().to_path_buf()],
            unlocked: true,
        }));
        let mut worker = Worker::new(egui::Context::default(), policy);
        let shared = worker.shared.clone();
        worker.request(1, (0..(MAX_READY + 5)).map(|_| (path.clone(), 8)).collect());
        let deadline = Instant::now() + Duration::from_secs(20);
        while shared.0.lock().unwrap().results[0].len() < MAX_READY {
            assert!(Instant::now() < deadline, "worker did not fill queue");
            std::thread::sleep(Duration::from_millis(5));
        }
        worker.request(2, vec![(path.clone(), 8)]);
        let result = loop {
            if let Some(result) = worker.poll() {
                break result;
            }
            assert!(
                Instant::now() < deadline,
                "worker did not resume after cancellation"
            );
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(result.generation, 2);
        assert!(result.image.is_ok());
        worker.request(3, (0..(MAX_READY + 5)).map(|_| (path.clone(), 8)).collect());
        while shared.0.lock().unwrap().results[0].len() < MAX_READY {
            assert!(Instant::now() < deadline, "worker did not fill queue again");
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(worker);
        while Arc::strong_count(&shared) != 1 {
            assert!(Instant::now() < deadline, "worker did not exit after drop");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
