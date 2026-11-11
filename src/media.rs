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
pub enum Command {
    Load(Request),
    Prefetch(Vec<PathBuf>),
}
fn coalesce(current: Command, next: Command) -> Command {
    match (current, next) {
        (_, load @ Command::Load(_)) => load,
        (load @ Command::Load(_), Command::Prefetch(_)) => load,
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
fn load(path: &std::path::Path, id: u64, prefetch: bool) -> anyhow::Result<Photo> {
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
    let mut reader = {
        let _s = span_request("reader_open_guess", id);
        ImageReader::open(path)?.with_guessed_format()?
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
    let mut decoded = {
        let _s = span_request("pixel_decode", id);
        image::DynamicImage::from_decoder(decoder)?
    };
    {
        let _s = span_request("orientation_apply", id);
        decoded.apply_orientation(orientation);
    }
    let original = [decoded.width(), decoded.height()];
    // Stay below guaranteed GPU limits; preserve aspect ratio for panoramas.
    if original[0] > 8192 || original[1] > 8192 {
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
        original,
        metadata,
        elapsed_ms: time.elapsed().as_secs_f64() * 1000.0,
    })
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
                let mut cache: Vec<(PathBuf, Arc<Photo>)> = vec![];
                let mut pending = None;
                while let Some(mut command) = pending.take().or_else(|| requests.recv().ok()) {
                    while let Ok(new) = requests.try_recv() {
                        // A prefetch hint must never replace an image load.
                        command = coalesce(command, new);
                    }
                    let prefetch = if let Command::Load(mut request) = command {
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
                        let cached = cache
                            .iter()
                            .find(|(p, _)| *p == request.path)
                            .map(|(_, i)| i.clone());
                        if cached.is_some() {
                            crate::startup_profile::mark_request("cache_hit", request.id);
                        }
                        let photo = cached.map(Ok).unwrap_or_else(|| {
                            load(&request.path, request.id, false)
                                .map(Arc::new)
                                .map_err(|e| e.to_string())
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
                    } else if let Command::Prefetch(paths) = command {
                        paths
                    } else {
                        unreachable!()
                    };
                    for path in prefetch {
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
                        if let Ok(photo) = load(&path, u64::MAX, true) {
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
