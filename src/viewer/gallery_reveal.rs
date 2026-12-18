use super::*;

pub(super) struct GalleryReveal {
    path: PathBuf,
    snapshot: crate::gallery::RevealSnapshot,
    clock: ImageTransition,
    ready: bool,
    policy: (u64, bool, Vec<PathBuf>),
}

fn eased(value: f32) -> f32 {
    let t = value.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn morph_rect(from: egui::Rect, to: egui::Rect, progress: f32) -> egui::Rect {
    let t = progress.clamp(0.0, 1.0);
    let t = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    egui::Rect::from_min_max(from.min.lerp(to.min, t), from.max.lerp(to.max, t))
}

impl GalleryReveal {
    #[cfg(test)]
    pub(super) fn test_set_elapsed(&mut self, elapsed: Duration) {
        self.clock.elapsed = elapsed;
        self.clock.queued_frame = u64::MAX;
    }
    fn progress(&self, duration: u32) -> f32 {
        if self.ready {
            motion::elapsed_progress(self.clock.elapsed(), u64::from(duration.clamp(180, 500)))
        } else {
            0.0
        }
    }
}

impl Viewer {
    pub(super) fn prepare_gallery_reveal(
        &self,
        item: &crate::gallery::Item,
    ) -> Option<GalleryReveal> {
        if self.config.reduce_motion || !self.config.animate_opening {
            return None;
        }
        let snapshot = self.gallery.capture_reveal(&self.ctx, item)?;
        let policy = self
            .policy
            .read()
            .ok()
            .map(|p| (p.epoch, p.unlocked, p.folders.clone()))?;
        Some(GalleryReveal {
            path: item.path.clone(),
            snapshot,
            ready: false,
            policy,
            clock: ImageTransition {
                elapsed: Duration::ZERO,
                queued_frame: self.ctx.cumulative_frame_nr(),
                last_frame: None,
                last_visible_at: None,
                style: TransitionStyle::None,
                opening: true,
                direction: 1,
                previous: None,
            },
        })
    }

    pub(super) fn tick_gallery_reveal(&mut self, frame: u64, now: Instant, visible: bool) {
        let Some(reveal) = &self.gallery_reveal else {
            return;
        };
        let cancelled = self.config.reduce_motion
            || self.gallery.expanded
            || self.path.as_ref().is_some_and(|p| p != &reveal.path)
            || self.ctx.content_rect().size() != reveal.snapshot.viewport.size()
            || !self.policy.read().is_ok_and(|p| {
                (p.epoch, p.unlocked, &p.folders)
                    == (reveal.policy.0, reveal.policy.1, &reveal.policy.2)
            })
            || !self.busy
                && !self.photo_in_flight
                && self.displayed_path.as_ref() != Some(&reveal.path);
        if cancelled {
            self.gallery_reveal = None;
            return;
        }
        let reveal = self.gallery_reveal.as_mut().unwrap();
        if !reveal.ready
            && self.displayed_path.as_ref() == Some(&reveal.path)
            && self.texture.is_some()
        {
            reveal.ready = true;
            reveal.clock.queued_frame = frame;
            self.transition = None;
        }
        if reveal.ready {
            reveal.clock.advance(frame, now, visible);
        }
        if reveal.progress(self.config.transition_ms) >= 1.0 {
            self.gallery_reveal = None;
        } else if reveal.ready {
            self.ctx.request_repaint_after(Duration::from_millis(16));
        }
    }

    pub(super) fn gallery_detail_alpha(&self) -> f32 {
        self.gallery_reveal.as_ref().map_or(1.0, |r| {
            eased((r.progress(self.config.transition_ms) - 0.30) / 0.70)
        })
    }

    pub(super) fn paint_gallery_reveal(&self, ui: &egui::Ui, viewport: egui::Rect) -> Option<bool> {
        let reveal = self.gallery_reveal.as_ref()?;
        if !self.policy.read().is_ok_and(|p| {
            (p.epoch, p.unlocked, &p.folders)
                == (reveal.policy.0, reveal.policy.1, &reveal.policy.2)
        }) {
            return Some(false);
        }
        let progress = reveal.progress(self.config.transition_ms);
        let scene_alpha = 1.0 - eased(progress / 0.70);
        if scene_alpha > 0.0 {
            for clipped in &reveal.snapshot.shapes {
                let mut painter = ui.painter().with_clip_rect(clipped.clip_rect);
                painter.multiply_opacity(scene_alpha);
                let mut shape = clipped.shape.clone();
                shape.transform(clipped.transform_after_tessellation);
                painter.add(shape);
            }
        }
        let ready_photo = self
            .displayed_path
            .as_ref()
            .filter(|p| *p == &reveal.path)
            .and(self.photo.as_ref())
            .zip(self.texture.as_ref());
        let target = ready_photo.map_or(reveal.snapshot.origin, |(photo, _)| {
            Self::photo_rect(
                self.geometry_viewport(viewport, self.fit),
                photo.original,
                ui.ctx().pixels_per_point(),
                self.fit,
                self.zoom,
                self.pan,
            )
        });
        let rect = morph_rect(reveal.snapshot.origin, target, progress);
        let clip = morph_rect(reveal.snapshot.clip, viewport, progress).intersect(viewport);
        let painter = ui.painter().with_clip_rect(clip);
        let corner = 10.0 * (1.0 - eased(progress));
        let mix = if ready_photo.is_some() {
            eased((progress - 0.15) / 0.70)
        } else {
            0.0
        };
        let (_, thumb_uv) =
            crate::gallery::thumbnail_geometry(rect, reveal.snapshot.thumbnail.size_vec2(), true);
        // The thumbnail remains opaque beneath the uploaded full image. Blending
        // premultiplied layers against black would otherwise dim the shared image.
        painter.add(
            egui::epaint::RectShape::filled(rect, corner, Color32::WHITE)
                .with_texture(reveal.snapshot.thumbnail.id(), thumb_uv),
        );
        if let Some((_, texture)) = ready_photo {
            let (_, uv) = crate::gallery::thumbnail_geometry(rect, texture.size_vec2(), true);
            painter.add(
                egui::epaint::RectShape::filled(
                    rect,
                    corner,
                    Color32::from_white_alpha((mix * 255.0).round() as u8),
                )
                .with_texture(texture.id(), uv),
            );
        }
        if !reveal.ready
            && let Some(started) = self.loading_started
        {
            crate::loading_indicator::paint(
                ui,
                rect.intersect(clip).center(),
                started.elapsed(),
                crate::loading_indicator::Style::Compact,
            );
        }
        Some(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Harness {
        _temp: tempfile::TempDir,
        app: Viewer,
        _library: std::sync::mpsc::Receiver<(u64, Command)>,
        _media: std::sync::mpsc::Receiver<media::Command>,
        item: crate::gallery::Item,
    }
    fn photo(size: [usize; 2], color: Color32) -> Arc<media::Photo> {
        Arc::new(media::Photo {
            pixels: Arc::new(egui::ColorImage::filled(size, color)),
            reduced_preview: false,
            original: [size[0] as u32 * 100, size[1] as u32 * 100],
            source_original: [size[0] as u32 * 100, size[1] as u32 * 100],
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
    fn fixture() -> Harness {
        let temp = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let settings = Settings {
            reduce_motion: false,
            transition_ms: 400,
            animate_opening: true,
            ..Default::default()
        };
        let policy = Arc::new(RwLock::new(privacy::PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: true,
        }));
        let mut app = Viewer::new_in_context(
            ctx.clone(),
            0,
            String::new(),
            None,
            false,
            settings,
            policy.clone(),
            media::Worker::start(policy.clone()),
            temp.path().join("profile/settings.json"),
        );
        let (send, library) = std::sync::mpsc::channel();
        app.library.tx = send;
        let (send, media) = std::sync::mpsc::channel();
        app.media.tx = crate::media::RequestSender::single_for_test(send);
        app.gallery =
            crate::gallery::State::visual_fixture(&ctx, policy, temp.path().to_path_buf());
        app.gallery.test_grid_fade(false);
        let path = temp.path().join("photo-0.jpg");
        let item = crate::gallery::Item {
            index: 0,
            path,
            root: None,
            source_position: 0,
            playback: None,
        };
        Harness {
            _temp: temp,
            app,
            _library: library,
            _media: media,
            item,
        }
    }
    fn capture(h: &mut Harness) {
        let ctx = h.app.ctx.clone();
        for pass in 0..4 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 720.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    h.app.gallery.show(
                        ui.ctx(),
                        &h.app.policy,
                        None,
                        true,
                        true,
                        ui.ctx().content_rect(),
                        false,
                    );
                    if pass == 3 {
                        h.app.gallery_select(h.item.clone());
                    }
                },
            );
            output.textures_delta.clear();
        }
    }
    #[test]
    fn captured_grid_waits_for_upload_then_morphs_without_reusing_previous_photo() {
        for size in [[12, 8], [8, 12]] {
            let mut h = fixture();
            let ctx = h.app.ctx.clone();
            let old = ctx.load_texture(
                "old-photo",
                egui::ColorImage::filled([8, 8], Color32::RED),
                Default::default(),
            );
            let old_id = old.id();
            h.app.texture = Some(old);
            h.app.photo = Some(photo([8, 8], Color32::RED));
            h.app.displayed_path = Some(h._temp.path().join("old.jpg"));
            capture(&mut h);
            assert!(h.app.gallery_reveal.is_some());
            assert!(!h.app.gallery.expanded);
            assert!(h.app.texture.is_none() && h.app.displayed_path.is_none());
            assert_eq!(h.app.gallery_detail_alpha(), 0.0);
            h.app.path = Some(h.item.path.clone());
            h.app.photo_in_flight = true;
            let start = Instant::now();
            h.app.tick_gallery_reveal(10, start, true);
            assert!(!h.app.gallery_reveal.as_ref().unwrap().ready);
            h.app.photo = Some(photo(size, Color32::GREEN));
            let texture = ctx.load_texture(
                "new-photo",
                h.app.photo.as_ref().unwrap().pixels.clone(),
                Default::default(),
            );
            let id = texture.id();
            h.app.texture = Some(texture);
            h.app.displayed_path = Some(h.item.path.clone());
            h.app.photo_in_flight = false;
            h.app.busy = false;
            h.app.tick_gallery_reveal(11, start, true);
            assert!(h.app.gallery_reveal.as_ref().unwrap().ready);
            assert_eq!(
                h.app.gallery_reveal.as_ref().unwrap().clock.elapsed(),
                Duration::ZERO
            );
            let origin = h.app.gallery_reveal.as_ref().unwrap().snapshot.origin;
            for progress in [0.0, 0.25, 0.5, 0.75, 0.99] {
                h.app.gallery_reveal.as_mut().unwrap().clock.elapsed =
                    Duration::from_secs_f32(progress * 0.4);
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1280.0, 720.0),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        h.app.paint_gallery_reveal(ui, ui.ctx().content_rect());
                    },
                );
                let painted = output
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Rect(r) if r.fill_texture_id() == id => Some(r.rect),
                        _ => None,
                    })
                    .unwrap();
                assert!(!output.shapes.iter().any(|s| match &s.shape {
                    egui::Shape::Rect(r) => r.fill_texture_id() == old_id,
                    egui::Shape::Mesh(m) => m.texture_id == old_id,
                    _ => false,
                }));
                output.textures_delta.clear();
                if progress == 0.0 {
                    assert_eq!(painted, origin);
                } else {
                    assert!(painted.height() > origin.height());
                }
            }
            h.app.gallery_reveal.as_mut().unwrap().clock.elapsed = Duration::from_millis(400);
            h.app
                .tick_gallery_reveal(30, start + Duration::from_millis(500), true);
            assert!(h.app.gallery_reveal.is_none());
            assert_eq!(h.app.gallery_detail_alpha(), 1.0);
        }
    }
    #[test]
    fn viewer_paints_the_captured_grid_on_every_frame_before_upload() {
        let mut h = fixture();
        capture(&mut h);
        let thumbnail = h
            .app
            .gallery_reveal
            .as_ref()
            .unwrap()
            .snapshot
            .thumbnail
            .id();
        let ctx = h.app.ctx.clone();
        h.app.path = Some(h.item.path.clone());
        h.app.photo_in_flight = true;
        let mut frame = eframe::Frame::_new_kittest();
        for pass in 0..3 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 720.0),
                    )),
                    ..Default::default()
                },
                |ui| eframe::App::ui(&mut h.app, ui, &mut frame),
            );
            assert!(h.app.gallery_reveal.is_some() && !h.app.gallery.expanded);
            assert!(h.app.texture.is_none());
            assert!(
                output.shapes.iter().any(|shape| matches!(
                    &shape.shape,
                    egui::Shape::Rect(rect) if rect.fill_texture_id() == thumbnail
                )),
                "the detail canvas dropped the gallery snapshot on pending frame {pass}"
            );
            output.textures_delta.clear();
        }
    }
    #[test]
    fn toolbar_surface_stays_identical_through_gallery_reveal_completion() {
        let mut h = fixture();
        capture(&mut h);
        let ctx = h.app.ctx.clone();
        let path = h.item.path.clone();
        h.app.path = Some(path.clone());
        h.app.displayed_path = Some(path.clone());
        h.app.photo = Some(photo([12, 8], Color32::GREEN));
        h.app.config.glass_panels = true;
        h.app.photo_viewport = ctx.content_rect();
        let mut surfaces = Vec::new();
        for revealing in [true, false] {
            if !revealing {
                h.app.gallery_reveal = None;
            }
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 720.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    h.app.glass_background(
                        ui,
                        egui::Rect::from_min_size(egui::pos2(350.0, 0.0), egui::vec2(400.0, 60.0)),
                    );
                },
            );
            surfaces.push(output.shapes.clone());
            output.textures_delta.clear();
        }
        assert_eq!(
            surfaces[0], surfaces[1],
            "toolbar must not change material at reveal completion"
        );
    }

    #[test]
    fn reveal_is_cancelled_by_lock_resize_reopen_and_reduced_motion() {
        for reason in 0..4 {
            let mut h = fixture();
            capture(&mut h);
            assert!(h.app.gallery_reveal.is_some());
            match reason {
                0 => h.app.policy.write().unwrap().unlocked = false,
                1 => {
                    let mut out = h.app.ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(900.0, 600.0),
                            )),
                            ..Default::default()
                        },
                        |_| {},
                    );
                    out.textures_delta.clear();
                }
                2 => h.app.gallery.expanded = true,
                _ => h.app.config.reduce_motion = true,
            }
            h.app.tick_gallery_reveal(10, Instant::now(), true);
            assert!(h.app.gallery_reveal.is_none(), "reason {reason}");
        }
        let mut h = fixture();
        h.app.config.reduce_motion = true;
        capture(&mut h);
        assert!(h.app.gallery_reveal.is_none());
    }
    #[test]
    fn morph_has_exact_endpoints_and_continuous_intermediate_geometry() {
        for target in [egui::vec2(1000.0, 600.0), egui::vec2(400.0, 800.0)] {
            let origin =
                egui::Rect::from_min_size(egui::pos2(450.0, 280.0), egui::vec2(150.0, 130.0));
            let end = egui::Rect::from_center_size(egui::pos2(640.0, 450.0), target);
            assert_eq!(morph_rect(origin, end, 0.0), origin);
            assert_eq!(morph_rect(origin, end, 1.0), end);
            let near = morph_rect(origin, end, 0.9);
            assert!(
                (near.width() - end.width()).abs() < (origin.width() - end.width()).abs() * 0.01
            );
            let closer = morph_rect(origin, end, 0.99);
            assert!(
                (closer.width() - end.width()).abs() < (near.width() - end.width()).abs() * 0.01
            );
            let middle = morph_rect(origin, end, 0.5);
            assert!(middle.width() > origin.width() && middle.width() < end.width());
            assert!(middle.height() > origin.height() && middle.height() < end.height());
        }
    }
    #[test]
    #[ignore = "offscreen GPU inspection of gallery morph and information panel"]
    fn render_gallery_reveal_offscreen() {
        use eframe::egui_wgpu::{RenderState, RendererOptions, WgpuConfiguration, WgpuSetup};
        let out = std::env::var_os("ATOMIMAGEVIEWER_VISUAL_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(".local/gallery-reveal-visual"));
        std::fs::create_dir_all(&out).unwrap();
        let mut config = WgpuConfiguration::default();
        let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup else {
            unreachable!()
        };
        setup.instance_descriptor.backends = wgpu::Backends::DX12;
        let WgpuSetup::CreateNew(copy) = config.wgpu_setup.clone() else {
            unreachable!()
        };
        let instance = wgpu::Instance::new(copy.instance_descriptor);
        let renderer = pollster::block_on(RenderState::create(
            &config,
            &instance,
            None,
            RendererOptions::default(),
        ))
        .unwrap();
        for (orientation, size) in [("landscape", [120, 80]), ("portrait", [80, 120])] {
            for overlay in [false, true] {
                let mut h = fixture();
                let ctx = h.app.ctx.clone();
                h.app.overlay = overlay;
                h.app.config.auto_reveal_panels = false;
                let mut passes = 0;
                super::super::visual_tests::render_visual_frame(
                    &ctx,
                    &renderer,
                    1280,
                    720,
                    &out.join(format!("{orientation}-{overlay}-grid.png")),
                    |ctx, ui| {
                        ui.painter()
                            .rect_filled(ctx.content_rect(), 0, Color32::BLACK);
                        h.app.gallery.show(
                            ctx,
                            &h.app.policy,
                            None,
                            true,
                            true,
                            ctx.content_rect(),
                            false,
                        );
                        passes += 1;
                        if passes == 5 {
                            h.app.gallery_select(h.item.clone());
                        }
                    },
                );
                assert!(h.app.gallery_reveal.is_some());
                let mut full = Arc::try_unwrap(photo(size, Color32::GREEN)).ok().unwrap();
                full.pixels = Arc::new(egui::ColorImage::new(
                    size,
                    (0..size[1])
                        .flat_map(|y| {
                            (0..size[0]).map(move |x| {
                                Color32::from_rgb(
                                    (x * 255 / size[0]) as u8,
                                    (y * 255 / size[1]) as u8,
                                    150,
                                )
                            })
                        })
                        .collect(),
                ));
                h.app.texture =
                    Some(ctx.load_texture("morph-target", full.pixels.clone(), Default::default()));
                h.app.photo = Some(Arc::new(full));
                h.app.path = Some(h.item.path.clone());
                h.app.displayed_path = Some(h.item.path.clone());
                h.app.photo_in_flight = false;
                h.app.busy = false;
                h.app
                    .tick_gallery_reveal(ctx.cumulative_frame_nr(), Instant::now(), true);
                h.app.photo_viewport = ctx.content_rect();
                for (index, progress) in [0.0, 0.2, 0.4, 0.6, 0.8, 0.99].into_iter().enumerate() {
                    h.app.gallery_reveal.as_mut().unwrap().clock.elapsed =
                        Duration::from_secs_f32(progress * 0.4);
                    super::super::visual_tests::render_visual_frame(
                        &ctx,
                        &renderer,
                        1280,
                        720,
                        &out.join(format!("{orientation}-{overlay}-{index}.png")),
                        |ctx, ui| {
                            let rect = ctx.content_rect();
                            ui.painter().rect_filled(rect, 0, Color32::BLACK);
                            h.app.update_hover_panels(ctx, rect);
                            h.app.paint_photo(ui, rect);
                            if overlay {
                                h.app.toolbar(ctx, rect, None);
                                h.app
                                    .gallery
                                    .set_chrome_opacity(h.app.bottom_controls_alpha());
                                h.app.gallery.show(
                                    ctx,
                                    &h.app.policy,
                                    h.app.displayed_path.clone(),
                                    true,
                                    false,
                                    rect,
                                    false,
                                );
                            }
                        },
                    );
                }
                h.app.gallery_reveal = None;
                super::super::visual_tests::render_visual_frame(
                    &ctx,
                    &renderer,
                    1280,
                    720,
                    &out.join(format!("{orientation}-{overlay}-settled.png")),
                    |ctx, ui| {
                        let rect = ctx.content_rect();
                        ui.painter().rect_filled(rect, 0, Color32::BLACK);
                        h.app.update_hover_panels(ctx, rect);
                        h.app.paint_photo(ui, rect);
                        if overlay {
                            h.app.toolbar(ctx, rect, None);
                            h.app.gallery.set_chrome_opacity(1.0);
                            h.app.gallery.show(
                                ctx,
                                &h.app.policy,
                                h.app.displayed_path.clone(),
                                true,
                                false,
                                rect,
                                false,
                            );
                        }
                    },
                );
                h.app.dialog = Dialog::PhotoInfo;
                let mut loader = crate::photo_info::Loader::default();
                loader.select(Some(h.item.path.clone()), &ctx);
                loader.result = Some(Ok(crate::photo_info::Info {
                    basic: vec![
                        ("Název".into(), "Ukázková fotografie.jpg".into()),
                        ("Rozlišení".into(), "6 000 × 4 000 px".into()),
                    ],
                    exif: Ok(vec![crate::photo_info::ExifSection {
                        ifd: 0,
                        fields: vec![
                            ("Výrobce fotoaparátu".into(), "Ukázkový fotoaparát".into()),
                            ("Expoziční čas".into(), "1/250 s".into()),
                        ],
                    }]),
                }));
                h.app.photo_info = Some(loader);
                super::super::visual_tests::render_visual_frame(
                    &ctx,
                    &renderer,
                    1280,
                    720,
                    &out.join(format!("{orientation}-{overlay}-info.png")),
                    |ctx, ui| {
                        h.app.paint_photo(ui, ctx.content_rect());
                        h.app.side_panel(ctx);
                    },
                );
            }
        }
    }
}
