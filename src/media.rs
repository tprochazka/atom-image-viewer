//! Latest-request worker with a small CPU cache. Never waits for folder indexing.
use eframe::egui;
use image::{ImageDecoder, ImageReader};
use std::{
    path::PathBuf,
    sync::{Arc, RwLock, mpsc},
    time::Instant,
};

pub struct Photo {
    pub pixels: Arc<egui::ColorImage>,
    pub original: [u32; 2],
    pub metadata: crate::metadata::PhotoMetadata,
    pub elapsed_ms: f64,
}
pub struct Request {
    pub id: u64,
    pub path: PathBuf,
    pub prefetch: Vec<PathBuf>,
}
pub struct Ready {
    pub id: u64,
    pub path: PathBuf,
    pub photo: Result<Arc<Photo>, String>,
}
pub struct Worker {
    pub tx: mpsc::Sender<Request>,
    pub rx: mpsc::Receiver<Ready>,
}
fn load(path: &std::path::Path) -> anyhow::Result<Photo> {
    let time = Instant::now();
    let mut reader = ImageReader::open(path)?.with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(384 * 1024 * 1024);
    limits.max_image_width = Some(32768);
    limits.max_image_height = Some(32768);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut decoded = image::DynamicImage::from_decoder(decoder)?;
    decoded.apply_orientation(orientation);
    let original = [decoded.width(), decoded.height()];
    // Stay below guaranteed GPU limits; preserve aspect ratio for panoramas.
    if original[0] > 8192 || original[1] > 8192 {
        decoded = decoded.resize(8192, 8192, image::imageops::FilterType::Triangle);
    }
    let rgba = decoded.into_rgba8();
    let pixels = Arc::new(egui::ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        rgba.as_raw(),
    ));
    Ok(Photo {
        pixels,
        original,
        metadata: crate::metadata::read(path),
        elapsed_ms: time.elapsed().as_secs_f64() * 1000.0,
    })
}
impl Worker {
    pub fn new(ctx: egui::Context, policy: Arc<RwLock<crate::privacy::PrivacySnapshot>>) -> Self {
        let (tx, requests) = mpsc::channel::<Request>();
        let (results, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("photo-decoder".into())
            .spawn(move || {
                let mut cache: Vec<(PathBuf, Arc<Photo>)> = vec![];
                let mut pending = None;
                while let Some(mut request) = pending.take().or_else(|| requests.recv().ok()) {
                    while let Ok(new) = requests.try_recv() {
                        request = new;
                    }
                    if !policy.read().is_ok_and(|p| p.allows(&request.path)) {
                        cache.clear();
                        continue;
                    }
                    let cached = cache
                        .iter()
                        .find(|(p, _)| *p == request.path)
                        .map(|(_, i)| i.clone());
                    let photo = cached.map(Ok).unwrap_or_else(|| {
                        load(&request.path).map(Arc::new).map_err(|e| e.to_string())
                    });
                    if let Ok(ref p) = photo {
                        cache.retain(|(k, _)| *k != request.path);
                        cache.insert(0, (request.path.clone(), p.clone()));
                    }
                    while cache.len() > 3
                        || cache
                            .iter()
                            .map(|(_, p)| p.pixels.pixels.len() * 4)
                            .sum::<usize>()
                            > 192 * 1024 * 1024
                    {
                        if cache.len() <= 1 {
                            break;
                        }
                        cache.pop();
                    }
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
                    ctx.request_repaint();
                    for path in request.prefetch {
                        if let Ok(new) = requests.try_recv() {
                            pending = Some(new);
                            break;
                        }
                        if cache.iter().any(|(p, _)| *p == path) {
                            continue;
                        }
                        if !policy.read().is_ok_and(|p| p.allows(&path)) {
                            continue;
                        }
                        if let Ok(photo) = load(&path) {
                            cache.push((path, Arc::new(photo)));
                        }
                        while cache.len() > 3
                            || cache
                                .iter()
                                .map(|(_, p)| p.pixels.pixels.len() * 4)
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
        Self { tx, rx }
    }
}
