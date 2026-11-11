//! Lazy, bounded thumbnail work. Filesystem and Shell access stay on the worker.
use crate::privacy::PrivacySnapshot;
use eframe::egui::{self, ColorImage};
use image::ImageDecoder;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, RwLock},
    thread,
};

const MAX_BATCH: usize = 512;
// Each result is at most 512 × 512 × 4 bytes, so pixel storage is at most 64 MiB.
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
    items: Vec<(PathBuf, u32)>,
}
impl Batch {
    fn new(generation: u64, items: Vec<(PathBuf, u32)>) -> Self {
        Self {
            generation,
            items: items
                .into_iter()
                .take(MAX_BATCH)
                .map(|(path, size)| (path, size.clamp(1, MAX_SIZE)))
                .collect(),
        }
    }
}
#[derive(Default)]
struct State {
    batch: Option<Batch>,
    generation: u64,
    results: VecDeque<Ready>,
    stopped: bool,
}
pub struct Worker {
    shared: Arc<(Mutex<State>, Condvar)>,
    policy: Arc<RwLock<PrivacySnapshot>>,
    ctx: egui::Context,
    started: bool,
}
impl Worker {
    pub fn new(ctx: egui::Context, policy: Arc<RwLock<PrivacySnapshot>>) -> Self {
        Self {
            shared: Arc::new((Mutex::new(State::default()), Condvar::new())),
            policy,
            ctx,
            started: false,
        }
    }
    /// Replaces outstanding work. Supply visible items in priority order. Empty batch cancels.
    pub fn request(&mut self, generation: u64, items: Vec<(PathBuf, u32)>) {
        if !self.started && !items.is_empty() {
            self.started = true;
            let shared = self.shared.clone();
            let policy = self.policy.clone();
            let ctx = self.ctx.clone();
            thread::Builder::new()
                .name("thumbnail-worker".into())
                .spawn(move || run(shared, policy, ctx))
                .expect("thumbnail worker creation failed");
        }
        let (lock, wake) = &*self.shared;
        if let Ok(mut state) = lock.lock() {
            state.generation = generation;
            state.results.clear();
            state.batch = Some(Batch::new(generation, items));
            wake.notify_one();
        }
    }
    /// No filesystem access: discard a result if the policy changed since the worker checked it.
    pub fn poll(&mut self) -> Option<Ready> {
        loop {
            let ready = {
                let mut state = self.shared.0.lock().ok()?;
                let ready = state.results.pop_front()?;
                self.shared.1.notify_one();
                ready
            };
            let current = self.policy.read().ok()?;
            if current.unlocked == ready.policy.unlocked && current.folders == ready.policy.folders
            {
                return Some(ready);
            }
        }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        if let Ok(mut s) = self.shared.0.lock() {
            s.stopped = true;
            self.shared.1.notify_one();
        }
    }
}
fn run(
    shared: Arc<(Mutex<State>, Condvar)>,
    policy: Arc<RwLock<PrivacySnapshot>>,
    ctx: egui::Context,
) {
    #[cfg(windows)]
    let _apartment = shell::Apartment::new();
    loop {
        let batch = {
            let Ok(mut s) = shared.0.lock() else { return };
            while s.batch.is_none() && !s.stopped {
                let Ok(next) = shared.1.wait(s) else { return };
                s = next;
            }
            if s.stopped {
                return;
            }
            s.batch.take().unwrap()
        };
        for (path, size) in batch.items {
            if shared.0.lock().map_or(true, |s| {
                s.stopped || s.generation != batch.generation || s.batch.is_some()
            }) {
                break;
            }
            let snapshot = match policy.read() {
                Ok(p) => p.clone(),
                Err(_) => continue,
            };
            if !snapshot.allows(&path) {
                continue;
            }
            // Even unlocked private items never go through Shell, which can persist its cache.
            let mut locked = snapshot.clone();
            locked.unlocked = false;
            let private_or_unknown = !locked.allows(&path);
            let image = load(&path, size, private_or_unknown, &policy)
                .map(Arc::new)
                .map_err(|e| e.to_string());
            let current = match policy.read() {
                Ok(p) => p.clone(),
                Err(_) => continue,
            };
            if current.unlocked != snapshot.unlocked
                || current.folders != snapshot.folders
                || !current.allows(&path)
            {
                continue;
            }
            let Ok(mut s) = shared.0.lock() else { return };
            if s.stopped || s.generation != batch.generation || s.batch.is_some() {
                break;
            }
            while s.results.len() >= MAX_READY
                && !s.stopped
                && s.generation == batch.generation
                && s.batch.is_none()
            {
                let Ok(next) = shared.1.wait(s) else { return };
                s = next;
            }
            if s.stopped || s.generation != batch.generation || s.batch.is_some() {
                break;
            }
            s.results.push_back(Ready {
                generation: batch.generation,
                path,
                size,
                image,
                policy: current,
            });
            drop(s);
            ctx.request_repaint();
        }
    }
}
fn load(
    path: &Path,
    size: u32,
    private: bool,
    policy: &RwLock<PrivacySnapshot>,
) -> anyhow::Result<ColorImage> {
    let sidecar = crate::crop_edits::sidecar_path(path)?;
    let has_sidecar = match std::fs::symlink_metadata(&sidecar) {
        Ok(_) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => true,
    };
    #[cfg(windows)]
    if !private
        && !has_sidecar
        && let Some(image) = shell::thumbnail(path, size)
    {
        return Ok(image);
    }
    #[cfg(not(windows))]
    let _ = private;
    let mut reader = image::ImageReader::open(path)?.with_guessed_format()?;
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
    let rgba = image.thumbnail(size, size).into_rgba8();
    Ok(ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        rgba.as_raw(),
    ))
}
#[cfg(windows)]
mod shell {
    use super::*;
    use std::{mem::size_of, os::windows::ffi::OsStrExt};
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
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        unsafe {
            let factory: IShellItemImageFactory =
                SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?;
            let dimensions = SIZE {
                cx: size as i32,
                cy: size as i32,
            };
            let bitmap = factory
                .GetImage(dimensions, SIIGBF_THUMBNAILONLY | SIIGBF_INCACHEONLY)
                .or_else(|_| factory.GetImage(dimensions, SIIGBF_THUMBNAILONLY))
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
            folders: vec![],
            unlocked: false,
        }));
        let mut worker = Worker::new(egui::Context::default(), policy.clone());
        assert!(!worker.started);
        worker.request(1, vec![]);
        assert!(!worker.started);
        // Inspect a bounded pending batch without starting a background thread.
        let items = (0..600)
            .map(|n| (PathBuf::from(n.to_string()), 999))
            .collect::<Vec<_>>();
        let batch = Batch::new(2, items);
        assert_eq!(batch.items.len(), MAX_BATCH);
        assert!(batch.items.iter().all(|(_, size)| *size == 512));
        let old = policy.read().unwrap().clone();
        worker.shared.0.lock().unwrap().results.push_back(Ready {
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
        worker.shared.0.lock().unwrap().results.push_back(Ready {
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
    fn private_decode_applies_exif_orientation_and_rejects_excessive_width() {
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
                    folders: vec![],
                    unlocked: false
                })
            )
            .is_err()
        );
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
            folders: vec![dir.path().to_path_buf()],
            unlocked: true,
        }));
        let mut worker = Worker::new(egui::Context::default(), policy);
        let shared = worker.shared.clone();
        worker.request(1, (0..(MAX_READY + 5)).map(|_| (path.clone(), 8)).collect());
        let deadline = Instant::now() + Duration::from_secs(20);
        while shared.0.lock().unwrap().results.len() < MAX_READY {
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
        while shared.0.lock().unwrap().results.len() < MAX_READY {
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
