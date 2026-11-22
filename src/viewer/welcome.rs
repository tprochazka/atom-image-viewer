use super::*;

impl Viewer {
    pub(super) fn welcome_content(&mut self, ctx: &egui::Context) {
        let count = self.view_stats.total();
        if let Some(error) = self.view_stats.take_error() {
            self.view_stats_error = Some(error);
        }
        let mut open_image = false;
        let mut open_folder = false;
        let mut bounds = ctx.content_rect();
        bounds.min.y = (bounds.min.y + chrome::HEADER + 24.0).min(bounds.max.y);
        let width = (bounds.width() - 32.0).clamp(1.0, 620.0);
        egui::Area::new(egui::Id::unique("welcome-content"))
            .constrain_to(bounds)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.vertical_centered(|ui| {
                    crate::install_ui::brand_icon(ui, 64.0);
                    ui.add_space(12.0);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new("ATomImageViewer")
                                .size(crate::theme::font_size(ctx, 30.0))
                                .strong(),
                        )
                        .wrap(),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new("Přetáhněte sem obrázek nebo složku.")
                            .color(ui.visuals().weak_text_color()),
                    );
                    ui.add_space(16.0);
                    let image_hint = crate::shortcuts::bindings(
                        &self.config.shortcuts,
                        &crate::shortcuts::Action::OpenImage,
                    )
                    .iter()
                    .map(crate::shortcuts::Binding::display)
                    .collect::<Vec<_>>()
                    .join(" / ");
                    let folder_hint = crate::shortcuts::bindings(
                        &self.config.shortcuts,
                        &crate::shortcuts::Action::OpenFolder,
                    )
                    .iter()
                    .map(crate::shortcuts::Binding::display)
                    .collect::<Vec<_>>()
                    .join(" / ");
                    let button_font = egui::TextStyle::Button.resolve(ui.style());
                    let button_padding = 2.0 * ui.spacing().button_padding.x;
                    let group_width = ["Otevřít obrázek…", "Otevřít složku…"]
                        .iter()
                        .map(|label| {
                            ui.painter()
                                .layout_no_wrap(
                                    (*label).to_owned(),
                                    button_font.clone(),
                                    ui.visuals().text_color(),
                                )
                                .size()
                                .x
                                + button_padding
                        })
                        .sum::<f32>()
                        + ui.spacing().item_spacing.x;
                    let buttons = |ui: &mut egui::Ui| {
                        if width >= 430.0 {
                            ui.add_space(((width - group_width) * 0.5).max(0.0));
                        }
                        open_image = ui
                            .button("Otevřít obrázek…")
                            .on_hover_text(&image_hint)
                            .clicked();
                        open_folder = ui
                            .button("Otevřít složku…")
                            .on_hover_text(&folder_hint)
                            .clicked();
                    };
                    if width < 430.0 {
                        ui.vertical_centered(buttons);
                    } else {
                        let style = ui.style();
                        let height = style.spacing.interact_size.y.max(
                            ui.text_style_height(&egui::TextStyle::Button)
                                + 2.0 * style.spacing.button_padding.y,
                        );
                        ui.allocate_ui_with_layout(
                            egui::vec2(width, height),
                            egui::Layout::left_to_right(egui::Align::Center),
                            buttons,
                        );
                    }
                    ui.add_space(24.0);
                    if let Some(count) = count {
                        ui.label(
                            egui::RichText::new(format!(
                                "{} zobrazení fotografií",
                                crate::number_format::integer(count)
                            ))
                            .size(crate::theme::font_size(ctx, 18.0))
                            .color(crate::theme::accent_text(ctx)),
                        );
                    } else {
                        ui.allocate_space(egui::vec2(
                            0.0,
                            crate::theme::font_size(ctx, 18.0) + 4.0,
                        ));
                    }
                    if let Some(error) = &self.view_stats_error {
                        ui.label(
                            egui::RichText::new("Statistiku se nepodařilo uložit nebo načíst.")
                                .color(ui.visuals().weak_text_color()),
                        )
                        .on_hover_text(error);
                    }
                });
            });
        if open_image {
            self.pick(false, false);
        } else if open_folder {
            self.pick(true, false);
        }
    }
}
