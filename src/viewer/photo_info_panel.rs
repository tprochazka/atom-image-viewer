use super::*;
impl Viewer {
    pub(super) fn photo_info_body(&self, ui: &mut egui::Ui) {
        let Some(loader) = &self.photo_info else {
            return;
        };
        if !loader.has_path() {
            ui.label("Vyberte fotografii.");
            return;
        }
        match &loader.result {
            None => {
                ui.spinner();
                ui.label("Načítám informace o fotografii…");
            }
            Some(Err(error)) => {
                ui.label(format!("Informace nelze načíst: {error}"));
            }
            Some(Ok(info)) => {
                ui.heading("Soubor");
                info_rows(ui, "photo-info-basic", &info.basic);
                ui.add_space(12.0);
                ui.separator();
                ui.heading("EXIF");
                match &info.exif {
                    Ok(fields) if fields.is_empty() => {
                        ui.label("Fotografie neobsahuje EXIF metadata.");
                    }
                    Ok(fields) => {
                        info_rows(ui, "photo-info-exif", fields);
                    }
                    Err(error) => {
                        ui.label(format!("EXIF nelze načíst: {error}"));
                    }
                }
            }
        }
    }
}

fn info_rows(ui: &mut egui::Ui, id: &'static str, fields: &[(String, String)]) {
    let label_width = (ui.available_width() * 0.32).clamp(90.0, 180.0);
    let value_width = (ui.available_width() - label_width - 12.0).max(40.0);
    egui::Grid::new(id)
        .striped(true)
        .spacing(egui::vec2(12.0, 6.0))
        .show(ui, |ui| {
            for (name, value) in fields {
                ui.add_sized(
                    [label_width, 0.0],
                    egui::Label::new(RichText::new(name).strong()).wrap(),
                );
                ui.add_sized(
                    [value_width, 0.0],
                    egui::Label::new(value).wrap().selectable(true),
                );
                ui.end_row();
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
