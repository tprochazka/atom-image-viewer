use crate::localization::text as tr;
use eframe::egui::{self, IntoAtoms, Response, Ui};

pub(crate) fn paint_empty_message(ui: &Ui, bounds: egui::Rect, text: &str) -> egui::Rect {
    let style = ui.ctx().global_style();
    let painter = ui.painter().with_clip_rect(bounds);
    painter.rect_filled(bounds, 0, style.visuals.panel_fill);
    let wrap_width = (bounds.width() - 2.0 * style.spacing.item_spacing.x).max(1.0);
    let color = style.visuals.weak_text_color();
    let mut job = egui::text::LayoutJob::simple(
        text.to_owned(),
        egui::TextStyle::Heading.resolve(&style),
        color,
        wrap_width,
    );
    job.halign = egui::Align::Center;
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let origin = bounds.center() - galley.rect.center().to_vec2();
    let rect = galley.rect.translate(origin.to_vec2());
    painter.galley(origin, galley, color);
    rect
}

/// Keep TextEdit's native editing/accessibility while sharing the keyboard focus ring.
pub fn text_input(edit: egui::TextEdit<'_>) -> impl egui::Widget + '_ {
    move |ui: &mut Ui| {
        let response = edit.show(ui).response.response;
        if ui.layer_id().id == egui::Id::unique("move-panel")
            || ui.layer_id().id == egui::Id::unique("move-collision-panel")
        {
            crate::keyboard_navigation::register(
                ui.ctx(),
                crate::keyboard_navigation::MOVE,
                1,
                false,
                &response,
            );
        }
        if response.has_focus() {
            ui.painter().rect_stroke(
                response.rect,
                4.0,
                egui::Stroke::new(3.0, egui::Color32::BLACK),
                egui::StrokeKind::Inside,
            );
            ui.painter().rect_stroke(
                response.rect,
                4.0,
                egui::Stroke::new(1.5, egui::Color32::WHITE),
                egui::StrokeKind::Inside,
            );
        }
        response
    }
}

#[derive(Clone, Copy)]
struct FloatingPosition {
    position: Option<egui::Pos2>,
    rendered: egui::Pos2,
    size: egui::Vec2,
    bounds: egui::Rect,
    frame: u64,
}

fn floating_position_id(id: egui::Id) -> egui::Id {
    id.with("title-drag-position")
}

fn reachable_position(position: egui::Pos2, size: egui::Vec2, bounds: egui::Rect) -> egui::Pos2 {
    // Keep the whole panel on screen whenever it fits. For an oversized panel,
    // keep its top and right-hand title controls reachable instead of losing it.
    egui::pos2(
        position.x.clamp(
            bounds.left().min(bounds.right() - size.x),
            (bounds.right() - size.x).max(bounds.left()),
        ),
        position
            .y
            .clamp(bounds.top(), (bounds.bottom() - size.y).max(bounds.top())),
    )
}

/// Floating panels follow their recommended geometry until the user drags the
/// title. The override is session-only and expires after the panel is closed.
pub fn floating_area(ctx: &egui::Context, id: egui::Id, default_rect: egui::Rect) -> egui::Area {
    floating_area_in(ctx, id, default_rect, ctx.content_rect())
}

fn floating_area_in(
    ctx: &egui::Context,
    id: egui::Id,
    default_rect: egui::Rect,
    bounds: egui::Rect,
) -> egui::Area {
    let frame = ctx.cumulative_frame_nr();
    let size = default_rect.size();
    let position = ctx.data_mut(|data| {
        let previous = data
            .get_temp::<FloatingPosition>(floating_position_id(id))
            .filter(|state| frame.saturating_sub(state.frame) <= 1);
        let dragged = previous.and_then(|state| state.position);
        let position = reachable_position(dragged.unwrap_or(default_rect.min), size, bounds);
        data.insert_temp(
            floating_position_id(id),
            FloatingPosition {
                position: dragged.map(|_| position),
                rendered: position,
                size,
                bounds,
                frame,
            },
        );
        position
    });
    egui::Area::new(id)
        .order(egui::Order::Foreground)
        .sense(egui::Sense::hover())
        .constrain(false)
        .fixed_pos(position)
}

/// Center a content-sized dialog, retaining its dragged position during edits.
pub fn centered_floating_area(
    ctx: &egui::Context,
    id: egui::Id,
    fallback_size: egui::Vec2,
) -> egui::Area {
    centered_floating_area_in(ctx, id, fallback_size, ctx.content_rect())
}

pub(crate) fn centered_floating_area_in(
    ctx: &egui::Context,
    id: egui::Id,
    fallback_size: egui::Vec2,
    bounds: egui::Rect,
) -> egui::Area {
    let size = egui::containers::AreaState::load(ctx, id)
        .and_then(|state| state.size)
        .unwrap_or(fallback_size)
        .min(bounds.size());
    floating_area_in(
        ctx,
        id,
        egui::Rect::from_center_size(bounds.center(), size),
        bounds,
    )
}

/// Only the title strip is draggable. Call on its non-interactive part, leaving
/// close buttons and all content controls outside this hit rectangle.
pub fn header_drag(ui: &mut Ui, id: egui::Id, rect: egui::Rect) -> Response {
    let response = ui
        .interact(rect, id.with("title-drag-handle"), egui::Sense::drag())
        .on_hover_cursor(egui::CursorIcon::Grab);
    if response.dragged() {
        let delta = response.drag_delta();
        ui.ctx().data_mut(|data| {
            if let Some(mut state) = data.get_temp::<FloatingPosition>(floating_position_id(id)) {
                state.position = Some(reachable_position(
                    state.rendered + delta,
                    state.size,
                    state.bounds,
                ));
                data.insert_temp(floating_position_id(id), state);
            }
        });
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        ui.ctx().request_repaint();
    }
    response
}

/// Shared title, accessible close control and title-only drag handle.
/// Return the close response so panel keyboard groups can register it.
pub fn dialog_header(ui: &mut Ui, id: egui::Id, title: &str) -> Response {
    let height = ui.text_style_height(&egui::TextStyle::Heading).max(32.0);
    let header = ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            let width = (ui.available_width() - 32.0 - ui.spacing().item_spacing.x).max(1.0);
            let title = ui
                .allocate_ui_with_layout(
                    egui::vec2(width, height),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_width(width);
                        ui.add(egui::Label::new(egui::RichText::new(title).heading()).truncate());
                    },
                )
                .response;
            header_drag(ui, id, title.rect);
            let close = crate::folder_tree::FolderTree::close_button(ui);
            if id == egui::Id::unique("move-panel")
                || id == egui::Id::unique("move-collision-panel")
            {
                crate::keyboard_navigation::register(
                    ui.ctx(),
                    crate::keyboard_navigation::MOVE,
                    0,
                    false,
                    &close,
                );
            }
            if close.has_focus() {
                ui.painter().rect_stroke(
                    close.rect,
                    8.0,
                    egui::Stroke::new(3.0, egui::Color32::BLACK),
                    egui::StrokeKind::Inside,
                );
                ui.painter().rect_stroke(
                    close.rect,
                    8.0,
                    egui::Stroke::new(1.5, egui::Color32::WHITE),
                    egui::StrokeKind::Inside,
                );
            }
            #[cfg(test)]
            ui.ctx().data_mut(|data| {
                data.insert_temp(id.with("dialog-header-test"), (title.rect, close.rect))
            });
            close
        },
    );
    header.inner
}

/// Shared remove action for folder lists; the caller decides what is removed.
pub fn remove_button(ui: &mut Ui, label: &str) -> Response {
    let response = ui.add_sized([32.0, 32.0], egui::Button::new(""));
    paint_remove_button(ui, response, label)
}

pub(crate) fn remove_button_at(ui: &Ui, id: egui::Id, rect: egui::Rect, label: &str) -> Response {
    let response = ui.interact(rect, id, egui::Sense::click());
    let visual = ui.style().interact(&response);
    ui.painter().rect(
        rect,
        visual.corner_radius,
        visual.weak_bg_fill,
        visual.bg_stroke,
        egui::StrokeKind::Inside,
    );
    paint_remove_button(ui, response, label)
}

fn paint_remove_button(ui: &Ui, response: Response, label: &str) -> Response {
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    let c = response.rect.center();
    let stroke = egui::Stroke::new(1.5, ui.visuals().text_color());
    ui.painter().rect_stroke(
        egui::Rect::from_min_max(c + egui::vec2(-5.0, -4.0), c + egui::vec2(5.0, 6.0)),
        1.0,
        stroke,
        egui::StrokeKind::Inside,
    );
    ui.painter().line_segment(
        [c + egui::vec2(-7.0, -6.0), c + egui::vec2(7.0, -6.0)],
        stroke,
    );
    response.on_hover_text(label)
}

/// Common frame for focused confirmation dialogs.
pub fn dialog_frame(ctx: &egui::Context) -> egui::Frame {
    egui::Frame::new()
        .fill(crate::theme::surface(ctx))
        .corner_radius(12)
        .inner_margin(ctx.global_style().spacing.window_margin)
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
    dialog_footer_layout(ui, None, add_contents);
}

pub(crate) fn dialog_footer_with_row_height(
    ui: &mut Ui,
    row_height: f32,
    add_contents: impl FnOnce(&mut Ui),
) {
    dialog_footer_layout(ui, Some(row_height), add_contents);
}

fn dialog_footer_layout(ui: &mut Ui, row_height: Option<f32>, add_contents: impl FnOnce(&mut Ui)) {
    ui.add_space(crate::ui_design::group_gap(ui));
    let separator = ui.separator();
    ui.add_space(crate::ui_design::group_gap(ui));
    let layout = egui::Layout::right_to_left(egui::Align::Center);
    let contents = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        add_contents(ui);
    };
    let footer = if let Some(height) = row_height {
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), height), layout, contents)
    } else {
        ui.with_layout(layout, contents)
    };
    #[cfg(test)]
    ui.ctx().data_mut(|data| {
        data.insert_temp(
            ui.layer_id().id.with("dialog-footer-test"),
            footer.response.rect,
        );
        data.insert_temp(
            ui.layer_id().id.with("dialog-separator-test"),
            separator.rect,
        );
    });
    #[cfg(not(test))]
    let _ = (footer, separator);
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
        if ui.layer_id().id == egui::Id::unique("first-run-setup") {
            crate::keyboard_navigation::register(
                ui.ctx(),
                crate::keyboard_navigation::INSTALL,
                1,
                false,
                &response,
            );
        }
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

pub(crate) fn paint_move_photo_icon(
    painter: &egui::Painter,
    center: egui::Pos2,
    stroke: egui::Stroke,
) {
    let point = |x, y| center + egui::vec2(x, y);
    painter.add(egui::Shape::line(
        vec![
            point(3.0, -2.5),
            point(3.0, -4.0),
            point(-1.5, -4.0),
            point(-3.5, -6.0),
            point(-8.0, -6.0),
            point(-8.0, 6.0),
            point(3.0, 6.0),
            point(3.0, 3.5),
        ],
        stroke,
    ));
    let tip = point(8.0, 0.5);
    painter.add(egui::Shape::line(
        vec![point(4.5, -3.0), tip, point(4.5, 4.0)],
        stroke,
    ));
    painter.add(egui::Shape::line(vec![point(-3.0, 0.5), tip], stroke));
}

pub(crate) fn paint_more_icon(
    painter: &egui::Painter,
    center: egui::Pos2,
    color: egui::Color32,
    scale: f32,
) {
    for x in [-5.0, 0.0, 5.0] {
        painter.circle_filled(center + egui::vec2(x * scale, 0.0), 1.5 * scale, color);
    }
}

pub(crate) const SORT_DIRECTION_WIDTH: f32 = 32.0;

pub fn sort_direction_button(ui: &mut Ui, descending: bool, height: f32) -> egui::Response {
    let response = ui
        .add_sized([SORT_DIRECTION_WIDTH, height], egui::Button::new(""))
        .on_hover_text(if descending {
            tr("descending-switch-to-ascending")
        } else {
            tr("ascending-switch-to-descending")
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

pub(crate) fn middle_ellipsize_path(
    ui: &egui::Ui,
    path: &str,
    width: f32,
    font: &egui::FontId,
) -> String {
    let fits = |text: &str| {
        ui.painter()
            .layout_no_wrap(text.to_owned(), font.clone(), ui.visuals().text_color())
            .size()
            .x
            <= width
    };
    if fits(path) {
        return path.to_owned();
    }
    let chars: Vec<char> = path.chars().collect();
    let minimum_prefix = if chars.get(1) == Some(&':') {
        3.min(chars.len())
    } else if path.starts_with(r"\\") || path.starts_with("//") {
        path[2..]
            .find(['/', '\\'])
            .map_or(2, |i| path[..i + 2].chars().count())
    } else {
        1.min(chars.len())
    };
    let leaf = path
        .rfind(['/', '\\'])
        .map(|i| path[i..].chars().count())
        .unwrap_or(0);
    let mut suffix = leaf.min(chars.len().saturating_sub(minimum_prefix));
    let mut prefix = minimum_prefix;
    let make = |prefix: usize, suffix: usize| -> String {
        chars[..prefix]
            .iter()
            .chain(std::iter::once(&'…'))
            .chain(chars[chars.len() - suffix..].iter())
            .collect()
    };
    while suffix > 0 && !fits(&make(prefix, suffix)) {
        suffix -= 1;
    }
    while prefix + suffix < chars.len() && fits(&make(prefix + 1, suffix)) {
        prefix += 1;
    }
    make(prefix, suffix)
}

pub(crate) fn empty_favorites(ui: &mut Ui, bounds: egui::Rect) -> Response {
    let title = paint_empty_message(ui, bounds, tr("no-favorite-photos"));
    let gap = crate::ui_design::group_gap(ui);
    let footer = egui::Rect::from_min_max(
        egui::pos2(
            bounds.left() + gap,
            (title.bottom() + gap).min(bounds.bottom()),
        ),
        egui::pos2(
            (bounds.right() - gap).max(bounds.left() + gap),
            bounds.bottom(),
        ),
    );
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(footer)
            .layout(egui::Layout::top_down(egui::Align::Center)),
        |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(bounds));
            ui.weak(tr("empty-favorites-hint"));
            ui.add_space(gap);
            ui.button(tr("open-folder-2"))
        },
    )
    .inner
}

#[cfg(test)]
mod tests {
    #[test]
    fn floating_titles_drag_without_default_snapback_and_reopen_at_default() {
        let ctx = egui::Context::default();
        let id = egui::Id::unique("draggable-test");
        let default_rect =
            egui::Rect::from_min_size(egui::pos2(200.0, 150.0), egui::vec2(260.0, 160.0));
        let title = std::cell::Cell::new(egui::Rect::NOTHING);
        let render = |events: Vec<egui::Event>, shown: bool, bounds: egui::Vec2| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, bounds)),
                    events,
                    ..Default::default()
                },
                |_| {
                    if shown {
                        super::floating_area(&ctx, id, default_rect).show(&ctx, |ui| {
                            ui.set_min_size(default_rect.size());
                            let response = ui.heading("Movable title");
                            title.set(response.rect);
                            super::header_drag(ui, id, response.rect);
                            let _ = ui.button("Content action");
                        });
                    }
                },
            );
            out.textures_delta.clear();
        };
        let bounds = egui::vec2(1000.0, 800.0);
        for _ in 0..3 {
            render(vec![], true, bounds);
        }
        let start = title.get().center();
        let pointer = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        render(
            vec![egui::Event::PointerMoved(start), pointer(start, true)],
            true,
            bounds,
        );
        let end = start + egui::vec2(60.0, 40.0);
        render(vec![egui::Event::PointerMoved(end)], true, bounds);
        render(vec![pointer(end, false)], true, bounds);
        for _ in 0..3 {
            render(vec![], true, bounds);
        }
        let moved = egui::containers::AreaState::load(&ctx, id).unwrap().rect();
        assert!((moved.left() - 260.0).abs() < 1.0, "{moved:?}");
        assert!((moved.top() - 190.0).abs() < 1.0, "{moved:?}");
        render(vec![], true, egui::vec2(320.0, 240.0));
        let clamped = egui::containers::AreaState::load(&ctx, id).unwrap().rect();
        assert!(
            clamped.right() <= 320.0 && clamped.bottom() <= 240.0,
            "{clamped:?}"
        );
        render(vec![], false, bounds);
        render(vec![], false, bounds);
        render(vec![], true, bounds);
        let reopened = egui::containers::AreaState::load(&ctx, id).unwrap().rect();
        assert!((reopened.left() - default_rect.left()).abs() < 1.0);
        assert!((reopened.top() - default_rect.top()).abs() < 1.0);
    }

    use super::*;
    use crate::settings::{PaletteSource, Settings, ThemeMode};

    #[test]
    fn modal_header_drag_does_not_activate_close_or_body() {
        use std::cell::Cell;
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            for dpi in [1.0, 2.0] {
                let ctx = egui::Context::default();
                ctx.set_pixels_per_point(dpi);
                crate::theme::ThemeState::default().update(
                    &ctx,
                    &Settings {
                        theme_mode: mode,
                        ..Settings::default()
                    },
                    false,
                );
                let id = egui::Id::unique("test-real-modal-drag");
                let closed = Cell::new(0);
                let actions = Cell::new(0);
                let action_rect = Cell::new(egui::Rect::NOTHING);
                let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 800.0));
                let render = |events| {
                    let mut output = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(bounds),
                            events,
                            ..Default::default()
                        },
                        |ui| {
                            egui::Modal::new(id)
                                .area(centered_floating_area(
                                    ui.ctx(),
                                    id,
                                    egui::vec2(360.0, 200.0),
                                ))
                                .frame(dialog_frame(ui.ctx()))
                                .show(ui.ctx(), |ui| {
                                    ui.set_width(320.0);
                                    if dialog_header(ui, id, "Title").clicked() {
                                        closed.set(closed.get() + 1);
                                    }
                                    let response = ui.button("Body action");
                                    action_rect.set(response.rect);
                                    if response.clicked() {
                                        actions.set(actions.get() + 1);
                                    }
                                    dialog_footer(ui, |ui| {
                                        ui.label("Footer");
                                    });
                                });
                        },
                    );
                    output.textures_delta.clear();
                };
                let pointer = |pos, pressed| egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                for _ in 0..3 {
                    render(vec![]);
                }
                let original = ctx.memory(|m| m.area_rect(id)).unwrap();
                let (title, _) = ctx
                    .data(|d| d.get_temp::<(egui::Rect, egui::Rect)>(id.with("dialog-header-test")))
                    .unwrap();
                let start = title.center();
                let end = start + egui::vec2(60.0, 40.0);
                render(vec![egui::Event::PointerMoved(start), pointer(start, true)]);
                render(vec![egui::Event::PointerMoved(end)]);
                render(vec![pointer(end, false)]);
                for _ in 0..3 {
                    render(vec![]);
                }
                let moved = ctx.memory(|m| m.area_rect(id)).unwrap();
                assert!(
                    (moved.left() - original.left() - 60.0).abs() < 1.0
                        && (moved.top() - original.top() - 40.0).abs() < 1.0,
                    "{mode:?}/{dpi}: {original:?} -> {moved:?}"
                );
                assert_eq!((closed.get(), actions.get()), (0, 0));
                let action = action_rect.get().center();
                render(vec![
                    egui::Event::PointerMoved(action),
                    pointer(action, true),
                ]);
                render(vec![pointer(action, false)]);
                assert_eq!((closed.get(), actions.get()), (0, 1));
                assert_eq!(ctx.memory(|m| m.area_rect(id)).unwrap(), moved);
                let (_, close) = ctx
                    .data(|d| d.get_temp::<(egui::Rect, egui::Rect)>(id.with("dialog-header-test")))
                    .unwrap();
                let point = close.center();
                render(vec![egui::Event::PointerMoved(point), pointer(point, true)]);
                render(vec![pointer(point, false)]);
                assert_eq!((closed.get(), actions.get()), (1, 1));
                assert_eq!(ctx.memory(|m| m.area_rect(id)).unwrap(), moved);
            }
        }
    }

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
    fn text_input_keeps_native_editing_and_focus_ring_with_error_in_both_themes() {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            for size in [14.0, 24.0] {
                let ctx = egui::Context::default();
                crate::theme::ThemeState::default().update(
                    &ctx,
                    &Settings {
                        theme_mode: mode,
                        font_size: size,
                        ..Settings::default()
                    },
                    false,
                );
                let id = egui::Id::unique("focus-input");
                let mut value = String::new();
                let mut output = ctx.run_ui(Default::default(), |ui| {
                    ui.add(text_input(egui::TextEdit::singleline(&mut value).id(id)))
                        .request_focus();
                });
                output.textures_delta.clear();
                let mut focused = false;
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        events: vec![egui::Event::Text("x".into())],
                        ..Default::default()
                    },
                    |ui| {
                        let response =
                            ui.add(text_input(egui::TextEdit::singleline(&mut value).id(id)));
                        focused = response.has_focus();
                        ui.painter().rect_stroke(
                            response.rect.expand(2.0),
                            4.0,
                            egui::Stroke::new(1.5, egui::Color32::RED),
                            egui::StrokeKind::Outside,
                        );
                    },
                );
                let white = output.shapes.iter().any(|shape| matches!(&shape.shape,
                    egui::Shape::Rect(rect) if rect.stroke.color == egui::Color32::WHITE && rect.stroke.width == 1.5));
                output.textures_delta.clear();
                assert!(focused && white, "missing focus ring in {mode:?} at {size}");
                assert_eq!(value, "x");
            }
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
