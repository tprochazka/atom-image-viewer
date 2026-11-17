use super::*;

impl Viewer {
    pub(super) fn about_panel(&mut self, ctx: &egui::Context) {
        let width = (ctx.content_rect().width() - 24.0).clamp(1.0, 520.0);
        let mut close = false;
        egui::Area::new(egui::Id::unique("about-panel"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                crate::widgets::dialog_frame(ctx).show(ui, |ui| {
                    ui.set_width((width - 40.0).max(1.0));
                    ui.horizontal(|ui| {
                        ui.heading("O aplikaci");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            close |= crate::folder_tree::FolderTree::close_button(ui).clicked();
                        });
                    });
                    ui.add_space(12.0);
                    egui::ScrollArea::vertical()
                        .max_height((ctx.content_rect().height() - 160.0).max(40.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let id = egui::Id::unique("about-app-icon");
                                let texture = ctx
                                    .data(|data| data.get_temp::<egui::TextureHandle>(id))
                                    .unwrap_or_else(|| {
                                        let image = image::load_from_memory(include_bytes!(
                                            "../../assets/icons/app-64.png"
                                        ))
                                        .expect("bundled application icon")
                                        .to_rgba8();
                                        let image = egui::ColorImage::from_rgba_unmultiplied(
                                            [image.width() as usize, image.height() as usize],
                                            image.as_raw(),
                                        );
                                        let texture = ctx.load_texture(
                                            "about-app-icon",
                                            image,
                                            egui::TextureOptions::LINEAR,
                                        );
                                        ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
                                        texture
                                    });
                                ui.add(egui::Image::new((texture.id(), Vec2::splat(64.0))));
                                ui.vertical(|ui| {
                                    ui.heading("ATomImageViewer");
                                    ui.label("ATomSoft");
                                    ui.label("Tomáš Procházka");
                                });
                            });
                            ui.add_space(12.0);
                            ui.label(format!("Verze {}", env!("CARGO_PKG_VERSION")));
                            let timestamp = env!("ATOM_BUILD_TIMESTAMP").parse::<i64>().ok();
                            if let Some(date) = timestamp
                                .and_then(|value| chrono::DateTime::from_timestamp(value, 0))
                            {
                                ui.label(format!(
                                    "Sestavení: {}",
                                    crate::date_format::wall_clock(
                                        date.with_timezone(&chrono::Local).naive_local()
                                    )
                                ));
                            }
                            ui.hyperlink_to("support@atomsoft.cz", "mailto:support@atomsoft.cz");
                        });
                    crate::widgets::dialog_footer(ui, |ui| {
                        close |= ui.button("Zavřít").clicked();
                    });
                });
            });
        if close {
            self.dialog = Dialog::None;
        }
    }
}
