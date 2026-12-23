use super::*;
use crate::localization::{format as trf, text as tr};

impl Viewer {
    pub(super) fn about_panel(&mut self, ctx: &egui::Context) {
        let width = (ctx.content_rect().width() - 24.0).clamp(1.0, 520.0);
        let mut close = false;
        let panel_id = egui::Id::unique("about-panel");
        crate::widgets::centered_floating_area(ctx, panel_id, egui::vec2(width, 320.0)).show(
            ctx,
            |ui| {
                let frame = crate::widgets::dialog_frame(ctx);
                frame.show(ui, |ui| {
                    ui.set_width((width - 40.0).max(1.0));
                    close |= crate::widgets::dialog_header(ui, panel_id, tr("about")).clicked();
                    ui.add_space(ui.spacing().item_spacing.y);
                    let spacing = ui.spacing();
                    let footer_row = (ui.text_style_height(&egui::TextStyle::Button)
                        + 2.0 * spacing.button_padding.y)
                        .max(spacing.interact_size.y);
                    let footer_height = footer_row
                        + 2.0 * crate::ui_design::group_gap(ui)
                        + 4.0 * spacing.item_spacing.y
                        + 2.0;
                    let body_height = (ctx.content_rect().height()
                        - frame.total_margin().sum().y
                        - ui.min_rect().height()
                        - footer_height)
                        .max(1.0);
                    let body =
                        egui::ScrollArea::vertical()
                            .max_height(body_height)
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
                                            ctx.data_mut(|data| {
                                                data.insert_temp(id, texture.clone())
                                            });
                                            texture
                                        });
                                    ui.add(egui::Image::new((texture.id(), Vec2::splat(64.0))));
                                    ui.vertical(|ui| {
                                        ui.heading(crate::identity::app().display_name.as_str());
                                        ui.label("ATomSoft");
                                        ui.label("Tomáš Procházka");
                                    });
                                });
                                ui.add_space(ui.spacing().item_spacing.y);
                                ui.label(trf(
                                    "version",
                                    &[("a", (env!("ATOM_BUILD_VERSION")).to_string())],
                                ));
                                let timestamp = env!("ATOM_BUILD_TIMESTAMP").parse::<i64>().ok();
                                if let Some(date) = timestamp.and_then(|value| {
                                    time::UtcDateTime::from_unix_timestamp(value).ok()
                                }) {
                                    ui.label(trf(
                                        "build",
                                        &[(
                                            "a",
                                            (crate::date_format::wall_clock(
                                                crate::date_format::local_datetime(date),
                                            ))
                                            .to_string(),
                                        )],
                                    ));
                                }
                                ui.hyperlink_to(
                                    "support@atomsoft.cz",
                                    "mailto:support@atomsoft.cz",
                                );
                                #[cfg(not(feature = "qa-distribution"))]
                                {
                                    ui.add_space(ui.spacing().item_spacing.y);
                                    ui.label(tr("about-gpl-license"));
                                    ui.hyperlink_to(
                                        tr("about-licenses-on-github"),
                                        "https://github.com/tprochazka/atom-image-viewer#license",
                                    );
                                }
                                #[cfg(feature = "qa-distribution")]
                                {
                                    ui.collapsing(tr("test-license"), |ui| {
                                        ui.label(include_str!("../../assets/qa-evaluation.txt"));
                                    });
                                    ui.collapsing(tr("third-party-licenses"), |ui| {
                                        ui.label(tr("the-full-notices-are-included-in-this-exe"));
                                        if ui.button(tr("copy-license-notices")).clicked() {
                                            ctx.copy_text(
                                                include_str!(env!("ATOM_QA_NOTICES_PATH"))
                                                    .to_owned(),
                                            );
                                        }
                                    });
                                }
                            });
                    #[cfg(test)]
                    ctx.data_mut(|data| {
                        data.insert_temp(
                            panel_id.with("body-heights"),
                            (body.content_size.y, body.inner_rect.height()),
                        );
                    });
                    #[cfg(not(test))]
                    let _ = body;
                    let update_label = tr("check-for-updates");
                    let button_font = egui::TextStyle::Button.resolve(ui.style());
                    let actions_width = [tr("close"), update_label]
                        .into_iter()
                        .map(|label| {
                            ui.painter()
                                .layout_no_wrap(
                                    label.to_owned(),
                                    button_font.clone(),
                                    ui.visuals().text_color(),
                                )
                                .size()
                                .x
                                + 2.0 * ui.spacing().button_padding.x
                        })
                        .sum::<f32>()
                        + 8.0;
                    let update_label = if actions_width <= ui.available_width() {
                        update_label
                    } else {
                        tr("updates")
                    };
                    crate::widgets::dialog_footer(ui, |ui| {
                        close |= ui.button(tr("close")).clicked();
                        if ui.button(update_label).clicked() {
                            self.show_update_check(ctx);
                        }
                    });
                });
            },
        );
        if close {
            self.dialog = Dialog::None;
        }
    }
}
