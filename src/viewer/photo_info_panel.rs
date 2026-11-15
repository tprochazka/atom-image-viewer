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
                for (name, value) in &info.basic {
                    ui.strong(name);
                    ui.label(value);
                }
                ui.separator();
                ui.heading("EXIF");
                match &info.exif {
                    Ok(fields) if fields.is_empty() => {
                        ui.label("Fotografie neobsahuje EXIF metadata.");
                    }
                    Ok(fields) => {
                        for (name, value) in fields {
                            ui.strong(name);
                            ui.label(value);
                        }
                    }
                    Err(error) => {
                        ui.label(format!("EXIF nelze načíst: {error}"));
                    }
                }
            }
        }
    }
}
