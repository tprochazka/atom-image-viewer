use super::*;
use crate::localization::{format as trf, text as tr};
impl Viewer {
    pub(super) fn close_photo_info(&mut self) {
        self.dialog = Dialog::None;
        self.ui_keyboard_focus = false;
        if let Some(id) = self.ctx.memory(|m| m.focused()) {
            self.ctx.memory_mut(|m| m.surrender_focus(id));
        }
        if self.gallery.expanded {
            self.gallery.request_grid_focus();
        }
    }
    pub(super) fn photo_info_body(&self, ui: &mut egui::Ui) {
        let Some(loader) = &self.photo_info else {
            return;
        };
        if !loader.has_path() {
            ui.label(tr("select-a-photo"));
            return;
        }
        match &loader.result {
            None => {
                if loader.loading_visible() {
                    ui.spinner();
                    ui.label(tr("loading-photo-information"));
                }
            }
            Some(Err(error)) => {
                ui.label(trf(
                    "could-not-load-photo-information",
                    &[("error", (error).to_string())],
                ));
            }
            Some(Ok(info)) => {
                // Keep the label/value split stable across the basic and EXIF
                // blocks, even when one block contains a longer wrapped label.
                let row_layout = info_row_layout(ui.available_width());
                ui.heading(tr("file"));
                info_rows(ui, "photo-info-basic", &info.basic, row_layout);
                ui.add_space(12.0);
                ui.separator();
                ui.heading("EXIF");
                match &info.exif {
                    Ok(fields) if fields.is_empty() => {
                        ui.label(tr("the-photo-contains-no-exif-metadata"));
                    }
                    Ok(sections) => {
                        for section in sections {
                            let heading = match section.ifd {
                                0 => tr("photos-2").to_owned(),
                                1 => tr("embedded-thumbnail").to_owned(),
                                number => {
                                    trf("other-image-data", &[("number", (number).to_string())])
                                }
                            };
                            ui.add_space(8.0);
                            ui.label(egui::RichText::new(heading).strong());
                            ui.push_id(section.ifd, |ui| {
                                info_rows(ui, "photo-info-exif", &section.fields, row_layout)
                            });
                        }
                    }
                    Err(error) => {
                        ui.label(trf(
                            "could-not-load-exif",
                            &[("error", (error).to_string())],
                        ));
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct InfoRowLayout {
    row_width: f32,
    label_width: f32,
    value_width: f32,
}

fn info_row_layout(row_width: f32) -> InfoRowLayout {
    const HORIZONTAL_PADDING: f32 = 8.0;
    const COLUMN_GAP: f32 = 12.0;

    let content_width = (row_width - 2.0 * HORIZONTAL_PADDING).max(0.0);
    let label_width = (content_width * 0.32)
        .clamp(90.0, 180.0)
        .min((content_width - COLUMN_GAP).max(0.0));
    let value_width = (content_width - label_width - COLUMN_GAP).max(0.0);
    InfoRowLayout {
        row_width,
        label_width,
        value_width,
    }
}

pub(super) fn info_row_galley(
    ui: &egui::Ui,
    text: egui::WidgetText,
    width: f32,
) -> Arc<egui::Galley> {
    let mut job = text.into_layout_job(ui.style(), egui::FontSelection::Default, egui::Align::Min);
    let job = Arc::make_mut(&mut job);
    job.halign = egui::Align::Min;
    job.wrap.max_width = width;
    ui.fonts_mut(|fonts| fonts.layout_job(job.clone()))
}

fn info_rows(
    ui: &mut egui::Ui,
    id: &'static str,
    fields: &[(String, String)],
    layout: InfoRowLayout,
) {
    const HORIZONTAL_PADDING: f32 = 8.0;
    const VERTICAL_PADDING: f32 = 6.0;
    const COLUMN_GAP: f32 = 12.0;

    ui.push_id(id, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (index, (name, value)) in fields.iter().enumerate() {
            let name_galley = info_row_galley(
                ui,
                egui::WidgetText::from(RichText::new(name).strong()),
                layout.label_width,
            );
            let value_galley = info_row_galley(
                ui,
                egui::WidgetText::from(value.as_str()),
                layout.value_width,
            );
            let content_height = name_galley.size().y.max(value_galley.size().y);
            let row_height = content_height + 2.0 * VERTICAL_PADDING;
            let (row, _) = ui.allocate_exact_size(
                egui::vec2(layout.row_width, row_height),
                egui::Sense::hover(),
            );
            if index % 2 == 1 {
                ui.painter()
                    .rect_filled(row, 0.0, ui.visuals().faint_bg_color);
            }
            let name_rect = egui::Rect::from_min_size(
                egui::pos2(
                    row.left() + HORIZONTAL_PADDING,
                    row.center().y - name_galley.size().y / 2.0,
                ),
                egui::vec2(layout.label_width, name_galley.size().y),
            );
            let value_rect = egui::Rect::from_min_size(
                egui::pos2(
                    name_rect.right() + COLUMN_GAP,
                    row.center().y - value_galley.size().y / 2.0,
                ),
                egui::vec2(layout.value_width, value_galley.size().y),
            );
            let mut name_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(name_rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            name_ui.add(egui::Label::new(name_galley));
            let mut value_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(value_rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            value_ui.add(egui::Label::new(value_galley).selectable(true));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, Viewer) {
        let temp = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let config = Settings::default();
        let policy = Arc::new(RwLock::new(privacy::snapshot(&config.privacy, false)));
        let media = media::Worker::start(policy.clone());
        let viewer = Viewer::new_in_context(
            ctx,
            0,
            String::new(),
            None,
            false,
            config,
            policy,
            media,
            temp.path().join("settings.json"),
        );
        (temp, viewer)
    }

    fn press(viewer: &mut Viewer, key: egui::Key) -> egui::FullOutput {
        let ctx = viewer.ctx.clone();
        ctx.run_ui(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| viewer.keyboard(ui.ctx()),
        )
    }

    #[test]
    fn shortcut_opens_info_and_escape_closes_panel_first() {
        let (_temp, mut viewer) = fixture();
        let mut opened = press(&mut viewer, egui::Key::I);
        opened.textures_delta.clear();
        assert!(viewer.dialog == Dialog::PhotoInfo);
        let mut output = press(&mut viewer, egui::Key::Escape);
        output.textures_delta.clear();
        assert!(viewer.dialog == Dialog::None);
        assert!(!output.viewport_output.values().any(|viewport| {
            viewport
                .commands
                .iter()
                .any(|command| matches!(command, egui::ViewportCommand::Close))
        }));
    }

    #[test]
    fn backspace_in_text_field_does_not_open_grid_with_info() {
        let (temp, mut viewer) = fixture();
        viewer.dialog = Dialog::PhotoInfo;
        viewer.path = Some(temp.path().join("photo.jpg"));
        let ctx = viewer.ctx.clone();
        let id = egui::Id::unique("info-backspace-text-fixture");
        let mut text = String::from("ab");
        ctx.memory_mut(|memory| memory.request_focus(id));
        let mut output = ctx.run_ui(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: egui::Key::Backspace,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| {
                ui.add(crate::widgets::text_input(
                    egui::TextEdit::singleline(&mut text).id(id),
                ));
                viewer.keyboard(ui.ctx());
            },
        );
        output.textures_delta.clear();
        assert!(!viewer.gallery.expanded);
        assert!(viewer.dialog == Dialog::PhotoInfo);
        assert_eq!(text, "a");
    }

    #[test]
    fn lock_clears_info_immediately() {
        let (_temp, mut viewer) = fixture();
        let path = PathBuf::from(r"C:\private\photo.jpg");
        let mut loader = crate::photo_info::Loader::default();
        loader.select(Some(path), &viewer.ctx);
        viewer.photo_info = Some(loader);
        viewer.dialog = Dialog::PhotoInfo;
        viewer.lock();
        assert!(viewer.dialog == Dialog::None);
        assert!(!viewer.photo_info.as_ref().unwrap().has_path());
        assert!(viewer.photo_info.as_ref().unwrap().result.is_none());
    }
}

#[cfg(test)]
mod tracking_tests {
    use super::*;

    fn metadata_name(app: &Viewer) -> Option<&str> {
        app.photo_info
            .as_ref()?
            .result
            .as_ref()?
            .as_ref()
            .ok()?
            .basic
            .iter()
            .find(|(key, _)| key == "Název")
            .map(|(_, value)| value.as_str())
    }

    #[test]
    fn info_tracks_grid_and_detail_navigation_without_opening_grid_selection() {
        let temp = tempfile::tempdir().unwrap();
        for name in ["a.jpg", "b.jpg"] {
            image::RgbImage::from_pixel(2, 2, image::Rgb([20, 40, 60]))
                .save(temp.path().join(name))
                .unwrap();
        }
        let root = temp.path().canonicalize().unwrap();
        let first = root.join("a.jpg");
        let second = root.join("b.jpg");
        let ctx = egui::Context::default();
        let config = Settings {
            reduce_motion: true,
            ..Settings::default()
        };
        let policy = Arc::new(RwLock::new(privacy::snapshot(&config.privacy, false)));
        let media = media::Worker::new(ctx.clone(), policy.clone());
        let mut app = Viewer::new_in_context(
            ctx.clone(),
            0,
            String::new(),
            None,
            false,
            config,
            policy,
            media,
            temp.path().join("profile/settings.json"),
        );
        app.open(first.clone());
        let mut native_frame = eframe::Frame::_new_kittest();
        let mut frame = |app: &mut Viewer, key: Option<egui::Key>| {
            let events = key
                .into_iter()
                .flat_map(|key| {
                    [true, false].map(move |pressed| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    })
                })
                .collect();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 800.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| eframe::App::ui(app, ui, &mut native_frame),
            );
            output.textures_delta.clear();
            output
        };
        let deadline = Instant::now() + Duration::from_secs(12);
        while (app.displayed_path.as_ref() != Some(&first) || app.busy || app.photo_in_flight)
            && Instant::now() < deadline
        {
            frame(&mut app, None);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(app.displayed_path.as_ref(), Some(&first));
        frame(&mut app, Some(egui::Key::I));
        assert!(app.dialog == Dialog::PhotoInfo);
        while metadata_name(&app) != Some("a.jpg") && Instant::now() < deadline {
            frame(&mut app, None);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(metadata_name(&app), Some("a.jpg"));
        frame(&mut app, Some(egui::Key::Backspace));
        while (!app.gallery.has_item_focus() || !app.gallery.test_grid_page_ready())
            && Instant::now() < deadline
        {
            frame(&mut app, None);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(app.gallery.expanded && app.gallery.has_item_focus());
        frame(&mut app, Some(egui::Key::ArrowRight));
        while metadata_name(&app) != Some("b.jpg") && Instant::now() < deadline {
            frame(&mut app, None);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(app.gallery.selection, Some(1));
        assert_eq!(metadata_name(&app), Some("b.jpg"));
        assert_eq!(app.path.as_ref(), Some(&first));
        frame(&mut app, Some(egui::Key::G));
        while metadata_name(&app) != Some("a.jpg") && Instant::now() < deadline {
            frame(&mut app, None);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!app.gallery.expanded);
        assert_eq!(metadata_name(&app), Some("a.jpg"));
        frame(&mut app, Some(egui::Key::ArrowRight));
        while (app.path.as_ref() != Some(&second) || metadata_name(&app) != Some("b.jpg"))
            && Instant::now() < deadline
        {
            frame(&mut app, None);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(app.path.as_ref(), Some(&second));
        assert_eq!(metadata_name(&app), Some("b.jpg"));
        let output = frame(&mut app, Some(egui::Key::Escape));
        assert!(app.dialog == Dialog::None);
        assert!(!output.viewport_output.values().any(|viewport| {
            viewport
                .commands
                .iter()
                .any(|command| matches!(command, egui::ViewportCommand::Close))
        }));
    }
}
