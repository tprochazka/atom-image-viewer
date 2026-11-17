use eframe::egui::{self, IntoAtoms, Response, Ui};

/// Common frame for focused confirmation dialogs.
pub fn dialog_frame(ctx: &egui::Context) -> egui::Frame {
    egui::Frame::new()
        .fill(crate::theme::surface(ctx))
        .corner_radius(12)
        .inner_margin(20)
        .stroke(egui::Stroke::new(
            1.0,
            ctx.global_style()
                .visuals
                .widgets
                .noninteractive
                .bg_stroke
                .color,
        ))
}

/// Separates right-aligned dialog actions from the body.
pub fn dialog_footer(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    ui.add_space(12.0);
    ui.separator();
    ui.add_space(12.0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        add_contents(ui);
    });
}

fn checkbox_fill(ctx: &egui::Context) -> egui::Color32 {
    let card = crate::theme::card(ctx);
    if ctx.global_style().visuals.dark_mode {
        egui::Color32::from_rgb(card.r() / 2, card.g() / 2, card.b() / 2)
    } else {
        egui::Color32::WHITE
    }
}

/// Keep the native checkbox's interaction and accessibility, while styling only this control.
pub fn checkbox<'a>(ui: &mut Ui, value: &'a mut bool, label: impl IntoAtoms<'a>) -> Response {
    styled(ui, value, label, None)
}

pub fn checkbox_sized<'a>(
    ui: &mut Ui,
    value: &'a mut bool,
    label: impl IntoAtoms<'a>,
    size: impl Into<egui::Vec2>,
) -> Response {
    styled(ui, value, label, Some(size.into()))
}

fn styled<'a>(
    ui: &mut Ui,
    value: &'a mut bool,
    label: impl IntoAtoms<'a>,
    size: Option<egui::Vec2>,
) -> Response {
    let checked = *value;
    ui.scope(|ui| {
        let text = ui.visuals().text_color();
        let check = crate::theme::accent_text(ui.ctx());
        let fill = checkbox_fill(ui.ctx());
        let border = egui::Color32::from_gray(if ui.visuals().dark_mode { 90 } else { 155 });
        let visuals = ui.visuals_mut();
        // Checkbox's default style derives both text and checkmark from fg_stroke.
        visuals.override_text_color = Some(text);
        let widgets = &mut visuals.widgets;
        for (visual, width) in [
            (&mut widgets.inactive, 1.0),
            (&mut widgets.hovered, 1.25),
            (&mut widgets.active, 1.5),
        ] {
            visual.bg_fill = fill;
            visual.bg_stroke = egui::Stroke::new(width, border);
            visual.fg_stroke = egui::Stroke::new(2.2, if checked { check } else { text });
        }
        ui.spacing_mut().icon_width = 22.0;
        ui.spacing_mut().icon_width_inner = 12.0;
        ui.spacing_mut().icon_spacing = ui.spacing().icon_spacing.max(8.0);
        let widget = egui::Checkbox::new(value, label);
        let response = if let Some(size) = size {
            ui.add_sized(size, widget)
        } else {
            ui.add(widget)
        };
        if response.has_focus() {
            let rect = response.rect.expand(2.0);
            ui.painter().rect_stroke(
                rect,
                4.0,
                egui::Stroke::new(1.5, egui::Color32::WHITE),
                egui::StrokeKind::Outside,
            );
        }
        response
    })
    .inner
}

pub fn sort_direction_button(ui: &mut Ui, descending: bool) -> egui::Response {
    let response = ui
        .add_sized([32.0, 32.0], egui::Button::new(""))
        .on_hover_text(if descending {
            "Sestupně — změnit na vzestupně"
        } else {
            "Vzestupně — změnit na sestupně"
        });
    let c = response.rect.center();
    let direction = if descending { 1.0 } else { -1.0 };
    let stroke = egui::Stroke::new(1.5, ui.visuals().text_color());
    ui.painter().line_segment(
        [
            c + egui::vec2(0.0, -6.0 * direction),
            c + egui::vec2(0.0, 6.0 * direction),
        ],
        stroke,
    );
    ui.painter().line_segment(
        [
            c + egui::vec2(-4.0, 2.0 * direction),
            c + egui::vec2(0.0, 6.0 * direction),
        ],
        stroke,
    );
    ui.painter().line_segment(
        [
            c + egui::vec2(4.0, 2.0 * direction),
            c + egui::vec2(0.0, 6.0 * direction),
        ],
        stroke,
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{PaletteSource, Settings, ThemeMode};

    #[test]
    fn keyboard_focus_draws_white_ring_in_both_themes() {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let ctx = egui::Context::default();
            let mut theme = crate::theme::ThemeState::default();
            theme.update(
                &ctx,
                &Settings {
                    theme_mode: mode,
                    ..Settings::default()
                },
                false,
            );
            let mut checked = false;
            let mut out = ctx.run_ui(Default::default(), |ui| {
                checkbox(ui, &mut checked, "Test").request_focus();
            });
            out.textures_delta.clear();
            let mut focused = false;
            let mut out = ctx.run_ui(Default::default(), |ui| {
                focused = checkbox(ui, &mut checked, "Test").has_focus();
            });
            let white = out.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Rect(rect) if rect.stroke.color == egui::Color32::WHITE && rect.stroke.width == 1.5));
            out.textures_delta.clear();
            assert!(focused && white);
        }
    }

    #[test]
    fn checkbox_mouse_and_space_toggle_native_widget() {
        let ctx = egui::Context::default();
        let mut checked = false;
        let rect = std::cell::Cell::new(egui::Rect::NOTHING);
        let mut frame = |events, focus: bool| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    let response = checkbox(ui, &mut checked, "Test");
                    rect.set(response.rect);
                    if focus {
                        response.request_focus();
                    }
                },
            );
            out.textures_delta.clear();
        };
        frame(vec![], false);
        let pos = rect.get().center();
        let pointer = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(pos), pointer(true)], false);
        frame(vec![pointer(false)], false);
        drop(frame);
        assert!(checked);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            checkbox(ui, &mut checked, "Test").request_focus();
        });
        out.textures_delta.clear();
        let mut out = ctx.run_ui(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: egui::Key::Space,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| {
                checkbox(ui, &mut checked, "Test");
            },
        );
        out.textures_delta.clear();
        assert!(!checked);
    }

    #[test]
    fn checked_shapes_use_neutral_fill_and_readable_accent_check_for_palettes() {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            for (source, color) in [
                (PaletteSource::Original, [29, 71, 78]),
                (PaletteSource::Custom, [0, 0, 0]),
                (PaletteSource::Custom, [255, 255, 255]),
            ] {
                let ctx = egui::Context::default();
                let mut theme = crate::theme::ThemeState::default();
                theme.update(
                    &ctx,
                    &Settings {
                        theme_mode: mode,
                        palette_source: source,
                        base_color: color,
                        ..Settings::default()
                    },
                    false,
                );
                let mut checked = true;
                let mut output = ctx.run_ui(Default::default(), |ui| {
                    checkbox(ui, &mut checked, "Label");
                });
                let fill = checkbox_fill(&ctx);
                let check = crate::theme::accent_text(&ctx);
                assert!(
                    output
                        .shapes
                        .iter()
                        .any(|s| matches!(&s.shape, egui::Shape::Rect(r) if r.fill == fill))
                );
                assert!(output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Path(p) if p.stroke.color == egui::epaint::ColorMode::Solid(check) && p.stroke.width >= 2.0)));
                output.textures_delta.clear();
            }
        }
    }
}
