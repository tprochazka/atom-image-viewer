use super::*;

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
    // Small controls are translucent surfaces over the live scene. They never
    // sample a second, asynchronously blurred copy of the photo.
    pub(super) fn glass_background(&self, ui: &egui::Ui, rect: egui::Rect) {
        self.glass_background_with_radius(ui, rect, 14);
    }
    pub(super) fn glass_background_with_radius(&self, ui: &egui::Ui, rect: egui::Rect, radius: u8) {
        let fill = if self.config.glass_panels {
            crate::theme::glass_tint(ui.ctx())
        } else {
            crate::theme::surface(ui.ctx())
        };
        ui.painter()
            .with_clip_rect(rect)
            .rect_filled(rect, radius, fill);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cropped_uv_preserves_photo_mapping() {
        let photo = egui::Rect::from_min_max(egui::pos2(100.0, 50.0), egui::pos2(500.0, 250.0));
        let clip = egui::Rect::from_min_max(egui::pos2(200.0, 100.0), egui::pos2(400.0, 200.0));
        let uv = image_uv(photo, clip);
        assert_eq!(uv.min, egui::pos2(0.25, 0.25));
        assert_eq!(uv.max, egui::pos2(0.75, 0.75));
    }
    #[test]
    fn app_ui_defers_system_theme_worker_until_controls_are_visible() {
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
            crop_supported: true,
            rotate_supported: true,
            source_identity: crate::crop::SourceIdentity {
                len: 0,
                modified_ns: None,
            },
            applied_crop: None,
            sidecar_warning: None,
            sidecar_present: false,
            editor_edit: None,
            metadata: Default::default(),
            elapsed_ms: 0.0,
        }));
        viewer.first_drawn = true;
        viewer.content_requested = true;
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
        assert!(!viewer.theme.system_worker_started());

        viewer.finish_transition();
        run(&mut viewer, &mut frame);
        assert!(viewer.theme.system_worker_started());
    }
}
