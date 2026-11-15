use super::*;
use std::{
    path::{Path, PathBuf},
    sync::{
        Condvar, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

const MAX_EDGE: usize = 768;

struct Job {
    generation: u64,
    path: PathBuf,
    pixels: Arc<egui::ColorImage>,
}
struct ResultImage {
    generation: u64,
    path: PathBuf,
    image: egui::ColorImage,
}
#[derive(Default)]
struct Shared {
    pending: Option<Job>,
    result: Option<ResultImage>,
    stopped: bool,
}
struct Worker {
    shared: Arc<(Mutex<Shared>, Condvar)>,
    generation: Arc<AtomicU64>,
}

#[derive(Default)]
pub(super) struct GlassCache {
    worker: Option<Worker>,
    generation: u64,
    requested: Option<(PathBuf, usize)>,
    last_request: Option<Instant>,
    texture: Option<egui::TextureHandle>,
    texture_path: Option<PathBuf>,
}

impl GlassCache {
    #[cfg(test)]
    pub(super) fn ready_for(&self, path: &Path) -> bool {
        self.texture.is_some() && self.texture_path.as_deref() == Some(path)
    }
    #[cfg(test)]
    pub(super) fn seed_test_texture(&mut self, texture: egui::TextureHandle, path: PathBuf) {
        self.texture = Some(texture);
        self.texture_path = Some(path);
    }
    pub(super) fn clear(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.requested = None;
        self.last_request = None;
        self.texture = None;
        self.texture_path = None;
        if let Some(worker) = &self.worker {
            worker.generation.store(self.generation, Ordering::Release);
            if let Ok(mut shared) = worker.shared.0.lock() {
                shared.pending = None;
                shared.result = None;
            }
        }
    }

    // Call only after the photo has actually been painted; caller rechecks privacy each frame.
    pub(super) fn update(
        &mut self,
        ctx: &egui::Context,
        path: Option<&Path>,
        pixels: Option<Arc<egui::ColorImage>>,
        enabled: bool,
    ) {
        let (Some(path), Some(pixels)) = (path.filter(|_| enabled), pixels.filter(|_| enabled))
        else {
            if self.requested.is_some() || self.texture.is_some() {
                self.clear();
            }
            return;
        };
        let identity = Arc::as_ptr(&pixels) as usize;
        let changed = self
            .requested
            .as_ref()
            .is_none_or(|(p, id)| p != path || *id != identity);
        let new_path = self.requested.as_ref().is_none_or(|(p, _)| p != path);
        // Animated images refresh at most once a second, without a backlog.
        let due = new_path
            || self
                .last_request
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(1));
        if changed && due {
            self.generation = self.generation.wrapping_add(1);
            if new_path {
                self.texture = None;
                self.texture_path = None;
            }
            self.requested = Some((path.to_path_buf(), identity));
            self.last_request = Some(Instant::now());
            let worker = self
                .worker
                .get_or_insert_with(|| Worker::start(ctx.clone()));
            worker.generation.store(self.generation, Ordering::Release);
            if let Ok(mut shared) = worker.shared.0.lock() {
                shared.pending = Some(Job {
                    generation: self.generation,
                    path: path.to_path_buf(),
                    pixels,
                });
                shared.result = None;
                worker.shared.1.notify_one();
            }
        }
        if let Some(worker) = &self.worker {
            let result = worker
                .shared
                .0
                .lock()
                .ok()
                .and_then(|mut shared| shared.result.take());
            if let Some(result) =
                result.filter(|r| r.generation == self.generation && r.path == path)
            {
                self.texture = Some(ctx.load_texture(
                    "panel-glass",
                    result.image,
                    egui::TextureOptions::LINEAR,
                ));
                self.texture_path = Some(result.path);
            }
        }
    }
}

impl Worker {
    fn start(ctx: egui::Context) -> Self {
        let shared = Arc::new((Mutex::new(Shared::default()), Condvar::new()));
        let generation = Arc::new(AtomicU64::new(0));
        let worker_shared = shared.clone();
        let worker_generation = generation.clone();
        std::thread::Builder::new()
            .name("panel-glass".into())
            .spawn(move || {
                loop {
                    let job = {
                        let (lock, wake) = &*worker_shared;
                        let Ok(mut state) = lock.lock() else {
                            return;
                        };
                        while state.pending.is_none() && !state.stopped {
                            let Ok(next) = wake.wait(state) else {
                                return;
                            };
                            state = next;
                        }
                        if state.stopped {
                            return;
                        }
                        state.pending.take().unwrap()
                    };
                    let Some(image) = blurred(&job.pixels, || {
                        worker_generation.load(Ordering::Acquire) != job.generation
                    }) else {
                        continue;
                    };
                    if worker_generation.load(Ordering::Acquire) != job.generation {
                        continue;
                    }
                    if let Ok(mut state) = worker_shared.0.lock()
                        && !state.stopped
                        && worker_generation.load(Ordering::Acquire) == job.generation
                    {
                        state.result = Some(ResultImage {
                            generation: job.generation,
                            path: job.path,
                            image,
                        });
                        ctx.request_repaint();
                    }
                }
            })
            .expect("start panel glass worker");
        Self { shared, generation }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut state) = self.shared.0.lock() {
            state.stopped = true;
            state.pending = None;
            state.result = None;
            self.shared.1.notify_one();
        }
    }
}

fn dimensions(width: usize, height: usize) -> (usize, usize) {
    let longest = width.max(height);
    if longest <= MAX_EDGE {
        (width, height)
    } else {
        (
            (width * MAX_EDGE / longest).max(1),
            (height * MAX_EDGE / longest).max(1),
        )
    }
}

fn blurred(source: &egui::ColorImage, cancelled: impl Fn() -> bool) -> Option<egui::ColorImage> {
    let [width, height] = source.size;
    if width == 0 || height == 0 || source.pixels.len() != width.checked_mul(height)? {
        return None;
    }
    let (w, h) = dimensions(width, height);
    let mut small = image::RgbaImage::new(w as u32, h as u32);
    // Work directly from the source into bounded storage. The channels remain
    // premultiplied throughout resampling and blur, including transparent pixels.
    for y in 0..h {
        if cancelled() {
            return None;
        }
        for x in 0..w {
            let color = source.pixels[(y * height / h) * width + x * width / w];
            small.put_pixel(x as u32, y as u32, image::Rgba(color.to_array()));
        }
    }
    if cancelled() {
        return None;
    }
    let small = image::imageops::blur(&small, 12.0);
    if cancelled() {
        return None;
    }
    let pixels = small
        .pixels()
        .map(|p| egui::Color32::from_rgba_premultiplied(p[0], p[1], p[2], p[3]))
        .collect();
    Some(egui::ColorImage {
        size: [w, h],
        source_size: egui::vec2(w as f32, h as f32),
        pixels,
    })
}

fn image_uv(image_rect: egui::Rect, clip: egui::Rect) -> egui::Rect {
    let coordinate = |p: egui::Pos2| {
        egui::pos2(
            (p.x - image_rect.left()) / image_rect.width(),
            (p.y - image_rect.top()) / image_rect.height(),
        )
    };
    egui::Rect::from_min_max(coordinate(clip.min), coordinate(clip.max))
}

impl Viewer {
    pub(super) fn panel_glass_background(&self, ui: &egui::Ui, rect: egui::Rect) {
        if self.config.glass_panels
            && let Some(texture) = self.backdrop.texture()
        {
            egui::Image::new((texture, rect.size()))
                .uv(image_uv(ui.ctx().content_rect(), rect))
                .corner_radius(14)
                .paint_at(ui, rect);
        } else {
            ui.painter()
                .rect_filled(rect, 14, crate::theme::surface(ui.ctx()));
        }
    }
    pub(super) fn glass_background(&self, ui: &egui::Ui, rect: egui::Rect) {
        self.glass_background_with_radius(ui, rect, 14);
    }
    pub(super) fn glass_background_with_radius(&self, ui: &egui::Ui, rect: egui::Rect, radius: u8) {
        let painter = ui.painter().with_clip_rect(rect);
        if self.config.glass_panels {
            if !self.gallery.expanded
                && self.gallery_reveal.is_none()
                && let (Some(texture), Some(path), Some(photo)) =
                    (&self.glass_cache.texture, &self.displayed_path, &self.photo)
                && self.path.as_ref() == Some(path)
                && self.allowed(path)
                && self.glass_cache.texture_path.as_ref() == Some(path)
                && self.photo_viewport.is_positive()
            {
                let image_rect = Self::photo_rect(
                    if self.crop_session.is_some() {
                        self.photo_viewport
                    } else {
                        self.geometry_viewport(self.photo_viewport, self.fit)
                    },
                    photo.original,
                    ui.ctx().pixels_per_point(),
                    self.fit,
                    self.zoom,
                    self.pan,
                );
                let canvas = if self.crop_session.is_some() {
                    ui.ctx().content_rect()
                } else {
                    self.photo_viewport
                };
                let clip = rect.intersect(canvas).intersect(image_rect);
                if clip.is_positive() {
                    egui::Image::from_texture(texture)
                        .uv(image_uv(image_rect, clip))
                        .corner_radius(radius)
                        .paint_at(ui, clip);
                }
            }
            painter.rect_filled(rect, radius, crate::theme::glass_tint(ui.ctx()));
        } else {
            painter.rect_filled(rect, radius, crate::theme::surface(ui.ctx()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn photo_texture_is_absent_from_gallery_header_but_present_in_photo_view() {
        let temp = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let config = crate::settings::Settings {
            glass_panels: true,
            fullscreen: true,
            ..Default::default()
        };
        let policy = Arc::new(RwLock::new(crate::privacy::snapshot(
            &config.privacy,
            false,
        )));
        let media = crate::media::Worker::start(policy.clone());
        let mut viewer = Viewer::new_in_context(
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
        let path = temp.path().join("synthetic.png");
        let pixels = Arc::new(egui::ColorImage::filled([8, 8], Color32::RED));
        let texture = ctx.load_texture(
            "test-header-photo",
            (*pixels).clone(),
            egui::TextureOptions::LINEAR,
        );
        let id = texture.id();
        viewer.glass_cache.seed_test_texture(texture, path.clone());
        viewer.path = Some(path.clone());
        viewer.displayed_path = Some(path);
        viewer.photo_viewport =
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        viewer.photo = Some(Arc::new(crate::media::Photo {
            pixels,
            reduced_preview: false,
            original: [800, 600],
            source_original: [800, 600],
            source_orientation: 1,
            source_identity: crate::crop::SourceIdentity {
                len: 0,
                modified_ns: None,
            },
            applied_crop: None,
            sidecar_warning: None,
            sidecar_present: false,
            metadata: Default::default(),
            elapsed_ms: 0.0,
        }));
        for (gallery, expected) in [(false, true), (true, false), (false, true)] {
            viewer.gallery.expanded = gallery;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(viewer.photo_viewport),
                    ..Default::default()
                },
                |ui| {
                    viewer.glass_background(
                        ui,
                        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(700.0, 48.0)),
                    );
                },
            );
            let jobs = ctx.tessellate(std::mem::take(&mut output.shapes), output.pixels_per_point);
            output.textures_delta.clear();
            let contains = jobs.iter().any(|job| matches!(&job.primitive, egui::epaint::Primitive::Mesh(mesh) if mesh.texture_id == id));
            assert_eq!(contains, expected, "gallery={gallery}");
        }
        viewer.fit_viewport =
            egui::Rect::from_min_max(egui::pos2(0.0, 100.0), egui::pos2(800.0, 500.0));
        let image_rect =
            Viewer::photo_rect(viewer.fit_viewport, [800, 600], 1.0, true, 1.0, Vec2::ZERO);
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(viewer.photo_viewport),
                ..Default::default()
            },
            |ui| viewer.glass_background(ui, image_rect),
        );
        let jobs = ctx.tessellate(std::mem::take(&mut output.shapes), output.pixels_per_point);
        output.textures_delta.clear();
        let mesh = jobs
            .iter()
            .find_map(|job| match &job.primitive {
                egui::epaint::Primitive::Mesh(mesh) if mesh.texture_id == id => Some(mesh),
                _ => None,
            })
            .expect("glass photo mesh");
        let min_u = mesh
            .vertices
            .iter()
            .map(|v| v.uv.x)
            .fold(f32::INFINITY, f32::min);
        let max_u = mesh
            .vertices
            .iter()
            .map(|v| v.uv.x)
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            min_u.abs() < 0.01 && (max_u - 1.0).abs() < 0.01,
            "glass UV must align to the fitted photo: {min_u}..{max_u}"
        );
    }
    #[test]
    fn app_ui_defers_glass_until_visible_opening_finishes_and_clears_on_hide() {
        let temp = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let config = crate::settings::Settings {
            glass_panels: true,
            auto_reveal_panels: false,
            ..Default::default()
        };
        let policy = Arc::new(RwLock::new(crate::privacy::snapshot(
            &config.privacy,
            false,
        )));
        let media = crate::media::Worker::start(policy.clone());
        let mut viewer = Viewer::new_in_context(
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
        let path = temp.path().join("synthetic.png");
        let pixels = Arc::new(egui::ColorImage::filled([8, 8], Color32::RED));
        viewer.texture = Some(ctx.load_texture(
            "photo-fixture",
            pixels.clone(),
            egui::TextureOptions::LINEAR,
        ));
        viewer.displayed_pixels = Some(pixels.clone());
        viewer.path = Some(path.clone());
        viewer.displayed_path = Some(path.clone());
        viewer.photo = Some(Arc::new(crate::media::Photo {
            pixels,
            reduced_preview: false,
            original: [8, 8],
            source_original: [8, 8],
            source_orientation: 1,
            source_identity: crate::crop::SourceIdentity {
                len: 0,
                modified_ns: None,
            },
            applied_crop: None,
            sidecar_warning: None,
            sidecar_present: false,
            metadata: Default::default(),
            elapsed_ms: 0.0,
        }));
        viewer.first_drawn = true;
        viewer.overlay = false;
        let mut frame = eframe::Frame::_new_kittest();
        let mut now = 0.0;
        let mut run = |viewer: &mut Viewer, frame: &mut eframe::Frame| {
            now += 0.05;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    time: Some(now),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    ..Default::default()
                },
                |ui| eframe::App::ui(viewer, ui, frame),
            );
            assert!(
                output.viewport_output.values().all(|viewport| {
                    viewport
                        .commands
                        .iter()
                        .all(|command| !matches!(command, egui::ViewportCommand::SetTheme(_)))
                }),
                "custom chrome must not request native caption repaint"
            );
            output.textures_delta.clear();
        };
        run(&mut viewer, &mut frame);
        assert!(
            viewer.glass_cache.worker.is_none(),
            "hidden overlay must not start blur"
        );
        assert!(!viewer.theme.system_worker_started());

        viewer.overlay = true;
        viewer.transition = Some(ImageTransition {
            elapsed: Duration::ZERO,
            queued_frame: u64::MAX,
            last_frame: None,
            last_visible_at: None,
            style: TransitionStyle::None,
            opening: true,
            direction: 1,
            previous: None,
        });
        run(&mut viewer, &mut frame);
        assert!(
            viewer.glass_cache.worker.is_none(),
            "opening must not start blur"
        );
        assert!(!viewer.theme.system_worker_started());

        viewer.finish_transition();
        run(&mut viewer, &mut frame);
        assert!(
            viewer.glass_cache.worker.is_some(),
            "visible overlay must start blur"
        );
        assert!(viewer.glass_cache.requested.is_some());
        assert!(viewer.theme.system_worker_started());
        let texture = ctx.load_texture(
            "private-glass-fixture",
            egui::ColorImage::filled([1, 1], Color32::RED),
            egui::TextureOptions::LINEAR,
        );
        viewer.glass_cache.seed_test_texture(texture, path);
        viewer.overlay = false;
        run(&mut viewer, &mut frame);
        assert!(
            viewer.controls_painting(),
            "blur must remain during the panel fade-out"
        );
        assert!(viewer.glass_cache.texture.is_some());
        for _ in 0..10 {
            run(&mut viewer, &mut frame);
        }
        assert!(!viewer.controls_painting());
        assert!(viewer.glass_cache.requested.is_none());
        assert!(viewer.glass_cache.texture.is_none());
    }

    #[test]
    fn cropped_uv_preserves_photo_mapping() {
        let photo = egui::Rect::from_min_max(egui::pos2(100.0, 50.0), egui::pos2(500.0, 250.0));
        let clip = egui::Rect::from_min_max(egui::pos2(200.0, 100.0), egui::pos2(400.0, 200.0));
        let uv = image_uv(photo, clip);
        assert_eq!(uv.min, egui::pos2(0.25, 0.25));
        assert_eq!(uv.max, egui::pos2(0.75, 0.75));
    }
    #[test]
    fn bounded_dimensions_preserve_aspect_and_nonzero() {
        assert_eq!(dimensions(8000, 4000), (768, 384));
        assert_eq!(dimensions(1, 10000), (1, 768));
        assert_eq!(dimensions(200, 100), (200, 100));
    }
    #[test]
    fn cleared_generation_cannot_upload_a_late_result() {
        let shared = Arc::new((Mutex::new(Shared::default()), Condvar::new()));
        let atomic_generation = Arc::new(AtomicU64::new(1));
        let path = PathBuf::from("private.jpg");
        let pixels = Arc::new(egui::ColorImage::filled([2, 2], egui::Color32::RED));
        let mut cache = GlassCache {
            worker: Some(Worker {
                shared: shared.clone(),
                generation: atomic_generation,
            }),
            generation: 1,
            requested: Some((path.clone(), Arc::as_ptr(&pixels) as usize)),
            ..Default::default()
        };
        cache.clear();
        assert_eq!(
            cache
                .worker
                .as_ref()
                .unwrap()
                .generation
                .load(Ordering::Acquire),
            2
        );
        // Model a result from the pre-lock generation arriving late, even though
        // the worker also checks the generation before publishing.
        shared.0.lock().unwrap().result = Some(ResultImage {
            generation: 1,
            path: path.clone(),
            image: (*pixels).clone(),
        });
        cache.requested = Some((path.clone(), Arc::as_ptr(&pixels) as usize));
        cache.update(&egui::Context::default(), Some(&path), Some(pixels), true);
        assert!(cache.texture.is_none());
        assert!(shared.0.lock().unwrap().result.is_none());
    }

    #[test]
    fn cancelled_work_returns_no_private_image() {
        let image = egui::ColorImage::filled([8, 8], egui::Color32::RED);
        assert!(blurred(&image, || true).is_none());
        assert_eq!(blurred(&image, || false).unwrap().size, [8, 8]);
    }
}
