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

const MAX_BATCH: usize = 128;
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
            state.batch = Some(Batch {
                generation,
                items: items
                    .into_iter()
                    .take(MAX_BATCH)
                    .map(|(p, s)| (p, s.clamp(1, MAX_SIZE)))
                    .collect(),
            });
            wake.notify_one();
        }
    }
    /// No filesystem access: discard a result if the policy changed since the worker checked it.
    pub fn poll(&mut self) -> Option<Ready> {
        loop {
            let ready = self.shared.0.lock().ok()?.results.pop_front()?;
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
            let image = load(&path, size, private_or_unknown)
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
            if s.results.len() >= MAX_BATCH {
                s.results.pop_front();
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
fn load(path: &Path, size: u32, private: bool) -> anyhow::Result<ColorImage> {
    #[cfg(windows)]
    if !private {
        if let Some(image) = shell::thumbnail(path, size) {
            return Ok(image);
        }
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
            let opaque = bgra.chunks_exact(4).all(|p| p[3] == 0);
            for p in bgra.chunks_exact_mut(4) {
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
