use super::*;
use crate::localization::{format as trf, text as tr};

pub(super) const HEADER: f32 = 48.0;

fn detail_metadata_line(
    photo: &media::Photo,
    view: Option<&library::View>,
    displayed: Option<&std::path::Path>,
) -> String {
    use crate::date_format::short_date;
    let taken = photo
        .metadata
        .taken
        .and_then(|value| time::UtcDateTime::from_unix_timestamp(value).ok())
        .map(|date| short_date(date.date()));
    let modified = || {
        let nanos = photo
            .source_identity
            .modified_ns
            .as_ref()?
            .parse::<i128>()
            .ok()?;
        let utc = time::UtcDateTime::from_unix_timestamp_nanos(nanos).ok()?;
        Some(short_date(crate::date_format::local_datetime(utc).date()))
    };
    let mut pieces = Vec::new();
    if let Some(date) = taken.or_else(modified) {
        pieces.push(date);
    }
    pieces.push(format!(
        "{} × {} px",
        crate::number_format::integer(u64::from(photo.original[0])),
        crate::number_format::integer(u64::from(photo.original[1]))
    ));
    pieces.push(crate::number_format::file_size(photo.source_identity.len));
    if let Some(view) = view.filter(|v| {
        v.total > 0 && v.position < v.total && v.path.as_deref() == displayed && displayed.is_some()
    }) {
        pieces.push(format!(
            "{} / {}",
            crate::number_format::integer(view.position + 1),
            crate::number_format::integer(view.total)
        ));
    }
    pieces.join("  ·  ")
}

#[derive(Default)]
pub(super) struct HoverPanels {
    gallery_was_expanded: bool,
    pointer_at_gallery_exit: Option<egui::Pos2>,
    top: bool,
    info: bool,
    bottom: bool,
    strip: bool,
    top_until: f64,
    info_until: f64,
    bottom_until: f64,
    strip_until: f64,
    top_alpha: f32,
    info_alpha: f32,
    bottom_alpha: f32,
    strip_alpha: f32,
}

struct TopRevealZones {
    toolbar: egui::Rect,
    bubble_left: f32,
    bubble: Option<egui::Rect>,
    floating: bool,
}

impl TopRevealZones {
    fn at(
        &self,
        rect: egui::Rect,
        p: egui::Pos2,
        toolbar_open: bool,
        info_open: bool,
    ) -> (bool, bool) {
        if (!self.floating || toolbar_open) && self.toolbar.contains(p) {
            return (true, false);
        }
        if info_open && self.bubble.is_some_and(|bubble| bubble.contains(p)) {
            return (false, true);
        }
        if !self.floating {
            let below_header = p.y >= self.toolbar.bottom();
            let reveal_bottom = self.toolbar.bottom() + if info_open { 84.0 } else { 48.0 };
            return (
                false,
                below_header && p.y <= reveal_bottom && p.x >= self.bubble_left,
            );
        }

        // If both panels fit, split the free space between their facing edges.
        let boundary = (self.toolbar.right() + self.bubble_left) * 0.5;
        let top = p.x < boundary && p.y <= rect.top() + if toolbar_open { 84.0 } else { 32.0 };
        let narrow_window = self.toolbar.right() > self.bubble_left;
        let info_bottom = if narrow_window && toolbar_open {
            self.toolbar.bottom() + 32.0
        } else {
            rect.top() + if info_open { 84.0 } else { 32.0 }
        };
        (top, !top && p.x >= boundary && p.y <= info_bottom)
    }
}

impl HoverPanels {
    fn update(
        &mut self,
        rect: egui::Rect,
        pointer: Option<egui::Pos2>,
        dock_height: f32,
        top_zones: Option<&TopRevealZones>,
        keep_focused: bool,
        now: f64,
    ) {
        let inside = pointer.filter(|p| rect.contains(*p));
        let (top, info) = inside.zip(top_zones).map_or((false, false), |(p, zones)| {
            zones.at(rect, p, self.top, self.info)
        });
        let strip_top = (rect.bottom() - crate::gallery::STRIP_HEIGHT).max(rect.top());
        let dock_top = (strip_top - dock_height - 5.0).max(rect.top());
        let over_strip = inside.is_some_and(|p| p.y >= strip_top);
        let over_dock = inside.is_some_and(|p| p.y >= dock_top && p.y < strip_top);
        if top || keep_focused && self.top {
            self.top_until = now + 0.65;
        } else if info && !keep_focused {
            self.top_until = now;
        }
        if info || keep_focused && self.info {
            self.info_until = now + 0.65;
        } else if top && !keep_focused {
            self.info_until = now;
        }
        if over_dock || keep_focused && self.bottom {
            self.bottom_until = now + 0.65;
        } else if over_strip && !keep_focused {
            self.bottom_until = now;
        }
        if over_strip || keep_focused && self.strip {
            self.strip_until = now + 0.65;
        } else if over_dock && !keep_focused {
            self.strip_until = now;
        }
        self.top = now < self.top_until;
        self.info = now < self.info_until;
        self.bottom = now < self.bottom_until;
        self.strip = now < self.strip_until;
    }
}

pub(super) enum Icon {
    Play,
    Pause,
    Grid,
    Fullscreen,
    Star,
    Sliders,
    Folder,
    Slideshow,
    Info,
    Previous,
    Next,
    Fit,
    FitBetween,
    ActualSize,
    ZoomCustom,
    ZoomOut,
    ZoomIn,
    Rename,
    Move,
    Delete,
    Trash,
    Plus,
    Reset,
    Update,
    Rotate {
        clockwise: bool,
    },
    Crop,
    Copy,
    OpenWith,
    #[cfg(windows)]
    Share,
    Sort,
    Ascending,
    Descending,
    More,
}
fn shortcut_hint(ctx: &egui::Context, text: &str, action: crate::shortcuts::Action) -> String {
    let base = text.split(" · ").next().unwrap_or(text);
    let names = crate::shortcuts::bindings(&crate::shortcuts::current(ctx), &action)
        .iter()
        .map(crate::shortcuts::Binding::display)
        .collect::<Vec<_>>()
        .join(" / ");
    if names.is_empty() {
        base.to_owned()
    } else {
        format!("{base} · {names}")
    }
}
fn header_menu_item(
    ui: &mut egui::Ui,
    label: &str,
    action: crate::shortcuts::Action,
) -> egui::Response {
    let shortcuts = crate::shortcuts::bindings(&crate::shortcuts::current(ui.ctx()), &action)
        .iter()
        .map(crate::shortcuts::Binding::display)
        .collect::<Vec<_>>()
        .join(" / ");
    ui.add(egui::Button::new(label).shortcut_text(shortcuts))
}

fn header_label_width(ui: &egui::Ui, label: &str) -> f32 {
    let font = egui::FontId::proportional(crate::theme::font_size(ui.ctx(), 13.0));
    ui.painter()
        .layout_no_wrap(label.to_owned(), font, ui.visuals().text_color())
        .size()
        .x
}

fn header_icon_width(ui: &egui::Ui, label: &str) -> f32 {
    if label.is_empty() {
        34.0
    } else {
        39.0 + header_label_width(ui, label)
    }
}

fn header_visibility(ui: &egui::Ui, width: f32, title_width: f32) -> ([bool; 6], [bool; 6]) {
    let labels = [
        tr("active-folder"),
        tr("favorites"),
        tr("slideshow"),
        tr("gallery"),
        tr("full-screen"),
        tr("settings"),
    ];
    let mut visible = [true; 6];
    let mut show_labels = [true; 6];
    let gap = ui.spacing().item_spacing.x;
    let needed = |visible: &[bool; 6], show_labels: &[bool; 6]| {
        let buttons: f32 = labels
            .iter()
            .enumerate()
            .filter(|(index, _)| visible[*index])
            .map(|(index, label)| {
                header_icon_width(ui, if show_labels[index] { label } else { "" })
            })
            .sum();
        let group = visible[..3].iter().any(|shown| *shown);
        let groups = usize::from(group) + visible[3..].iter().filter(|shown| **shown).count() + 1;
        title_width
            + buttons
            + header_icon_width(ui, "")
            + (if group { 2.0 } else { 0.0 })
            + gap * groups as f32
            + 12.0
    };
    for index in [5, 4, 3, 2, 1, 0] {
        if needed(&visible, &show_labels) <= width {
            break;
        }
        show_labels[index] = false;
    }
    for index in [5, 4, 3, 2, 1, 0] {
        if needed(&visible, &show_labels) <= width {
            break;
        }
        visible[index] = false;
    }
    (visible, show_labels)
}

fn stable_header_button(
    ui: &mut egui::Ui,
    id: &'static str,
    icon: Icon,
    label: &str,
    help: &str,
    selected: bool,
    segment: bool,
) -> egui::Response {
    ui.scope_builder(
        egui::UiBuilder::new().scope_id(egui::Id::unique(("native-header-button", id))),
        |ui| icon_button_styled(ui, icon, label, help, selected, segment),
    )
    .inner
}
fn controls_restore_text(settings: &Settings, introductory: bool) -> String {
    let names = crate::shortcuts::bindings(&settings.shortcuts, &crate::shortcuts::Action::Overlay)
        .iter()
        .map(crate::shortcuts::Binding::display)
        .collect::<Vec<_>>()
        .join(" / ");
    if introductory {
        let mut text = tr("move-the-pointer-to-the-top-or-bottom").to_owned();
        if !names.is_empty() {
            text.push_str(&trf("or-press", &[("names", (names).to_string())]));
        }
        text
    } else if names.is_empty() {
        tr("controls").into()
    } else {
        trf("controls-2", &[("names", (names).to_string())])
    }
}
fn controls_restore_kind(settings: &Settings) -> Option<bool> {
    if settings.auto_reveal_panels {
        (!settings.controls_hint_learned).then_some(true)
    } else {
        settings.show_controls_button.then_some(false)
    }
}
fn icon_action(icon: &Icon, _selected: bool) -> Option<crate::shortcuts::Action> {
    use crate::shortcuts::Action;
    match icon {
        Icon::Info => Some(Action::PhotoInfo),
        Icon::Grid => Some(Action::Gallery),
        Icon::Fullscreen => Some(Action::Fullscreen),
        Icon::Sliders => Some(Action::Settings),
        Icon::Star => Some(Action::Favorite),
        Icon::Fit | Icon::FitBetween | Icon::ActualSize | Icon::ZoomCustom => {
            Some(Action::CycleImageScale)
        }
        Icon::Play | Icon::Pause => Some(Action::TogglePlayback),
        Icon::Previous => Some(Action::Previous),
        Icon::Next => Some(Action::Next),
        Icon::ZoomIn => Some(Action::ZoomIn),
        Icon::ZoomOut => Some(Action::ZoomOut),
        Icon::Rename => Some(Action::Rename),
        Icon::Move => Some(Action::Move),
        Icon::Delete => Some(Action::Delete),
        Icon::Rotate { clockwise: true } => Some(Action::RotateClockwise),
        Icon::Rotate { clockwise: false } => Some(Action::RotateCounterclockwise),
        Icon::Crop => Some(Action::Crop),
        Icon::Copy => Some(Action::Copy),
        _ => None,
    }
}
pub(super) fn icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    help: &str,
    selected: bool,
) -> egui::Response {
    icon_button_styled(ui, icon, label, help, selected, false)
}

fn icon_help(
    ctx: &egui::Context,
    action: Option<crate::shortcuts::Action>,
    label: &str,
    help: &str,
) -> (String, String) {
    let mut parts = help.split(" · ");
    let semantic = parts.next().unwrap_or(help);
    let hint = action
        .map(|action| {
            crate::shortcuts::bindings(&crate::shortcuts::current(ctx), &action)
                .iter()
                .map(crate::shortcuts::Binding::display)
                .collect::<Vec<_>>()
                .join(" / ")
        })
        .unwrap_or_default();
    let extra = if action.is_some() {
        parts.skip(1).collect::<Vec<_>>().join(" · ")
    } else {
        parts.collect::<Vec<_>>().join(" · ")
    };
    let combine = |values: &[&str]| {
        values
            .iter()
            .copied()
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    };
    let accessible = combine(&[semantic, &hint, &extra]);
    let tooltip = if label.is_empty() || !semantic.eq_ignore_ascii_case(label) {
        accessible.clone()
    } else {
        combine(&[&hint, &extra])
    };
    (accessible, tooltip)
}

pub(super) fn icon_button_styled(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    help: &str,
    selected: bool,
    source_segment: bool,
) -> egui::Response {
    let action = if source_segment {
        None
    } else {
        icon_action(&icon, selected)
    };
    let (accessible, tooltip) = icon_help(ui.ctx(), action, label, help);
    let font = egui::FontId::proportional(crate::theme::font_size(ui.ctx(), 13.0));
    let text =
        ui.painter()
            .layout_no_wrap(label.to_owned(), font.clone(), ui.visuals().text_color());
    let warning = matches!(icon, Icon::Update);
    let width = if warning {
        text.size().x + 20.0
    } else if label.is_empty() {
        34.0
    } else {
        39.0 + text.size().x
    };
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(width, (font.size + 8.0).max(32.0)),
        egui::Sense::click(),
    );
    response.widget_info(|| {
        if source_segment {
            egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, &accessible)
        } else {
            egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &accessible)
        }
    });
    let pressed = response.is_pointer_button_down_on();
    let hovered = response.hovered();
    let base = if warning {
        crate::theme::update_warning(ui.ctx())
    } else if source_segment && selected {
        ui.visuals().widgets.active.weak_bg_fill
    } else if source_segment {
        Color32::TRANSPARENT
    } else if selected && matches!(icon, Icon::Star) {
        Color32::from_rgb(54, 46, 24)
    } else if selected {
        crate::theme::accent(ui.ctx())
    } else {
        ui.visuals().widgets.inactive.weak_bg_fill
    };
    let fill = if (selected || warning) && (hovered || pressed) && response.enabled() {
        let tint = if warning {
            crate::theme::on_update_warning(ui.ctx())
        } else if source_segment {
            ui.visuals().text_color()
        } else if matches!(icon, Icon::Star) {
            Color32::from_rgb(255, 208, 64)
        } else {
            crate::theme::on_accent(ui.ctx())
        };
        blend_fill(base, tint, if pressed { 0.24 } else { 0.12 })
    } else if !selected && pressed && response.enabled() {
        ui.visuals().widgets.active.weak_bg_fill
    } else if !selected && hovered && response.enabled() {
        ui.visuals().widgets.hovered.weak_bg_fill
    } else {
        base
    };
    ui.painter()
        .rect_filled(rect, if source_segment { 10.0 } else { 8.0 }, fill);
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(1.0),
            8.0,
            egui::Stroke::new(1.5, Color32::WHITE),
            egui::StrokeKind::Inside,
        );
    }
    let color = if warning {
        crate::theme::on_update_warning(ui.ctx())
    } else if source_segment {
        ui.visuals().text_color()
    } else if selected && matches!(icon, Icon::Star) {
        Color32::from_rgb(255, 208, 64)
    } else if selected {
        crate::theme::on_accent(ui.ctx())
    } else {
        ui.visuals().text_color()
    };
    let color = if ui.is_enabled() {
        color
    } else {
        color.gamma_multiply(0.4)
    };
    let stroke = egui::Stroke::new(1.6, color);
    let c = egui::pos2(rect.left() + 17.0, rect.center().y);
    let p = ui.painter();
    match icon {
        Icon::Play => {
            p.add(egui::Shape::convex_polygon(
                vec![
                    c + egui::vec2(-4.0, -7.0),
                    c + egui::vec2(7.0, 0.0),
                    c + egui::vec2(-4.0, 7.0),
                ],
                color,
                egui::Stroke::NONE,
            ));
        }
        Icon::Pause => {
            for x in [-4.0, 4.0] {
                p.rect_filled(
                    egui::Rect::from_center_size(c + egui::vec2(x, 0.0), egui::vec2(3.0, 14.0)),
                    1.0,
                    color,
                );
            }
        }
        Icon::Grid => {
            for x in [-4.5, 4.5] {
                for y in [-4.5, 4.5] {
                    p.rect_stroke(
                        egui::Rect::from_center_size(c + egui::vec2(x, y), Vec2::splat(6.0)),
                        1.0,
                        stroke,
                        egui::StrokeKind::Inside,
                    );
                }
            }
        }
        Icon::Fullscreen => {
            for x in [-1.0, 1.0] {
                for y in [-1.0, 1.0] {
                    let a = c + egui::vec2(x * 7.0, y * 7.0);
                    p.line_segment([a, a - egui::vec2(x * 5.0, 0.0)], stroke);
                    p.line_segment([a, a - egui::vec2(0.0, y * 5.0)], stroke);
                }
            }
        }
        Icon::Star => {
            let points: Vec<_> = (0..10)
                .map(|i| {
                    let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
                    let r = if i % 2 == 0 { 8.0 } else { 3.5 };
                    c + egui::vec2(a.cos() * r, a.sin() * r)
                })
                .collect();
            if selected {
                for i in 0..points.len() {
                    p.add(egui::Shape::convex_polygon(
                        vec![c, points[i], points[(i + 1) % points.len()]],
                        color,
                        egui::Stroke::NONE,
                    ));
                }
            }
            p.add(egui::Shape::closed_line(points, stroke));
        }
        Icon::Folder => {
            let points = vec![
                c + egui::vec2(-8.0, -5.0),
                c + egui::vec2(-2.0, -5.0),
                c + egui::vec2(0.0, -2.0),
                c + egui::vec2(8.0, -2.0),
                c + egui::vec2(8.0, 6.0),
                c + egui::vec2(-8.0, 6.0),
            ];
            p.add(egui::Shape::closed_line(points, stroke));
        }
        Icon::Info => {
            p.circle_stroke(c, 7.0, stroke);
            p.text(
                c,
                egui::Align2::CENTER_CENTER,
                "i",
                egui::FontId::proportional(13.0),
                stroke.color,
            );
        }
        Icon::Slideshow => {
            p.rect_stroke(
                egui::Rect::from_center_size(c, egui::vec2(17.0, 13.0)),
                1.0,
                stroke,
                egui::StrokeKind::Inside,
            );
            p.add(egui::Shape::convex_polygon(
                vec![
                    c + egui::vec2(-2.0, -4.0),
                    c + egui::vec2(4.0, 0.0),
                    c + egui::vec2(-2.0, 4.0),
                ],
                color,
                egui::Stroke::NONE,
            ));
        }
        Icon::Previous | Icon::Next => {
            let d = if matches!(icon, Icon::Previous) {
                -1.0
            } else {
                1.0
            };
            p.line_segment(
                [c + egui::vec2(-d * 4.0, -7.0), c + egui::vec2(d * 3.0, 0.0)],
                stroke,
            );
            p.line_segment(
                [c + egui::vec2(d * 3.0, 0.0), c + egui::vec2(-d * 4.0, 7.0)],
                stroke,
            );
        }
        Icon::Fit => {
            p.rect_stroke(
                egui::Rect::from_center_size(c, egui::vec2(17.0, 13.0)),
                1.0,
                stroke,
                egui::StrokeKind::Inside,
            );
            for d in [-1.0, 1.0] {
                p.line_segment(
                    [c + egui::vec2(d * 3.0, 0.0), c + egui::vec2(d * 7.0, 0.0)],
                    stroke,
                );
                p.line_segment(
                    [c + egui::vec2(d * 7.0, 0.0), c + egui::vec2(d * 5.0, -2.0)],
                    stroke,
                );
                p.line_segment(
                    [c + egui::vec2(d * 7.0, 0.0), c + egui::vec2(d * 5.0, 2.0)],
                    stroke,
                );
            }
        }
        Icon::FitBetween => {
            for y in [-7.0, 7.0] {
                p.line_segment([c + egui::vec2(-8.0, y), c + egui::vec2(8.0, y)], stroke);
            }
            p.rect_stroke(
                egui::Rect::from_center_size(c, egui::vec2(13.0, 7.0)),
                1.0,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        Icon::ActualSize => {
            p.text(
                c,
                egui::Align2::CENTER_CENTER,
                "1:1",
                egui::FontId::proportional(11.0),
                color,
            );
        }
        Icon::ZoomCustom => {
            p.circle_stroke(c + egui::vec2(-2.0, -2.0), 5.5, stroke);
            p.line_segment([c + egui::vec2(2.0, 2.0), c + egui::vec2(7.0, 7.0)], stroke);
        }
        Icon::ZoomOut | Icon::ZoomIn => {
            p.circle_stroke(c + egui::vec2(-2.0, -2.0), 5.5, stroke);
            p.line_segment([c + egui::vec2(2.0, 2.0), c + egui::vec2(7.0, 7.0)], stroke);
            p.line_segment(
                [c + egui::vec2(-5.0, -2.0), c + egui::vec2(1.0, -2.0)],
                stroke,
            );
            if matches!(icon, Icon::ZoomIn) {
                p.line_segment(
                    [c + egui::vec2(-2.0, -5.0), c + egui::vec2(-2.0, 1.0)],
                    stroke,
                );
            }
        }
        Icon::Rename => {
            p.line_segment(
                [c + egui::vec2(-6.0, 6.0), c + egui::vec2(5.0, -5.0)],
                egui::Stroke::new(3.0, color),
            );
            p.line_segment(
                [c + egui::vec2(-7.0, 8.0), c + egui::vec2(-5.0, 4.0)],
                stroke,
            );
        }
        Icon::Move => crate::widgets::paint_move_photo_icon(p, c, stroke),
        #[cfg(windows)]
        Icon::Share => {
            let point = |x, y| c + egui::vec2(x, y);
            let top = point(0.0, -7.0);
            p.line_segment([top, point(0.0, 3.0)], stroke);
            p.add(egui::Shape::line(
                vec![point(-3.5, -3.5), top, point(3.5, -3.5)],
                stroke,
            ));
            p.add(egui::Shape::line(
                vec![
                    point(-6.0, 0.0),
                    point(-6.0, 7.0),
                    point(6.0, 7.0),
                    point(6.0, 0.0),
                ],
                stroke,
            ));
        }
        Icon::OpenWith => {
            let point = |x, y| c + egui::vec2(x, y);
            p.add(egui::Shape::line(
                vec![
                    point(-2.0, -6.0),
                    point(-7.0, -6.0),
                    point(-7.0, 7.0),
                    point(6.0, 7.0),
                    point(6.0, 2.0),
                ],
                stroke,
            ));
            let tip = point(7.0, -7.0);
            p.add(egui::Shape::line(
                vec![point(1.0, -7.0), tip, point(7.0, -1.0)],
                stroke,
            ));
            p.add(egui::Shape::line(vec![point(-1.0, 1.0), tip], stroke));
        }
        Icon::Delete | Icon::Trash => {
            p.rect_stroke(
                egui::Rect::from_min_size(c + egui::vec2(-5.0, -4.0), egui::vec2(10.0, 11.0)),
                1.0,
                stroke,
                egui::StrokeKind::Inside,
            );
            p.line_segment(
                [c + egui::vec2(-7.0, -6.0), c + egui::vec2(7.0, -6.0)],
                stroke,
            );
            p.line_segment(
                [c + egui::vec2(-3.0, -8.0), c + egui::vec2(3.0, -8.0)],
                stroke,
            );
        }
        Icon::Plus => {
            p.line_segment(
                [c + egui::vec2(-6.0, 0.0), c + egui::vec2(6.0, 0.0)],
                stroke,
            );
            p.line_segment(
                [c + egui::vec2(0.0, -6.0), c + egui::vec2(0.0, 6.0)],
                stroke,
            );
        }
        Icon::Update => {}
        Icon::Reset | Icon::Rotate { .. } => {
            // The original arrow points counterclockwise. Mirror the entire
            // shape so the arc and its arrowhead always stay aligned.
            let x = if matches!(icon, Icon::Rotate { clockwise: true }) {
                -1.0
            } else {
                1.0
            };
            let point = |dx, dy| c + egui::vec2(x * dx, dy);
            let points: Vec<_> = (0..=12)
                .map(|i| {
                    let a = -2.5 + i as f32 * 4.7 / 12.0;
                    point(a.cos() * 7.0, a.sin() * 7.0)
                })
                .collect();
            p.add(egui::Shape::line(points, stroke));
            p.line_segment([point(-7.0, -8.0), point(-7.0, -3.0)], stroke);
            p.line_segment([point(-7.0, -3.0), point(-2.0, -3.0)], stroke);
        }
        Icon::Crop => {
            p.line_segment(
                [c + egui::vec2(-5.0, -8.0), c + egui::vec2(-5.0, 5.0)],
                stroke,
            );
            p.line_segment(
                [c + egui::vec2(-8.0, 5.0), c + egui::vec2(5.0, 5.0)],
                stroke,
            );
            p.line_segment(
                [c + egui::vec2(-5.0, -5.0), c + egui::vec2(5.0, -5.0)],
                stroke,
            );
            p.line_segment(
                [c + egui::vec2(5.0, -5.0), c + egui::vec2(5.0, 8.0)],
                stroke,
            );
            p.line_segment([c + egui::vec2(5.0, 5.0), c + egui::vec2(8.0, 5.0)], stroke);
        }
        Icon::Copy => {
            p.rect_stroke(
                egui::Rect::from_min_size(c + egui::vec2(-6.0, -7.0), egui::vec2(10.0, 12.0)),
                1.0,
                stroke,
                egui::StrokeKind::Inside,
            );
            p.line_segment(
                [c + egui::vec2(-3.0, 7.0), c + egui::vec2(7.0, 7.0)],
                stroke,
            );
            p.line_segment(
                [c + egui::vec2(7.0, 7.0), c + egui::vec2(7.0, -4.0)],
                stroke,
            );
        }
        Icon::Sort => {
            for (y, width) in [(-5.0, 14.0), (0.0, 10.0), (5.0, 6.0)] {
                p.line_segment(
                    [c + egui::vec2(-7.0, y), c + egui::vec2(-7.0 + width, y)],
                    stroke,
                );
            }
        }
        Icon::Ascending | Icon::Descending => {
            let d = if matches!(icon, Icon::Ascending) {
                -1.0
            } else {
                1.0
            };
            p.line_segment(
                [c + egui::vec2(0.0, -7.0), c + egui::vec2(0.0, 7.0)],
                stroke,
            );
            p.line_segment(
                [c + egui::vec2(0.0, d * 7.0), c + egui::vec2(-4.0, d * 3.0)],
                stroke,
            );
            p.line_segment(
                [c + egui::vec2(0.0, d * 7.0), c + egui::vec2(4.0, d * 3.0)],
                stroke,
            );
        }
        Icon::Sliders => {
            for (y, x) in [(-6.0, -3.0), (0.0, 4.0), (6.0, -1.0)] {
                p.line_segment([c + egui::vec2(-8.0, y), c + egui::vec2(8.0, y)], stroke);
                p.circle_filled(c + egui::vec2(x, y), 2.6, color);
            }
        }
        Icon::More => crate::widgets::paint_more_icon(p, c, color, 1.0),
    }
    if !label.is_empty() {
        let left = if warning {
            rect.center().x - text.size().x / 2.0
        } else {
            rect.left() + 32.0
        };
        let pos = egui::pos2(left, rect.center().y - text.size().y / 2.0);
        if warning {
            p.galley_with_override_text_color(pos, text, color);
        } else {
            p.galley(pos, text, color);
        }
    }
    if ui.layer_id().id == egui::Id::unique("photo-dock") {
        crate::keyboard_navigation::register(
            ui.ctx(),
            crate::keyboard_navigation::PHOTO,
            1,
            true,
            &response,
        );
    }
    if tooltip.is_empty() {
        response
    } else {
        response.on_hover_text(tooltip)
    }
}

fn blend_fill(base: Color32, tint: Color32, amount: f32) -> Color32 {
    let mix = |a: u8, b: u8| (f32::from(a) * (1.0 - amount) + f32::from(b) * amount).round() as u8;
    Color32::from_rgba_unmultiplied(
        mix(base.r(), tint.r()),
        mix(base.g(), tint.g()),
        mix(base.b(), tint.b()),
        base.a(),
    )
}

fn app_icon(ui: &mut egui::Ui) {
    let id = egui::Id::unique("header-app-icon");
    let texture = ui
        .ctx()
        .data_mut(|data| data.get_temp::<egui::TextureHandle>(id));
    let texture = texture.unwrap_or_else(|| {
        let image = image::load_from_memory(include_bytes!("../../assets/icons/app-caption.png"))
            .expect("bundled application icon must be valid")
            .to_rgba8();
        let size = [image.width() as usize, image.height() as usize];
        let image = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
        let texture = ui
            .ctx()
            .load_texture("header-app-icon", image, egui::TextureOptions::LINEAR);
        ui.ctx()
            .data_mut(|data| data.insert_temp(id, texture.clone()));
        texture
    });
    ui.add(egui::Image::new((texture.id(), egui::vec2(20.0, 20.0))));
}

#[derive(Clone, Copy)]
enum CaptionIcon {
    Minimize,
    Maximize,
    Restore,
    Close,
}
fn drag_window(response: &egui::Response) {
    if response.drag_started_by(egui::PointerButton::Primary) {
        response
            .ctx
            .send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    if response.double_clicked_by(egui::PointerButton::Primary) {
        let maximized = response
            .ctx
            .input(|input| input.viewport().maximized.unwrap_or(false));
        response
            .ctx
            .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
    }
}

fn caption_button(ui: &mut egui::Ui, icon: CaptionIcon, help: &str) -> egui::Response {
    let help = if matches!(icon, CaptionIcon::Close) {
        shortcut_hint(ui.ctx(), help, crate::shortcuts::Action::Close)
    } else {
        help.to_owned()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(46.0, 36.0), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &help));
    if response.hovered() || response.is_pointer_button_down_on() || response.has_focus() {
        let fill = if matches!(icon, CaptionIcon::Close) {
            Color32::from_rgb(196, 43, 28)
        } else {
            ui.visuals().widgets.hovered.bg_fill
        };
        ui.painter().rect_filled(rect, 0.0, fill);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(1.0),
            0.0,
            egui::Stroke::new(1.5, Color32::WHITE),
            egui::StrokeKind::Inside,
        );
    }
    let p = ui.painter();
    let c = rect.center();
    let stroke = egui::Stroke::new(1.0, ui.visuals().text_color());
    match icon {
        CaptionIcon::Minimize => {
            p.line_segment(
                [c + egui::vec2(-5.0, 0.0), c + egui::vec2(5.0, 0.0)],
                stroke,
            );
        }
        CaptionIcon::Maximize => {
            p.rect_stroke(
                egui::Rect::from_center_size(c, egui::vec2(10.0, 10.0)),
                0.0,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        CaptionIcon::Restore => {
            p.line_segment(
                [c + egui::vec2(-2.0, -5.0), c + egui::vec2(5.0, -5.0)],
                stroke,
            );
            p.line_segment(
                [c + egui::vec2(5.0, -5.0), c + egui::vec2(5.0, 2.0)],
                stroke,
            );
            p.rect_stroke(
                egui::Rect::from_min_size(c + egui::vec2(-5.0, -2.0), egui::vec2(8.0, 8.0)),
                0.0,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        CaptionIcon::Close => {
            p.line_segment(
                [c + egui::vec2(-5.0, -5.0), c + egui::vec2(5.0, 5.0)],
                stroke,
            );
            p.line_segment(
                [c + egui::vec2(5.0, -5.0), c + egui::vec2(-5.0, 5.0)],
                stroke,
            );
        }
    }
    response.on_hover_text(help)
}

fn floating_header_natural_width(ctx: &egui::Context) -> f32 {
    let font = egui::FontId::proportional(crate::theme::font_size(ctx, 13.0));
    let natural: f32 = [
        tr("active-folder"),
        tr("favorites"),
        tr("slideshow"),
        tr("gallery"),
        tr("full-screen"),
        tr("settings"),
    ]
    .iter()
    .map(|label| {
        39.0 + ctx.fonts_mut(|fonts| {
            fonts
                .layout_no_wrap((*label).to_owned(), font.clone(), Color32::WHITE)
                .size()
                .x
        })
    })
    .sum();
    natural + 34.0 + 2.0 + 12.0 + 12.0 + 7.0 * ctx.global_style().spacing.item_spacing.x
}
fn floating_header_width(ctx: &egui::Context, rect: egui::Rect) -> f32 {
    let measured = ctx
        .data(|data| {
            let previous_width =
                data.get_temp::<f32>(egui::Id::unique("floating-header-viewport-width"));
            (previous_width == Some(rect.width()))
                .then(|| data.get_temp::<f32>(egui::Id::unique("floating-header-content-width")))
                .flatten()
        })
        .unwrap_or_else(|| floating_header_natural_width(ctx));
    measured.min((rect.width() - 24.0).max(0.0))
}

pub(super) fn header_has_focus(ctx: &egui::Context) -> bool {
    let Some(focused) = ctx.memory(|memory| memory.focused()) else {
        return false;
    };
    ctx.data(|data| {
        data.get_temp::<Vec<egui::Id>>(egui::Id::unique("header-keyboard-buttons"))
            .is_some_and(|ids| ids.contains(&focused))
    })
}

fn focus_header_buttons(ctx: &egui::Context, buttons: &[egui::Response]) -> bool {
    for response in buttons {
        crate::keyboard_navigation::register(
            ctx,
            crate::keyboard_navigation::PHOTO,
            0,
            true,
            response,
        );
    }
    let pending = ctx.data_mut(|data| {
        let id = egui::Id::unique("keyboard-header-focus-pending");
        data.get_temp::<bool>(id).unwrap_or(false)
    });
    if pending && let Some(first) = buttons.iter().find(|response| response.enabled()) {
        first.request_focus();
        ctx.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
        ctx.data_mut(|data| data.remove::<bool>(egui::Id::unique("keyboard-header-focus-pending")));
    } else if pending {
        ctx.request_repaint();
    }
    ctx.data_mut(|data| {
        data.insert_temp(
            egui::Id::unique("header-keyboard-buttons"),
            buttons.iter().map(|button| button.id).collect::<Vec<_>>(),
        );
    });
    let Some(current) = buttons.iter().position(egui::Response::has_focus) else {
        return false;
    };
    if egui::Popup::is_any_open(ctx) {
        ctx.memory_mut(|memory| {
            memory.set_focus_lock_filter(buttons[current].id, egui::EventFilter::default())
        });
        return false;
    }
    ctx.memory_mut(|memory| {
        memory.set_focus_lock_filter(
            buttons[current].id,
            egui::EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                tab: true,
                ..Default::default()
            },
        );
    });
    let direction = ctx.input_mut(|input| {
        if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft) {
            -1
        } else if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight) {
            1
        } else {
            0
        }
    });
    if direction == 0 {
        return false;
    }
    let next = (current as isize + direction).rem_euclid(buttons.len() as isize) as usize;
    buttons[next].request_focus();
    ctx.memory_mut(|memory| {
        // The destination's lock filter takes effect only after it has held focus
        // for a pass. Cancel egui's pending spatial move in this pass as well.
        memory.move_focus(egui::FocusDirection::None);
        memory.set_focus_lock_filter(
            buttons[next].id,
            egui::EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                tab: true,
                ..Default::default()
            },
        );
    });
    true
}

impl Viewer {
    pub(super) fn focus_controls_from_keyboard(&mut self, ctx: &egui::Context) {
        self.ui_keyboard_focus = true;
        let time = ctx.input(|input| input.time);
        self.hover_panels.top = true;
        self.hover_panels.bottom = true;
        self.hover_panels.top_until = time + 1.0;
        self.hover_panels.bottom_until = time + 1.0;
        ctx.data_mut(|data| {
            data.insert_temp(egui::Id::unique("keyboard-header-focus-pending"), true)
        });
        ctx.request_repaint();
    }
    pub(super) fn uses_floating_header(&self) -> bool {
        self.config.fullscreen || !cfg!(windows)
    }

    pub(super) fn window_header_height(&self, ctx: &egui::Context) -> f32 {
        if self.uses_floating_header() {
            return 0.0;
        }
        if self.crop_session.is_none() {
            return HEADER;
        }
        let style = ctx.global_style();
        let font = egui::TextStyle::Button.resolve(&style);
        let row =
            ctx.fonts_mut(|fonts| fonts.row_height(&font)) + 2.0 * style.spacing.button_padding.y;
        HEADER
            .max(row.max(style.spacing.interact_size.y) + 12.0)
            .ceil()
    }
    pub(super) fn acknowledge_controls_hint(&mut self) {
        if !self.config.controls_hint_learned && !self.association_onboarding_visible() {
            self.config.controls_hint_learned = true;
            self.save();
        }
    }

    pub(super) fn controls_restore_button(&mut self, ctx: &egui::Context, below_snackbar: f32) {
        let Some(introductory) = controls_restore_kind(&self.config) else {
            return;
        };
        if (introductory && self.photo_in_flight)
            || !(self.dialog != Dialog::None || self.restore_button_ready(ctx))
        {
            return;
        }
        if !self.restore_marked {
            crate::startup_profile::mark("first_ui_restore_paint");
            self.restore_marked = true;
        }
        let text = controls_restore_text(&self.config, introductory);
        egui::Area::new(egui::Id::unique("restore-ui"))
            .anchor(
                egui::Align2::LEFT_TOP,
                [
                    16.0,
                    (if self.uses_floating_header() {
                        16.0_f32
                    } else {
                        64.0_f32
                    })
                    .max(below_snackbar),
                ],
            )
            .show(ctx, |ui| {
                ui.set_max_width((ctx.content_rect().width() - 32.0).clamp(100.0, 620.0));
                ui.spacing_mut().button_padding = egui::vec2(10.0, 7.0);
                ui.spacing_mut().interact_size.y = 0.0;
                let label = if introductory {
                    RichText::new(text)
                } else {
                    RichText::new(text).small()
                };
                let response = ui.add(egui::Button::new(label).wrap());
                if response.clicked() {
                    self.set_pinned_controls(true);
                    self.acknowledge_controls_hint();
                }
                if !self.config.auto_reveal_panels {
                    crate::menu_navigation::context_menu(&response, |ui, menu| {
                        if menu.item(ui.button(tr("hide"))).clicked() {
                            self.config.show_controls_button = false;
                            self.save();
                            ui.close();
                        }
                    });
                }
            });
    }
    pub(super) fn choose_collection(&mut self, context: crate::gallery::Context) {
        self.ui_collection = context;
        self.playing = false;
        if context != crate::gallery::Context::Slideshow {
            self.overlay = true;
        }
        let grid = self.gallery.expanded;
        match context {
            crate::gallery::Context::Slideshow => {
                if self.collection_active && self.view.as_ref().is_some_and(|v| v.mixed) {
                    self.gallery_expand();
                } else {
                    self.gallery.expanded = true;
                    self.gallery_reset(context);
                }
                self.dialog = Dialog::Slideshow;
                self.refresh_source_progress();
            }
            crate::gallery::Context::Favorites => {
                self.content_requested = true;
                self.collection_active = false;
                crate::favorites_metadata::refresh_async(
                    self.favorites.clone(),
                    self.policy.clone(),
                );
                let unlocked = self
                    .policy
                    .read()
                    .is_ok_and(|p| p.unlocked || p.folders.is_empty());
                let deferred_locked = !grid && !unlocked;
                if grid || !unlocked {
                    // Ignore old asynchronous library and photo results without clearing
                    // the photo already on the canvas.
                    self.generation = self.generation.wrapping_add(1);
                    self.library
                        .cancel
                        .store(true, std::sync::atomic::Ordering::Relaxed);
                    self.photo_request = self.photo_request.wrapping_add(1);
                    self.photo_in_flight = false;
                    self.pending_prefetch.clear();
                    self.path = self.displayed_path.clone();
                    self.busy = false;
                    self.gallery_dirty = false;
                    self.loading_started = None;
                    self.planned_navigation = None;
                    self.gallery_open_pending = false;
                    if deferred_locked {
                        self.status = tr("select-a-favorite-photo").into();
                    }
                }
                self.gallery_reset(context);
                self.gallery.expanded = grid || deferred_locked;
                if !grid && unlocked {
                    if let Some(query) = self.gallery.favorite_database_query() {
                        self.command(Command::FavoritesInOrder(query, None));
                    } else {
                        self.command(Command::Favorites(self.favorites.clone()));
                    }
                }
            }
            _ => {
                self.collection_active = false;
                if let Some(folder) = self
                    .path
                    .as_ref()
                    .and_then(|p| p.parent())
                    .map(PathBuf::from)
                {
                    self.open_active_folder(folder, self.path.clone());
                }
                self.gallery_reset(crate::gallery::Context::Folder);
                self.gallery.expanded = grid;
            }
        }
    }
    pub(super) fn update_hover_panels(&mut self, ctx: &egui::Context, rect: egui::Rect) {
        let left_gallery = self.hover_panels.gallery_was_expanded && !self.gallery.expanded;
        self.hover_panels.gallery_was_expanded = self.gallery.expanded;
        let pointer_pos = ctx.input(|i| i.pointer.hover_pos());
        if left_gallery {
            // The gallery shows controls independently of H. A cursor left at
            // its edge should reveal detail controls only after moving again.
            self.hover_panels.pointer_at_gallery_exit = pointer_pos;
        } else if self.hover_panels.pointer_at_gallery_exit != pointer_pos {
            self.hover_panels.pointer_at_gallery_exit = None;
        }
        if ctx.input(|i| i.pointer.any_pressed()) {
            self.ui_keyboard_focus = false;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Tab) || i.key_pressed(egui::Key::F6)) {
            self.ui_keyboard_focus = true;
        }
        if !self.config.auto_reveal_panels || self.crop_session.is_some() || self.gallery.expanded {
            self.hover_panels.top = false;
            self.hover_panels.info = false;
            self.hover_panels.bottom = false;
            self.hover_panels.strip = false;
            self.hover_panels.top_until = 0.0;
            self.hover_panels.info_until = 0.0;
            self.hover_panels.bottom_until = 0.0;
            self.hover_panels.strip_until = 0.0;
        } else {
            let focused = ctx.text_edit_focused()
                || self.ui_keyboard_focus && ctx.memory(|m| m.focused().is_some());
            let style = ctx.global_style();
            let fallback_height = style.spacing.interact_size.y.max(
                style.text_styles[&egui::TextStyle::Button].size
                    + 2.0 * style.spacing.button_padding.y,
            ) + 12.0;
            let dock_height = self
                .dock_rect
                .map_or(fallback_height, |r| r.height().max(fallback_height));
            let now = ctx.input(|i| i.time);
            let popup_open = egui::Popup::is_any_open(ctx);
            let modal_open = self.settings_recovery.is_some()
                || self.dialog.is_unlock()
                || ctx.memory(|m| m.top_modal_layer().is_some());
            let pointer = pointer_pos.filter(|pos| {
                !self.cursor_hidden()
                    && !popup_open
                    && !modal_open
                    && self.hover_panels.pointer_at_gallery_exit != Some(*pos)
                    && if self.dialog.has_side_panel() {
                        self.recent_side_panel_rect(ctx)
                            .is_some_and(|panel| !panel.contains(*pos))
                    } else {
                        self.dialog == Dialog::None
                    }
            });
            let keep_focused =
                self.dialog == Dialog::None && !modal_open && (focused || popup_open);
            let zones = pointer.and_then(|p| {
                let bubble = if self.hover_panels.info {
                    let pass = ctx.cumulative_pass_nr();
                    ctx.data(|d| {
                        d.get_temp::<(u64, egui::Rect)>(egui::Id::unique("settings-metadata-rect"))
                    })
                    .filter(|(paint_pass, _)| pass.saturating_sub(*paint_pass) <= 1)
                    .map(|(_, rect)| rect)
                } else {
                    None
                };
                if p.y > rect.top() + 160.0 && !bubble.is_some_and(|bubble| bubble.contains(p)) {
                    return None;
                }
                // The bubble can be hidden when determining its reveal zone.
                let bubble_left = self.displayed_path.as_deref().map_or(rect.right(), |path| {
                    let (_, _, width) = self.photo_bubble_content(ctx, rect, path);
                    rect.right() - 18.0 - (width + 20.0)
                });
                Some(TopRevealZones {
                    toolbar: self.header_bounds(ctx, rect),
                    bubble_left,
                    bubble,
                    floating: self.uses_floating_header(),
                })
            });
            self.hover_panels.update(
                rect,
                pointer,
                dock_height,
                zones.as_ref(),
                keep_focused,
                now,
            );
            if !self.config.controls_hint_learned
                && !self.photo_in_flight
                && self.dialog == Dialog::None
                && !self.gallery.expanded
                && self.restore_button_ready(ctx)
                && pointer.is_some_and(|p| {
                    rect.contains(p)
                        && ((p.y <= rect.top() + 32.0
                            && (self.hover_panels.top || self.hover_panels.info))
                            || (p.y >= rect.bottom() - 32.0 && self.hover_panels.strip))
                })
            {
                self.acknowledge_controls_hint();
            }
            for deadline in [
                self.hover_panels.top_until,
                self.hover_panels.info_until,
                self.hover_panels.bottom_until,
                self.hover_panels.strip_until,
            ] {
                if deadline > now {
                    ctx.request_repaint_after(Duration::from_secs_f64(deadline - now));
                }
            }
        }
        // Gallery opacity is not the starting point for the detail view.
        let duration = if self.config.reduce_motion || left_gallery {
            0.0
        } else {
            ctx.global_style().animation_time
        };
        self.hover_panels.top_alpha = ctx.animate_value_with_time(
            egui::Id::unique("top-controls-opacity"),
            if self.top_controls_visible() {
                1.0
            } else {
                0.0
            },
            duration,
        );
        self.hover_panels.info_alpha = ctx.animate_value_with_time(
            egui::Id::unique("info-controls-opacity"),
            if self.info_controls_visible() {
                1.0
            } else {
                0.0
            },
            duration,
        );
        self.hover_panels.bottom_alpha = ctx.animate_value_with_time(
            egui::Id::unique("bottom-controls-opacity"),
            if self.bottom_controls_visible() {
                1.0
            } else {
                0.0
            },
            duration,
        );
        self.hover_panels.strip_alpha = ctx.animate_value_with_time(
            egui::Id::unique("strip-controls-opacity"),
            if self.strip_controls_visible() {
                1.0
            } else {
                0.0
            },
            duration,
        );
    }
    pub(super) fn strip_controls_visible(&self) -> bool {
        self.overlay
            || self.gallery.expanded
            || self.dialog.reveals_photo_controls()
            || self.hover_panels.strip
    }
    pub(super) fn strip_controls_alpha(&self) -> f32 {
        self.hover_panels.strip_alpha * self.gallery_detail_alpha()
    }
    pub(super) fn top_controls_visible(&self) -> bool {
        self.overlay
            || !self.content_requested
            || self.gallery.expanded
            || self.dialog.reveals_photo_controls()
            || self.hover_panels.top
    }
    fn info_controls_visible(&self) -> bool {
        self.overlay
            || self.gallery.expanded
            || self.dialog.reveals_photo_controls()
            || self.hover_panels.info
    }
    pub(super) fn bottom_controls_visible(&self) -> bool {
        self.overlay
            || self.gallery.expanded
            || self.dialog.reveals_photo_controls()
            || self.hover_panels.bottom
    }
    pub(super) fn any_controls_visible(&self) -> bool {
        self.top_controls_visible()
            || self.info_controls_visible()
            || self.bottom_controls_visible()
            || self.strip_controls_visible()
    }
    pub(super) fn top_controls_alpha(&self) -> f32 {
        self.hover_panels.top_alpha
    }
    pub(super) fn bottom_controls_alpha(&self) -> f32 {
        self.hover_panels.bottom_alpha * self.gallery_detail_alpha()
    }
    pub(super) fn controls_painting(&self) -> bool {
        self.top_controls_alpha() > 0.0
            || self.hover_panels.info_alpha > 0.0
            || self.bottom_controls_alpha() > 0.0
            || self.strip_controls_alpha() > 0.0
    }
    fn header_bounds(&self, ctx: &egui::Context, rect: egui::Rect) -> egui::Rect {
        let floating = self.uses_floating_header();
        egui::Rect::from_min_size(
            rect.min
                + if floating {
                    egui::vec2(12.0, 12.0)
                } else {
                    Vec2::ZERO
                },
            egui::vec2(
                if floating {
                    floating_header_width(ctx, rect)
                } else {
                    rect.width()
                },
                if floating {
                    HEADER
                } else {
                    self.window_header_height(ctx)
                },
            ),
        )
    }
    pub(super) fn native_header(&mut self, ctx: &egui::Context, rect: egui::Rect, controls: bool) {
        let floating = self.uses_floating_header();
        if floating && !controls {
            return;
        }
        let full = self.config.fullscreen;
        let custom_caption = !floating;
        let header = self.header_bounds(ctx, rect);
        let alpha = if floating {
            self.top_controls_alpha()
        } else {
            1.0
        };
        egui::Area::new(egui::Id::unique("native-header"))
            .fade_in(false)
            .order(egui::Order::Foreground)
            // The header already has explicit viewport-bounded dimensions;
            // do not let a cached wider Area shift it during window resize.
            .constrain(false)
            .fixed_pos(header.min)
            .show(ctx, |ui| {
                ui.multiply_opacity(alpha);
                ui.set_min_size(header.size());
                ui.set_max_size(header.size());
                if floating {
                    self.glass_background(ui, header);
                } else {
                    self.glass_background_with_radius(ui, header, 0);
                }
                if custom_caption {
                    let drag = ui.interact(
                        header,
                        egui::Id::unique("window-drag"),
                        egui::Sense::click_and_drag(),
                    );
                    drag_window(&drag);
                }
                egui::Frame::new().inner_margin(6).show(ui, |ui| {
                    ui.set_min_width(header.width() - 12.0);
                    ui.horizontal_centered(|ui| {
                        let mut header_buttons = Vec::new();
                        let controls_width = if floating {
                            (rect.width() - 24.0 - 12.0).max(0.0)
                        } else {
                            (header.width() - 12.0 - 150.0).max(0.0)
                        };
                        let title_text_width = if !custom_caption { 0.0 } else {
                            let font = egui::FontId::proportional(crate::theme::font_size(ctx, 12.0));
                            let natural = ui.painter().layout_no_wrap(crate::identity::app().display_name.as_str().into(), font.clone(), ui.visuals().text_color()).size().x;
                            let limit = if controls { (controls_width - 20.0 - 34.0 - 3.0 * ui.spacing().item_spacing.x - 8.0).max(0.0) } else { natural };
                            let ellipsis = ui.painter().layout_no_wrap("…".into(), font, ui.visuals().text_color()).size().x;
                            if limit < ellipsis { 0.0 } else { natural.min(limit) }
                        };
                        let title_width = if !custom_caption { 0.0 } else { 20.0 + title_text_width + 2.0 * ui.spacing().item_spacing.x + 8.0 };
                        let update_available = controls && self.updates.release.is_some();
                        let update_title = tr("update-available");
                        let update_space = controls_width - title_width - header_icon_width(ui, "") - 20.0;
                        let update_button_width = header_label_width(ui, update_title) + 20.0;
                        let update_in_toolbar = update_available && update_space >= update_button_width;
                        let update_width = if update_in_toolbar {
                            update_button_width + ui.spacing().item_spacing.x
                        } else { 0.0 };
                        let (visible, show_labels) = if controls {
                            header_visibility(ui, controls_width - update_width, title_width)
                        } else {
                            ([false; 6], [false; 6])
                        };
                        #[cfg(test)]
                        ctx.data_mut(|d| d.insert_temp(egui::Id::unique("test-header-visibility"), (visible, show_labels)));
                        let prior_buttons = ctx.data(|d| d.get_temp::<Vec<egui::Id>>(egui::Id::unique("header-keyboard-buttons"))).unwrap_or_default();
                        let prior_focus = ctx.memory(|m| m.focused());
                        let scroll = egui::ScrollArea::horizontal()
                            .id_salt("header-controls-scroll")
                            // All retained controls fit the measured viewport. Drop any
                            // offset persisted by an earlier, wider focused header.
                            .horizontal_scroll_offset(0.0)
                            .max_width(controls_width)
                            .max_height(36.0)
                            .auto_shrink([floating, true])
                            .show(ui, |ui| {
                                let content = ui.horizontal_centered(|ui| {
                                    if custom_caption {
                                        app_icon(ui);
                                        if title_text_width > 0.0 {
                                            let title = ui.add_sized(egui::vec2(title_text_width, ui.spacing().interact_size.y), egui::Label::new(
                                                RichText::new(crate::identity::app().display_name.as_str())
                                                    .size(crate::theme::font_size(ui.ctx(), 12.0)),
                                            ).truncate().selectable(false).sense(egui::Sense::DRAG | egui::Sense::CLICK));
                                            drag_window(&title);
                                            #[cfg(test)]
                                            ctx.data_mut(|d| d.insert_temp(egui::Id::unique("test-window-title-rect"), title.rect));
                                        }
                                        ui.add_space(8.0);
                                        if self.crop_session.is_some() {
                                            let left = ui.next_widget_position().x;
                                            let right = (header.right() - 156.0).max(left + 1.0);
                                            let pass = ctx.cumulative_pass_nr();
                                            ctx.data_mut(|data| {
                                                data.insert_temp(
                                                    egui::Id::unique("crop-title-slot"),
                                                    (
                                                        pass,
                                                        egui::Rect::from_min_max(
                                                            egui::pos2(left, header.top()),
                                                            egui::pos2(right, header.bottom()),
                                                        ),
                                                    ),
                                                )
                                            });
                                        }
                                    }
                                    #[cfg(test)]
                                    ctx.data_mut(|data| {
                                        data.insert_temp(
                                            egui::Id::unique("test-header-title-opacity"),
                                            ui.opacity(),
                                        )
                                    });
                                    if custom_caption {
                                        ui.multiply_opacity(self.top_controls_alpha());
                                    }
                                    #[cfg(test)]
                                    ctx.data_mut(|data| {
                                        data.insert_temp(
                                            egui::Id::unique("test-header-controls-opacity"),
                                            ui.opacity(),
                                        )
                                    });
                                    if controls {
                                        if visible[..3].iter().any(|shown| *shown) {
                                        let group = egui::Frame::new()
                                            .inner_margin(1)
                                            .corner_radius(12)
                                            .fill(ui.visuals().widgets.noninteractive.weak_bg_fill)
                                            .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
                                            .show(ui, |ui| {
                                                ui.spacing_mut().item_spacing.x = 0.0;
                                                ui.horizontal_centered(|ui| {
                                                    let options = [
                                                        (
                                                            crate::gallery::Context::Folder,
                                                            Icon::Folder,
                                                            tr("active-folder"),
                                                            tr("folder"),
                                                        ),
                                                        (
                                                            crate::gallery::Context::Favorites,
                                                            Icon::Star,
                                                            tr("favorites"),
                                                            tr("favorites"),
                                                        ),
                                                        (
                                                            crate::gallery::Context::Slideshow,
                                                            Icon::Slideshow,
                                                            tr("slideshow"),
                                                            tr("slideshow"),
                                                        ),
                                                    ];
                                                    for (index, (kind, icon, label, _short)) in options.into_iter().enumerate() {
                                                        if !visible[index] { continue; }
                                                        let id = ["folder", "favorites", "slideshow"][index];
                                                        let response = stable_header_button(
                                                            ui,
                                                            id,
                                                            icon,
                                                            if show_labels[index] { label } else { "" },
                                                            label,
                                                            self.ui_collection == kind,
                                                            true,
                                                        );
                                                        if response.clicked() {
                                                            self.ui_keyboard_focus = true;
                                                            self.choose_collection(kind);
                                                        }
                                                        header_buttons.push(response);
                                                    }
                                                });
                                            });
                                        #[cfg(not(test))]
                                        let _ = group;
                                        #[cfg(test)]
                                        ctx.data_mut(|data| {
                                            data.insert_temp(
                                                egui::Id::unique("test-header-group"),
                                                group.response.rect,
                                            )
                                        });
                                        }
                                        if visible[3] {
                                        let gallery_button = stable_header_button(
                                            ui,
                                            "gallery",
                                            Icon::Grid,
                                            if show_labels[3] { tr("gallery") } else { "" },
                                            tr("gallery-g"),
                                            self.gallery.expanded, false,
                                        );
                                        if self.gallery.take_toolbar_focus() {
                                            gallery_button.request_focus();
                                            ctx.memory_mut(|memory| {
                                                memory.move_focus(egui::FocusDirection::None)
                                            });
                                        }
                                        header_buttons.push(gallery_button.clone());
                                        if gallery_button.clicked() {
                                            if self.gallery.expanded {
                                                self.gallery.expanded = false;
                                                self.cancel_grid_selection();
                                            } else {
                                                self.gallery_expand();
                                            }
                                        }
                                        }
                                    }
                                    if controls {
                                        if visible[4] || visible[5] { ui.add_space(12.0); }
                                        if visible[4] {
                                        let fullscreen_button = stable_header_button(
                                            ui,
                                            "fullscreen",
                                            Icon::Fullscreen,
                                            if show_labels[4] { tr("full-screen") } else { "" },
                                            tr("full-screen-f11"),
                                            full, false,
                                        );
                                        header_buttons.push(fullscreen_button.clone());
                                        if fullscreen_button.clicked() {
                                            self.set_fullscreen(ctx, !full);
                                        }
                                        }
                                        if visible[5] {
                                        let settings_button = stable_header_button(
                                            ui,
                                            "settings",
                                            Icon::Sliders,
                                            if show_labels[5] { tr("settings") } else { "" },
                                            tr("settings"),
                                            self.dialog == Dialog::Settings, false,
                                        );
                                        header_buttons.push(settings_button.clone());
                                        if settings_button.clicked() {
                                            self.dialog = Dialog::Settings;
                                        }
                                        }
                                        let overflow_response = stable_header_button(
                                            ui,
                                            "more",
                                            Icon::More,
                                            "",
                                            tr("more-options"),
                                            false, false,
                                        );
                                        if !visible[3] && self.gallery.take_toolbar_focus() {
                                            overflow_response.request_focus();
                                            ctx.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
                                        }
                                        if prior_focus.is_some_and(|id| prior_buttons.contains(&id))
                                            && !header_buttons.iter().any(|button| Some(button.id) == prior_focus)
                                            && Some(overflow_response.id) != prior_focus
                                            && !egui::Popup::is_any_open(ctx)
                                        {
                                            overflow_response.request_focus();
                                            ctx.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
                                        }
                                        crate::menu_navigation::popup(
                                            &overflow_response,
                                            Some([
                                                header_buttons.last().map_or(overflow_response.id, |button| button.id),
                                                header_buttons.first().map_or(overflow_response.id, |button| button.id),
                                            ]),
                                            |ui, menu| {
                                                if menu.item(header_menu_item(ui, tr("open-image-2"), crate::shortcuts::Action::OpenImage)).clicked() {
                                                    self.pick(false, false); ui.close();
                                                }
                                                if menu.item(header_menu_item(ui, tr("open-folder-2"), crate::shortcuts::Action::OpenFolder)).clicked() {
                                                    self.pick(true, false); ui.close();
                                                }
                                                if visible.iter().any(|shown| !shown) {
                                                    ui.separator();
                                                    for (index, kind, label) in [
                                                        (0, crate::gallery::Context::Folder, tr("active-folder")),
                                                        (1, crate::gallery::Context::Favorites, tr("favorites")),
                                                        (2, crate::gallery::Context::Slideshow, tr("slideshow")),
                                                    ] {
                                                        if !visible[index] && menu.item(ui.selectable_label(self.ui_collection == kind, label)).clicked() {
                                                            self.ui_keyboard_focus = true;
                                                            self.choose_collection(kind);
                                                            ui.close();
                                                        }
                                                    }
                                                    if !visible[3] && menu.item(header_menu_item(ui, tr("gallery"), crate::shortcuts::Action::Gallery)).clicked() {
                                                        if self.gallery.expanded { self.gallery.expanded = false; self.cancel_grid_selection(); }
                                                        else { self.gallery_expand(); }
                                                        ui.close();
                                                    }
                                                    if !visible[4] && menu.item(header_menu_item(ui, tr("full-screen"), crate::shortcuts::Action::Fullscreen)).clicked() {
                                                        self.set_fullscreen(ctx, !full); ui.close();
                                                    }
                                                    if !visible[5] && menu.item(header_menu_item(ui, tr("settings"), crate::shortcuts::Action::Settings)).clicked() {
                                                        self.dialog = Dialog::Settings; ui.close();
                                                    }
                                                }
                                                ui.separator();
                                                if self.config.privacy.pin_hash.is_some() {
                                                    let lock = if self.unlocked {
                                                        header_menu_item(ui, tr("lock"), crate::shortcuts::Action::Lock)
                                                    } else { ui.button(tr("unlock-2")) };
                                                    if menu.item(lock).clicked() {
                                                        if self.unlocked { self.lock(); } else { self.dialog = Dialog::Unlock; }
                                                        ui.close();
                                                    }
                                                }
                                                let controls_label = tr(if self.overlay { "hide-controls" } else { "show-controls" });
                                                if menu.item(header_menu_item(ui, controls_label, crate::shortcuts::Action::Overlay)).clicked() {
                                                    self.set_pinned_controls(!self.overlay); ui.close();
                                                }
                                                ui.separator();
                                                if update_available && !update_in_toolbar
                                                    && menu.item(ui.button(update_title)).clicked()
                                                {
                                                    self.dialog = Dialog::Updates;
                                                    ui.close();
                                                }
                                                let help = menu.item(header_menu_item(ui, tr("keyboard-shortcuts"), crate::shortcuts::Action::Help));
                                                #[cfg(test)]
                                                ctx.data_mut(|data| data.insert_temp(egui::Id::unique("test-overflow-help-item"), help.id));
                                                if help.clicked() { self.dialog = Dialog::Help; ui.close(); }
                                                if menu.item(ui.button(tr("supported-formats"))).clicked() {
                                                    self.open_formats_panel(ctx); ui.close();
                                                }
                                                if menu.item(ui.button(tr("about"))).clicked() {
                                                    self.dialog = Dialog::About; ui.close();
                                                }
                                                ui.separator();
                                                let quit = menu.item(header_menu_item(ui, tr("quit"), crate::shortcuts::Action::Close));
                                                #[cfg(test)]
                                                ctx.data_mut(|data| data.insert_temp(egui::Id::unique("test-overflow-quit-item"), quit.id));
                                                if quit.clicked() {
                                                    ui.close();
                                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                                }
                                            },
                                        );
                                        header_buttons.push(overflow_response);
                                        if update_in_toolbar {
                                            if custom_caption {
                                                let used = ui.next_widget_position().x - ui.max_rect().left();
                                                ui.add_space((controls_width - used - update_button_width - 2.0).max(0.0));
                                            }
                                            let update = stable_header_button(
                                                ui, "update", Icon::Update, update_title, update_title, false, false,
                                            );
                                            if update.clicked() {
                                                self.dialog = Dialog::Updates;
                                            }
                                            #[cfg(test)]
                                            ctx.data_mut(|data| data.insert_temp(egui::Id::unique("test-update-button"), update.rect));
                                            header_buttons.push(update);
                                        }
                                    }
                                });
                                if focus_header_buttons(ctx, &header_buttons) {
                                    self.ui_keyboard_focus = true;
                                }
                                if header_has_focus(ctx)
                                    && self.gallery.expanded
                                    && !egui::Popup::is_any_open(ctx)
                                    && ctx.input_mut(|input| {
                                        input.consume_key(
                                            egui::Modifiers::NONE,
                                            egui::Key::ArrowDown,
                                        )
                                    })
                                    && let Some(button) =
                                        header_buttons.iter().find(|button| button.has_focus())
                                {
                                    self.gallery.focus_below_header(ctx, button.rect.center());
                                    ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
                                }
                                if floating {
                                    // Preserve the last button's full hit area across pixel rounding.
                                    let width = content.response.rect.width() + 12.0 + if update_in_toolbar { 2.0 } else { 0.0 };
                                    let id = egui::Id::unique("floating-header-content-width");
                                    let old = ctx.data_mut(|data| data.get_temp::<f32>(id));
                                    if old.is_none_or(|old| (old - width).abs() > 0.5) {
                                        ctx.data_mut(|data| data.insert_temp(id, width));
                                        ctx.request_repaint();
                                    }
                                    ctx.data_mut(|data| data.insert_temp(egui::Id::unique("floating-header-viewport-width"), rect.width()));
                                }
                            });
                        #[cfg(test)]
                        ctx.data_mut(|data| {
                            data.insert_temp(
                                egui::Id::unique("test-header-scroll"),
                                (scroll.content_size, scroll.inner_rect),
                            );
                            data.insert_temp(egui::Id::unique("test-header-scroll-offset"), scroll.state.unclamped_offset().x);
                        });
                        #[cfg(not(test))]
                        let _ = scroll;
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if custom_caption {
                                if caption_button(ui, CaptionIcon::Close, tr("close-esc")).clicked()
                                {
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                                let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                                if caption_button(
                                    ui,
                                    if max {
                                        CaptionIcon::Restore
                                    } else {
                                        CaptionIcon::Maximize
                                    },
                                    if max { tr("refresh") } else { tr("maximize") },
                                )
                                .clicked()
                                {
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
                                }
                                if caption_button(ui, CaptionIcon::Minimize, tr("minimize"))
                                    .clicked()
                                {
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                                }
                            }
                        });
                    });
                });
            });
    }
    pub(super) fn show_photo_favorite(&mut self, ui: &egui::Ui) {
        if self.gallery.expanded
            || self.dialog != Dialog::None
            || self.crop_session.is_some()
            || self.rotation.is_some()
            || self.gallery_reveal.is_some()
            || self.transition.is_some()
            || self.photo_in_flight
            || self.displayed_path != self.path
        {
            return;
        }
        let Some(path) = self
            .displayed_path
            .as_ref()
            .filter(|path| self.allowed(path))
        else {
            return;
        };
        let Some(photo) = self.current_scale_rect(Instant::now()) else {
            return;
        };
        let photo = photo.intersect(self.photo_viewport);
        let size = egui::Vec2::splat(28.0);
        let corner = egui::Rect::from_min_size(photo.right_top() + egui::vec2(-32.0, 4.0), size);
        let mut star = corner;
        let ctx = ui.ctx();
        let header = (self.uses_floating_header() && self.top_controls_alpha() > 0.0)
            .then(|| ctx.memory(|m| m.area_rect(egui::Id::unique("native-header"))))
            .flatten();
        for panel in [
            header,
            super::panels::current_panel_anchor(ctx, "settings-metadata-rect"),
        ]
        .into_iter()
        .flatten()
        {
            if star.intersects(panel.expand(4.0)) {
                star = star.translate(egui::vec2(0.0, panel.bottom() + 4.0 - star.top()));
            }
        }
        if !photo.contains_rect(star)
            || self.bottom_controls_alpha() > 0.0
                && self.dock_rect.is_some_and(|dock| dock.intersects(star))
        {
            return;
        }
        let id = egui::Id::unique(("detail-photo-favorite", path));
        let mut favorite = self
            .favorites_snapshot
            .get_or_insert_with(|| std::sync::Arc::new(self.favorites.iter().cloned().collect()))
            .contains(path);
        let nearby = ctx
            .input(|input| input.pointer.hover_pos())
            .is_some_and(|pointer| {
                photo.contains(pointer) && corner.union(star).expand(20.0).contains(pointer)
            });
        if (favorite || nearby) && !egui::Popup::is_any_open(ctx) {
            let label = if favorite {
                tr("remove-from-favorites")
            } else {
                tr("add-to-favorites")
            };
            let response = ui
                .interact(star, id, egui::Sense::CLICK)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(shortcut_hint(
                    ctx,
                    label,
                    crate::shortcuts::Action::Favorite,
                ));
            if response.clicked() && !self.busy {
                self.star();
                favorite = !favorite;
            }
        }
        crate::gallery::photo_actions::paint_favorite(
            ui,
            id,
            star,
            favorite,
            nearby,
            self.config.reduce_motion,
        );
    }

    fn photo_bubble_content(
        &self,
        ctx: &egui::Context,
        rect: egui::Rect,
        path: &std::path::Path,
    ) -> (String, Option<String>, f32) {
        let max_text_width = ((rect.width() * 0.55).max(160.0) - 20.0).max(1.0);
        let painter = ctx.debug_painter();
        let path_text = display_path(path);
        let path_width = painter
            .layout(
                path_text.clone(),
                egui::FontId::proportional(crate::theme::font_size(ctx, 15.0)),
                Color32::WHITE,
                max_text_width,
            )
            .size()
            .x;
        let details = self.photo.as_ref().map(|photo| {
            detail_metadata_line(photo, self.view.as_ref(), self.displayed_path.as_deref())
        });
        let details_width = details.as_ref().map_or(0.0, |text| {
            painter
                .layout_no_wrap(
                    text.clone(),
                    egui::FontId::proportional(crate::theme::font_size(ctx, 12.0)),
                    Color32::WHITE,
                )
                .size()
                .x
        });
        // Keep the path compact, while letting the metadata stay on one
        // line when there is enough free width in the window.
        let detail_width_limit = rect.width() - 2.0 * 18.0 - 20.0;
        let content_width = path_width
            .min(max_text_width)
            .max(details_width.min(detail_width_limit))
            .max(1.0);
        (path_text, details, content_width)
    }

    pub(super) fn toolbar(
        &mut self,
        ctx: &egui::Context,
        rect: egui::Rect,
        snackbar: Option<egui::Rect>,
    ) {
        self.native_header(ctx, rect, self.top_controls_alpha() > 0.0);
        if !self.gallery.expanded {
            if self.hover_panels.info_alpha > 0.0
                && let Some(path) = self.displayed_path.clone().filter(|p| self.allowed(p))
            {
                let (path_text, details, content_width) =
                    self.photo_bubble_content(ctx, rect, &path);
                let metadata_width = content_width + 20.0;
                let metadata_clear =
                    floating_header_width(ctx, rect) + metadata_width + 30.0 <= rect.width();
                let base_y = rect.top()
                    + if self.uses_floating_header()
                        && (self.top_controls_alpha() == 0.0 || metadata_clear)
                    {
                        12.0
                    } else {
                        76.0
                    };
                let y = snackbar.map_or(base_y, |n| (n.bottom() + 10.0).max(base_y));
                let alpha = self.hover_panels.info_alpha * self.gallery_detail_alpha();
                let metadata = egui::Area::new(egui::Id::unique("photo-full-path"))
                    .fade_in(false)
                    .order(egui::Order::Middle)
                    .movable(false)
                    .sense(egui::Sense::hover())
                    .pivot(egui::Align2::RIGHT_TOP)
                    .fixed_pos(egui::pos2(rect.right() - 18.0, y))
                    .show(ctx, |ui| {
                        ui.multiply_opacity(alpha);
                        ui.set_max_width(metadata_width);
                        let bubble = egui::Frame::new()
                            .fill(if self.config.glass_panels {
                                crate::theme::glass_tint(ui.ctx())
                            } else {
                                crate::theme::surface(ui.ctx())
                            })
                            .corner_radius(12)
                            .inner_margin(10)
                            .show(ui, |ui| {
                                ui.set_width(content_width);
                                ui.with_layout(egui::Layout::top_down(egui::Align::RIGHT), |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&path_text)
                                                .size(crate::theme::font_size(ui.ctx(), 15.0)),
                                        )
                                        .wrap()
                                        .selectable(false),
                                    );
                                    if let Some(details) = &details {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(details)
                                                    .size(crate::theme::font_size(ui.ctx(), 12.0))
                                                    .color(ui.visuals().weak_text_color()),
                                            )
                                            .selectable(false),
                                        );
                                    }
                                });
                            });
                        ui.interact(
                            bubble.response.rect,
                            ui.scope_id().with("copy-photo-path"),
                            egui::Sense::click(),
                        )
                    });
                let response = metadata
                    .inner
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(tr("copy-path"));
                if response.clicked() {
                    ctx.copy_text(path_text);
                }
                let pass = ctx.cumulative_pass_nr();
                ctx.data_mut(|d| {
                    d.insert_temp(
                        egui::Id::unique("settings-metadata-rect"),
                        (pass, response.rect),
                    )
                });
            }
            if self.bottom_controls_alpha() > 0.0
                && (self.photo.is_some() || self.photo_in_flight && self.pending_previous.is_some())
            {
                self.photo_dock(ctx, rect);
            } else {
                self.dock_rect = None;
            }
        }
    }
    fn photo_dock(&mut self, ctx: &egui::Context, rect: egui::Rect) {
        let alpha = self.bottom_controls_alpha();
        let dock = egui::Area::new(egui::Id::unique("photo-dock"))
            .fade_in(false)
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(egui::pos2(
                rect.center().x,
                rect.bottom() - crate::gallery::STRIP_HEIGHT - 5.0,
            ))
            .show(ctx, |ui| {
                ui.multiply_opacity(alpha);
                egui::Frame::new()
                    .fill(if self.config.glass_panels {
                        crate::theme::glass_tint(ui.ctx())
                    } else {
                        crate::theme::surface(ui.ctx())
                    })
                    .corner_radius(12)
                    .inner_margin(6)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        let labels = self.config.bottom_action_labels;
                        ui.set_max_width((rect.width() - 12.0).max(1.0));
                        egui::ScrollArea::horizontal()
                            .id_salt("photo-dock-scroll")
                            .auto_shrink([true, true])
                            .show(ui, |ui| {
                                ui.horizontal_centered(|ui| {
                                    let previous_enabled = self.can_step(-1);
                                    let previous = ui
                                        .add_enabled_ui(previous_enabled, |ui| {
                                            icon_button(
                                                ui,
                                                Icon::Previous,
                                                if labels { tr("previous") } else { "" },
                                                tr("previous"),
                                                false,
                                            )
                                        })
                                        .inner;
                                    if previous.clicked()
                                        || !previous_enabled
                                            && previous.contains_pointer()
                                            && ui.input(|input| input.pointer.primary_clicked())
                                    {
                                        self.navigate(-1);
                                    }
                                    if icon_button(
                                        ui,
                                        if self.playing {
                                            Icon::Pause
                                        } else {
                                            Icon::Play
                                        },
                                        if labels {
                                            if self.playing {
                                                tr("pause")
                                            } else {
                                                tr("start")
                                            }
                                        } else {
                                            ""
                                        },
                                        tr("start-pause-slideshow"),
                                        self.playing,
                                    )
                                    .clicked()
                                    {
                                        self.user_set_playing(!self.playing);
                                    }
                                    let next_enabled = self.can_step(1);
                                    let next = ui
                                        .add_enabled_ui(next_enabled, |ui| {
                                            icon_button(
                                                ui,
                                                Icon::Next,
                                                if labels { tr("next") } else { "" },
                                                tr("next"),
                                                false,
                                            )
                                        })
                                        .inner;
                                    if next.clicked()
                                        || !next_enabled
                                            && next.contains_pointer()
                                            && ui.input(|input| input.pointer.primary_clicked())
                                    {
                                        self.navigate(1);
                                    }
                                    ui.add_space(4.0);
                                    ui.separator();
                                    ui.add_space(4.0);
                                    if icon_button(
                                        ui,
                                        if self.fit {
                                            if self.effective_fit_between_panels() {
                                                Icon::FitBetween
                                            } else {
                                                Icon::Fit
                                            }
                                        } else if (self.zoom - 1.0).abs() < 0.001 {
                                            Icon::ActualSize
                                        } else {
                                            Icon::ZoomCustom
                                        },
                                        if labels { tr("view") } else { "" },
                                        if self.fit {
                                            if self.effective_fit_between_panels() {
                                                tr("view-between-panels")
                                            } else {
                                                tr("view-full-canvas")
                                            }
                                        } else if (self.zoom - 1.0).abs() < 0.001 {
                                            tr("view-1-1")
                                        } else {
                                            tr("view-manual-zoom")
                                        },
                                        false,
                                    )
                                    .clicked()
                                    {
                                        self.cycle_image_scale();
                                    }
                                    if icon_button(
                                        ui,
                                        Icon::ZoomOut,
                                        if labels { tr("zoom-out") } else { "" },
                                        tr("zoom-out-2"),
                                        false,
                                    )
                                    .clicked()
                                    {
                                        self.adjust_detail_zoom(1.0 / 1.18, ctx.pixels_per_point());
                                    }
                                    if icon_button(
                                        ui,
                                        Icon::ZoomIn,
                                        if labels { tr("zoom-in") } else { "" },
                                        tr("zoom-in-2"),
                                        false,
                                    )
                                    .clicked()
                                    {
                                        self.adjust_detail_zoom(1.18, ctx.pixels_per_point());
                                    }
                                    ui.add_space(4.0);
                                    ui.separator();
                                    ui.add_space(4.0);
                                    if icon_button(
                                        ui,
                                        Icon::Info,
                                        if labels { tr("information") } else { "" },
                                        tr("photo-information-i"),
                                        self.dialog == Dialog::PhotoInfo,
                                    )
                                    .clicked()
                                    {
                                        self.dialog = if self.dialog == Dialog::PhotoInfo {
                                            Dialog::None
                                        } else {
                                            Dialog::PhotoInfo
                                        };
                                    }
                                    let star = self
                                        .path
                                        .as_ref()
                                        .is_some_and(|p| self.favorites.contains(p));
                                    if icon_button(
                                        ui,
                                        Icon::Star,
                                        if labels { tr("favorite") } else { "" },
                                        tr("favorite-f"),
                                        star,
                                    )
                                    .clicked()
                                    {
                                        self.star();
                                    }
                                    if icon_button(
                                        ui,
                                        Icon::Rename,
                                        if labels { tr("rename") } else { "" },
                                        tr("rename-f2"),
                                        false,
                                    )
                                    .clicked()
                                    {
                                        self.rename_dialog();
                                    }
                                    if icon_button(
                                        ui,
                                        Icon::Move,
                                        if labels { tr("move") } else { "" },
                                        tr("move-m"),
                                        false,
                                    )
                                    .clicked()
                                    {
                                        self.move_dialog();
                                    }
                                    ui.add_enabled_ui(
                                        crate::deletion::available()
                                            && self.path.is_some()
                                            && !self.delete_pending,
                                        |ui| {
                                            if icon_button(
                                                ui,
                                                Icon::Delete,
                                                if labels { tr("delete") } else { "" },
                                                tr("delete-delete-use-undo-to-restore"),
                                                false,
                                            )
                                            .clicked()
                                            {
                                                if !can_target_displayed(
                                                    self.busy,
                                                    self.path.as_ref(),
                                                    self.displayed_path.as_ref(),
                                                ) || self.transition.is_some()
                                                {
                                                    self.photo_action_wait();
                                                } else {
                                                    self.delete_photo();
                                                }
                                            }
                                        },
                                    );
                                    ui.add_space(4.0);
                                    ui.separator();
                                    ui.add_space(4.0);
                                    let clockwise = !ui.input(|input| input.modifiers.shift);
                                    let rotate = ui
                                        .add_enabled_ui(self.rotate_supported(), |ui| {
                                            icon_button(
                                                ui,
                                                Icon::Rotate { clockwise },
                                                if labels { tr("rotate") } else { "" },
                                                tr(if clockwise {
                                                    "rotate-clockwise"
                                                } else {
                                                    "rotate-counterclockwise"
                                                }),
                                                false,
                                            )
                                        })
                                        .inner
                                        .on_disabled_hover_text(tr(
                                            "permanent-rotation-is-available-for-jpeg",
                                        ));
                                    #[cfg(test)]
                                    ctx.data_mut(|data| {
                                        data.insert_temp(
                                            egui::Id::unique("test-rotate-button"),
                                            rotate.rect,
                                        )
                                    });
                                    if rotate.clicked() {
                                        self.rotate(clockwise);
                                    }
                                    ui.add_enabled_ui(
                                        self.path.is_some()
                                            && !self.delete_pending
                                            && self.crop_supported(),
                                        |ui| {
                                            let response = icon_button(
                                                ui,
                                                Icon::Crop,
                                                if labels { tr("crop-2") } else { "" },
                                                tr("crop-c"),
                                                false,
                                            )
                                            .on_disabled_hover_text(tr(
                                                "animated-images-cannot-be-cropped",
                                            ));
                                            if response.clicked() {
                                                if !can_target_displayed(
                                                    self.busy,
                                                    self.path.as_ref(),
                                                    self.displayed_path.as_ref(),
                                                ) || self.photo.is_none()
                                                {
                                                    self.photo_action_wait();
                                                } else {
                                                    self.begin_crop();
                                                }
                                            }
                                        },
                                    );
                                    ui.add_space(4.0);
                                    ui.separator();
                                    ui.add_space(4.0);
                                    ui.add_enabled_ui(
                                        crate::clipboard::available()
                                            && self.path.is_some()
                                            && !self.copy_pending,
                                        |ui| {
                                            if icon_button(
                                                ui,
                                                Icon::Copy,
                                                if labels { tr("copy") } else { "" },
                                                tr("copy-ctrl-c"),
                                                false,
                                            )
                                            .clicked()
                                            {
                                                if !can_target_displayed(
                                                    self.busy,
                                                    self.path.as_ref(),
                                                    self.displayed_path.as_ref(),
                                                ) || self.displayed_pixels.is_none()
                                                {
                                                    self.photo_action_wait();
                                                } else {
                                                    self.copy_photo();
                                                }
                                            }
                                        },
                                    );
                                    self.open_with_menu(ui);
                                    #[cfg(windows)]
                                    self.share_button(ui, labels);
                                    ui.add_space(4.0);
                                    ui.separator();
                                    ui.add_space(4.0);
                                    if self.collection_active {
                                        if icon_button(
                                            ui,
                                            Icon::Sort,
                                            if labels { tr("sort-by-2") } else { "" },
                                            tr("source-sort-order"),
                                            false,
                                        )
                                        .clicked()
                                        {
                                            self.dialog = Dialog::Slideshow;
                                        }
                                    } else {
                                        let favorites = self.ui_collection
                                            == crate::gallery::Context::Favorites
                                            && self.favorite_store.is_some();
                                        let (mut order, descending) = if favorites {
                                            self.favorite_order()
                                        } else {
                                            (self.sort, self.descending)
                                        };
                                        let old = order;
                                        let (orders, label): (&[_], fn(_) -> _) = if favorites {
                                            (
                                                &crate::photo_favorites::ORDERS,
                                                crate::photo_favorites::order_label,
                                            )
                                        } else {
                                            (&Sort::ALL, Sort::label)
                                        };
                                        let sort_response = icon_button(
                                            ui,
                                            Icon::Sort,
                                            if labels { tr("sort-by-2") } else { "" },
                                            &trf("sort-by", &[("a", label(order).to_string())]),
                                            false,
                                        );
                                        crate::menu_navigation::popup(
                                            &sort_response,
                                            None,
                                            |ui, menu| {
                                                for &sort in orders {
                                                    if menu
                                                        .item(ui.selectable_value(
                                                            &mut order,
                                                            sort,
                                                            label(sort),
                                                        ))
                                                        .clicked()
                                                    {
                                                        ui.close();
                                                    }
                                                }
                                            },
                                        );
                                        let flipped = icon_button(
                                            ui,
                                            if descending {
                                                Icon::Descending
                                            } else {
                                                Icon::Ascending
                                            },
                                            if labels { tr("order") } else { "" },
                                            if descending {
                                                tr("descending")
                                            } else {
                                                tr("ascending")
                                            },
                                            false,
                                        )
                                        .clicked();
                                        if old != order || flipped {
                                            let descending = descending ^ flipped;
                                            if favorites {
                                                self.change_favorite_order(order, descending);
                                            } else {
                                                self.sort = order;
                                                self.descending = descending;
                                                self.config.sort = format!("{order:?}");
                                                self.config.descending = descending;
                                                self.save();
                                                self.command(Command::Sort(order, descending));
                                            }
                                        }
                                    }
                                });
                            });
                    });
            });
        self.dock_rect = Some(dock.response.rect);
    }
    #[cfg(windows)]
    fn share_button(&mut self, ui: &mut egui::Ui, labels: bool) {
        if self.path.is_none()
            || self
                .share_sheet
                .get_or_init(|| crate::photo_share::ShareSheet::for_window(self.hwnd))
                .is_none()
        {
            return;
        }
        let label = if self
            .photo
            .as_ref()
            .is_some_and(|photo| photo.applied_crop.is_some())
        {
            tr("share-original-photo")
        } else {
            tr("share-photo")
        };
        let clicked = ui
            .add_enabled_ui(
                self.shareable_photo().is_some() && !self.share_pending,
                |ui| {
                    icon_button(
                        ui,
                        Icon::Share,
                        if labels { label } else { "" },
                        label,
                        false,
                    )
                    .clicked()
                },
            )
            .inner;
        if clicked {
            self.share_photo();
        }
    }

    fn open_with_menu(&mut self, ui: &mut egui::Ui) {
        let open_path = self
            .path
            .clone()
            .filter(|p| !self.busy && self.displayed_path.as_ref() == Some(p) && self.allowed(p));
        ui.add_enabled_ui(crate::open_with::available() && self.path.is_some(), |ui| {
            let open_with_label = if self
                .photo
                .as_ref()
                .is_some_and(|photo| photo.applied_crop.is_some())
            {
                tr("open-original-with")
            } else {
                tr("open-with-2")
            };
            let response = icon_button(
                ui,
                Icon::OpenWith,
                if self.config.bottom_action_labels {
                    open_with_label
                } else {
                    ""
                },
                open_with_label,
                false,
            );
            #[cfg(test)]
            ui.ctx().data_mut(|data| {
                data.insert_temp(egui::Id::unique("test-open-with-anchor"), response.id)
            });
            crate::menu_navigation::popup_above(&response, |ui, menu| {
                ui.set_min_width(260.0);
                let Some(path) = open_path.clone() else {
                    ui.label(tr("wait-for-the-photo-to-load"));
                    return;
                };
                self.open_with_contents(ui, menu, path, None, true);
            });
        });
    }
    pub(super) fn open_with_contents(
        &mut self,
        ui: &mut egui::Ui,
        menu: &mut crate::menu_navigation::Items,
        path: PathBuf,
        expected: Option<crate::crop::SourceIdentity>,
        enforce_current: bool,
    ) {
        let ctx = ui.ctx().clone();
        if self.open_with_path.as_ref() != Some(&path) {
            self.open_with_path = Some(path.clone());
            self.open_with_loading = true;
            self.open_with_entries.clear();
            self.open_with_error = None;
            let send = self.send.clone();
            let ctx = ctx.clone();
            let path = path.clone();
            std::thread::spawn(move || {
                let result = crate::open_with::enumerate(&path);
                let _ = send.send(Event::OpenWithListed(path, result));
                ctx.request_repaint();
            });
        }
        if self.open_with_loading {
            ui.label(tr("loading-applications"));
        } else if let Some(error) = &self.open_with_error {
            ui.label(error);
            if menu.item(ui.button(tr("try-again"))).clicked() {
                self.open_with_path = None;
                ui.ctx().request_repaint();
            }
        } else if self.open_with_entries.is_empty() {
            ui.label(tr("no-registered-applications"));
        } else {
            let mut selected = None;
            let list_height = (ctx.content_rect().height() - 2.0 * ui.spacing().interact_size.y)
                .clamp(0.0, 320.0);
            egui::ScrollArea::vertical()
                // Allow the list to grow after asynchronous enumeration.
                // Auto-shrink still fits short lists to their content.
                .min_scrolled_height(list_height)
                .max_height(list_height)
                .show(ui, |ui| {
                    let mut row = |ui: &mut egui::Ui, entry: &OpenWithEntry| {
                        let (rect, response) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 30.0),
                            egui::Sense::click(),
                        );
                        let response = menu.item(response);
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::Role::Button,
                                ui.is_enabled(),
                                &entry.handler.name,
                            )
                        });
                        if response.hovered() || response.has_focus() {
                            ui.painter().rect_filled(
                                rect,
                                4.0,
                                ui.visuals().widgets.hovered.bg_fill,
                            );
                        }
                        let icon_rect = egui::Rect::from_center_size(
                            egui::pos2(rect.left() + 14.0, rect.center().y),
                            Vec2::splat(22.0),
                        );
                        if let Some(texture) = &entry.texture {
                            ui.painter().image(
                                texture.id(),
                                icon_rect,
                                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                                egui::Color32::WHITE,
                            );
                        } else {
                            // Draw a window instead of relying on symbol coverage in the UI font.
                            let window = icon_rect.shrink(2.0);
                            let stroke = egui::Stroke::new(1.5, ui.visuals().text_color());
                            ui.painter()
                                .rect_stroke(window, 2.0, stroke, egui::StrokeKind::Inside);
                            ui.painter()
                                .hline(window.x_range(), window.top() + 5.0, stroke);
                        }
                        ui.painter().with_clip_rect(rect).text(
                            egui::pos2(rect.left() + 32.0, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            &entry.handler.name,
                            egui::TextStyle::Body.resolve(ui.style()),
                            ui.visuals().text_color(),
                        );
                        if response.clicked() {
                            selected = Some(entry.handler.id.clone());
                        }
                    };
                    let recent = &self.config.open_with_recent;
                    let is_recent = |entry: &&OpenWithEntry| {
                        crate::open_with::recent_rank(&entry.handler.id, recent).is_some()
                    };
                    if self.open_with_entries.iter().any(|entry| is_recent(&entry)) {
                        ui.strong(tr("recently-used"));
                        for entry in self.open_with_entries.iter().filter(is_recent) {
                            row(ui, entry);
                        }
                        ui.separator();
                    }
                    if self
                        .open_with_entries
                        .iter()
                        .any(|entry| entry.handler.recommended && !is_recent(&entry))
                    {
                        ui.strong(tr("for-this-format"));
                        for entry in self
                            .open_with_entries
                            .iter()
                            .filter(|entry| entry.handler.recommended && !is_recent(entry))
                        {
                            row(ui, entry);
                        }
                    }
                    if self
                        .open_with_entries
                        .iter()
                        .any(|entry| !entry.handler.recommended && !is_recent(&entry))
                    {
                        let other =
                            egui::CollapsingHeader::new(tr("other-registered-applications"))
                                .id_salt("open-with-other-apps")
                                .show_unindented(ui, |ui| {
                                    for entry in self.open_with_entries.iter().filter(|entry| {
                                        !entry.handler.recommended && !is_recent(entry)
                                    }) {
                                        row(ui, entry);
                                    }
                                });
                        menu.item(other.header_response);
                    }
                });
            if let Some(id) = selected {
                if self.allowed(&path)
                    && (!enforce_current
                        || (self.path.as_ref() == Some(&path)
                            && self.displayed_path.as_ref() == Some(&path)))
                {
                    let policy = self.policy.clone();
                    let send = self.send.clone();
                    let ctx = ctx.clone();
                    std::thread::spawn(move || {
                        let result = if expected.as_ref().is_none_or(|identity| {
                            crate::crop::source_identity(&path).ok().as_ref() == Some(identity)
                        }) {
                            crate::open_with::invoke(&path, &id, &policy)
                        } else {
                            Err(tr("the-photo-changed-opening-was-cancelled").into())
                        };
                        let _ = send.send(Event::OpenWithInvoked(id, result));
                        ctx.request_repaint();
                    });
                }
                ui.close();
            }
        }
    }
}

#[cfg(test)]
mod shortcut_hint_tests {
    const PRIMARY_MODIFIER: &str = if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    };
    use super::*;

    #[test]
    fn photo_info_click_copies_displayed_path_from_both_rows() {
        let temp = tempfile::tempdir().unwrap();
        let settings = Settings {
            auto_reveal_panels: false,
            reduce_motion: true,
            ..Settings::default()
        };
        let (ctx, mut app) = hint_viewer(settings, temp.path().join("settings.json"));
        let displayed = temp.path().join("displayed.jpg");
        app.displayed_path = Some(displayed.clone());
        app.path = Some(temp.path().join("loading.jpg"));
        app.overlay = true;
        app.hover_panels.info_alpha = 1.0;
        app.photo = Some(Arc::new(media::Photo {
            pixels: Arc::new(egui::ColorImage::filled([1, 1], Color32::WHITE)),
            crop_supported: true,
            rotate_supported: true,
            reduced_preview: false,
            original: [1920, 1080],
            source_original: [1920, 1080],
            source_orientation: 1,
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
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0));
        let mut frame = eframe::Frame::_new_kittest();
        let mut run = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| eframe::App::ui(&mut app, ui, &mut frame),
            );
            output.textures_delta.clear();
            output
        };
        run(vec![]);
        run(vec![]);
        let rect = ctx
            .memory(|memory| memory.area_rect(egui::Id::unique("photo-full-path")))
            .unwrap();
        for y in [rect.top() + 15.0, rect.bottom() - 15.0] {
            let pos = egui::pos2(rect.center().x, y);
            let event = |pressed| {
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]
            };
            run(event(true));
            let out = run(event(false));
            assert!(out.platform_output.commands.iter().any(|command| matches!(command, egui::OutputCommand::CopyText(text) if text == &display_path(&displayed))));
        }
        assert_eq!(app.path, Some(temp.path().join("loading.jpg")));
        assert_eq!(app.displayed_path, Some(displayed));
        assert_eq!(app.pan, Vec2::ZERO);
    }

    #[test]
    fn detail_line_uses_camera_date_then_local_modified_and_matching_source_position() {
        let taken = time::macros::datetime!(2021-03-14 00:15:00)
            .assume_utc()
            .unix_timestamp();
        let mut photo = media::Photo {
            pixels: Arc::new(egui::ColorImage::filled([1, 1], Color32::WHITE)),
            crop_supported: true,
            rotate_supported: true,
            reduced_preview: false,
            original: [1920, 1080],
            source_original: [1920, 1080],
            source_orientation: 1,
            source_identity: crate::crop::SourceIdentity {
                len: 2_400_000,
                modified_ns: Some("1609502400000000000".into()),
            },
            applied_crop: None,
            sidecar_warning: None,
            sidecar_present: false,
            editor_edit: None,
            metadata: crate::metadata::PhotoMetadata {
                taken: Some(taken),
                ..Default::default()
            },
            elapsed_ms: 0.0,
        };
        let path = PathBuf::from("photo.jpg");
        let mut view = library::View {
            playback_warning: None,
            source_progress: vec![],
            path: Some(path.clone()),
            next: vec![],
            total: 15,
            collection_total: Some(500),
            position: 2,
            root: PathBuf::new(),
            catalog: true,
            mixed: true,
            forward_end: false,
            backward_end: false,
        };
        let line = detail_metadata_line(&photo, Some(&view), Some(&path));
        assert!(line.starts_with("14. 3. 2021  ·  "), "{line}");
        assert!(line.ends_with("px  ·  2,4\u{a0}MB  ·  3 / 15"), "{line}");
        view.path = Some(PathBuf::from("other.jpg"));
        assert!(!detail_metadata_line(&photo, Some(&view), Some(&path)).contains("3 / 15"));
        photo.metadata.taken = None;
        let utc = time::UtcDateTime::from_unix_timestamp(1_609_502_400).unwrap();
        let local = crate::date_format::local_datetime(utc);
        let expected = format!(
            "{}. {}. {}",
            local.day(),
            u8::from(local.month()),
            local.year()
        );
        assert!(detail_metadata_line(&photo, None, Some(&path)).starts_with(&expected));
        photo.source_identity.modified_ns = Some("invalid".into());
        photo.source_identity.len = 850;
        assert_eq!(
            detail_metadata_line(&photo, None, Some(&path)),
            format!(
                "{} × {} px  ·  850\u{a0}B",
                crate::number_format::integer(1920),
                crate::number_format::integer(1080)
            )
        );
    }

    #[test]
    fn top_edge_halves_have_independent_deadlines() {
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0));
        let mut panels = HoverPanels::default();
        panels.update(
            rect,
            Some(egui::pos2(100.0, 10.0)),
            40.0,
            Some(&test_floating_zones(rect)),
            false,
            1.0,
        );
        assert!(panels.top && !panels.info);
        panels.update(
            rect,
            Some(egui::pos2(900.0, 10.0)),
            40.0,
            Some(&test_floating_zones(rect)),
            false,
            1.1,
        );
        assert!(!panels.top && panels.info);
        panels.update(
            rect,
            None,
            40.0,
            Some(&test_floating_zones(rect)),
            false,
            2.0,
        );
        assert!(!panels.top && !panels.info);
    }

    fn test_floating_zones(rect: egui::Rect) -> TopRevealZones {
        TopRevealZones {
            toolbar: egui::Rect::from_min_max(rect.min, egui::pos2(300.0, HEADER)),
            bubble_left: rect.right() - 300.0,
            bubble: None,
            floating: true,
        }
    }

    #[test]
    fn window_toolbar_and_photo_info_use_separate_vertical_regions() {
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0));
        let zones = TopRevealZones {
            toolbar: egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), HEADER)),
            bubble_left: 760.0,
            bubble: None,
            floating: false,
        };
        let mut panels = HoverPanels::default();
        let over_settings = Some(egui::pos2(820.0, HEADER - 4.0));
        panels.update(rect, over_settings, 40.0, Some(&zones), false, 1.0);
        panels.update(rect, over_settings, 40.0, Some(&zones), false, 2.0);
        assert!(panels.top && !panels.info);

        panels.update(
            rect,
            Some(egui::pos2(820.0, HEADER + 25.0)),
            40.0,
            Some(&zones),
            false,
            2.1,
        );
        assert!(!panels.top && panels.info);

        panels.update(
            rect,
            Some(egui::pos2(820.0, 220.0)),
            40.0,
            Some(&zones),
            false,
            2.8,
        );
        assert!(!panels.top && !panels.info);
    }

    #[test]
    fn floating_reveal_boundary_is_centered_in_the_gap_between_panels() {
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 700.0));
        let mut zones = test_floating_zones(rect);
        zones.toolbar.max.x = 690.0;
        zones.bubble_left = 950.0;
        assert_eq!(
            zones.at(rect, egui::pos2(800.0, 10.0), false, false),
            (true, false)
        );
        assert_eq!(
            zones.at(rect, egui::pos2(840.0, 10.0), false, false),
            (false, true)
        );

        zones.bubble_left = 770.0;
        assert_eq!(
            zones.at(rect, egui::pos2(800.0, 10.0), false, false),
            (false, true)
        );
    }

    #[test]
    fn icon_help_keeps_accessibility_and_avoids_duplicate_visible_labels() {
        let ctx = egui::Context::default();
        let (_, cycle_tip) = icon_help(
            &ctx,
            Some(crate::shortcuts::Action::CycleImageScale),
            "",
            "Zobrazení: celé plátno",
        );
        assert!(cycle_tip.contains("Num *") && cycle_tip.contains("V"));
        let (accessible, tooltip) = icon_help(
            &ctx,
            Some(crate::shortcuts::Action::Gallery),
            "Galerie",
            "Galerie · G",
        );
        assert_eq!(accessible, "Galerie · G");
        assert_eq!(tooltip, "G");
        let (accessible, tooltip) = icon_help(
            &ctx,
            Some(crate::shortcuts::Action::Gallery),
            "",
            "Galerie · G",
        );
        assert_eq!(accessible, "Galerie · G");
        assert_eq!(tooltip, "Galerie · G");
        let (accessible, tooltip) = icon_help(&ctx, None, "Oblíbené", "Oblíbené");
        assert_eq!(accessible, "Oblíbené");
        assert!(tooltip.is_empty());
        let (_, tooltip) = icon_help(
            &ctx,
            Some(crate::shortcuts::Action::Delete),
            "Smazat",
            "Smazat · Delete · vrácení přes Zpět",
        );
        assert!(tooltip.contains("vrácení přes Zpět"));
        let mut overrides = crate::shortcuts::Overrides::default();
        overrides.insert(
            crate::shortcuts::Action::Favorite,
            vec![crate::shortcuts::Binding {
                key: "F8".into(),
                ctrl: true,
                ..Default::default()
            }],
        );
        crate::shortcuts::publish(&ctx, &overrides);
        let action = icon_action(&Icon::Star, false);
        assert_eq!(action, Some(crate::shortcuts::Action::Favorite));
        let (accessible, tooltip) = icon_help(&ctx, action, "Oblíbená", "Oblíbená · F");
        assert_eq!(accessible, format!("Oblíbená · {PRIMARY_MODIFIER}+F8"));
        assert_eq!(tooltip, format!("{PRIMARY_MODIFIER}+F8"));
        assert_eq!(
            icon_action(&Icon::Fit, false),
            Some(crate::shortcuts::Action::CycleImageScale)
        );
        assert_eq!(
            icon_action(&Icon::Fit, true),
            Some(crate::shortcuts::Action::CycleImageScale)
        );
        crate::shortcuts::publish(&ctx, &Default::default());
        for (clockwise, caption, shortcut) in [
            (true, "Rotate clockwise", "R"),
            (false, "Rotate counterclockwise", "Shift+R"),
        ] {
            let action = icon_action(&Icon::Rotate { clockwise }, false);
            let (_, tooltip) = icon_help(&ctx, action, "", caption);
            assert_eq!(tooltip, format!("{caption} · {shortcut}"));
        }
    }

    #[test]
    fn overflow_menu_keyboard_open_navigate_activate_and_escape() {
        fn frame(app: &mut Viewer, ctx: &egui::Context, key: Option<egui::Key>) -> bool {
            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 800.0));
            let events = key.map_or_else(Vec::new, |key| {
                [true, false]
                    .into_iter()
                    .map(|pressed| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    })
                    .collect()
            });
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events,
                    ..Default::default()
                },
                |ui| {
                    app.keyboard(ui.ctx());
                    app.native_header(ui.ctx(), bounds, true);
                },
            );
            output.textures_delta.clear();
            output.viewport_output.values().any(|viewport| {
                viewport
                    .commands
                    .iter()
                    .any(|command| matches!(command, egui::ViewportCommand::Close))
            })
        }
        let temp = tempfile::tempdir().unwrap();
        let (ctx, mut app) = hint_viewer(
            Settings {
                fullscreen: false,
                auto_reveal_panels: false,
                ..Default::default()
            },
            temp.path().join("settings.json"),
        );
        app.overlay = true;
        frame(&mut app, &ctx, None);
        frame(&mut app, &ctx, None);
        let ids: Vec<egui::Id> = ctx.data(|data| {
            data.get_temp(egui::Id::unique("header-keyboard-buttons"))
                .unwrap()
        });
        let anchor = *ids.last().unwrap();
        ctx.memory_mut(|memory| memory.request_focus(anchor));
        frame(&mut app, &ctx, None);
        frame(&mut app, &ctx, Some(egui::Key::Enter));
        assert!(egui::Popup::is_any_open(&ctx));
        assert!(
            app.dialog == Dialog::None,
            "opening Enter must not activate a menu item"
        );
        frame(&mut app, &ctx, None);
        let first = ctx
            .memory(|memory| memory.focused())
            .expect("first menu item focused");
        assert_ne!(
            first, anchor,
            "keyboard-opened menu must focus its first item"
        );
        frame(&mut app, &ctx, Some(egui::Key::ArrowDown));
        frame(&mut app, &ctx, None);
        let second = ctx.memory(|memory| memory.focused()).unwrap();
        assert_ne!(second, first);
        frame(&mut app, &ctx, Some(egui::Key::ArrowUp));
        frame(&mut app, &ctx, None);
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(first));
        for _ in 0..3 {
            frame(&mut app, &ctx, Some(egui::Key::ArrowDown));
            frame(&mut app, &ctx, None);
        }
        let settings_item: egui::Id = ctx.data(|data| {
            data.get_temp(egui::Id::unique("test-overflow-help-item"))
                .unwrap()
        });
        assert_eq!(
            ctx.memory(|memory| memory.focused()),
            Some(settings_item),
            "do not activate an unexpected menu action"
        );
        frame(&mut app, &ctx, Some(egui::Key::Enter));
        assert!(app.dialog == Dialog::Help, "Enter should activate Help");
        app.dialog = Dialog::None;
        ctx.memory_mut(|memory| memory.request_focus(anchor));
        frame(&mut app, &ctx, None);
        frame(&mut app, &ctx, Some(egui::Key::Enter));
        frame(&mut app, &ctx, None);
        let closed_window = frame(&mut app, &ctx, Some(egui::Key::Escape));
        frame(&mut app, &ctx, None);
        assert!(!closed_window, "Escape in popup must not close the viewer");
        assert!(!egui::Popup::is_any_open(&ctx));
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(anchor));

        app.config.privacy.pin_hash = Some("synthetic-pin-hash".into());
        app.unlocked = false;
        frame(&mut app, &ctx, Some(egui::Key::Enter));
        frame(&mut app, &ctx, None);
        for _ in 0..2 {
            frame(&mut app, &ctx, Some(egui::Key::ArrowDown));
            frame(&mut app, &ctx, None);
        }
        frame(&mut app, &ctx, Some(egui::Key::Enter));
        assert!(app.dialog == Dialog::Unlock);
        app.config.privacy.pin_hash = None;
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| app.dialogs(ui.ctx()));
        assert!(app.dialog == Dialog::None);
        ctx.memory_mut(|memory| memory.request_focus(anchor));
        frame(&mut app, &ctx, None);

        assert!(app.dialog == Dialog::None);
        for visible in [false, true] {
            frame(&mut app, &ctx, Some(egui::Key::Enter));
            frame(&mut app, &ctx, None);
            for _ in 0..2 {
                frame(&mut app, &ctx, Some(egui::Key::ArrowDown));
                frame(&mut app, &ctx, None);
            }
            frame(&mut app, &ctx, Some(egui::Key::Enter));
            assert_eq!(app.overlay, visible);
            frame(&mut app, &ctx, None);
            ctx.memory_mut(|memory| memory.request_focus(anchor));
            frame(&mut app, &ctx, None);
        }
        for (key, expected) in [
            (egui::Key::ArrowLeft, ids[ids.len() - 2]),
            (egui::Key::ArrowRight, ids[0]),
        ] {
            ctx.memory_mut(|memory| memory.request_focus(anchor));
            frame(&mut app, &ctx, None);
            frame(&mut app, &ctx, Some(egui::Key::Enter));
            frame(&mut app, &ctx, None);
            assert!(egui::Popup::is_any_open(&ctx));
            frame(&mut app, &ctx, Some(key));
            frame(&mut app, &ctx, None);
            frame(&mut app, &ctx, None);
            assert!(!egui::Popup::is_any_open(&ctx));
            assert_eq!(ctx.memory(|memory| memory.focused()), Some(expected));
            assert!(
                app.ui_collection == crate::gallery::Context::Folder && app.dialog == Dialog::None
            );
        }
        ctx.memory_mut(|memory| memory.request_focus(anchor));
        frame(&mut app, &ctx, None);
        frame(&mut app, &ctx, Some(egui::Key::Space));
        frame(&mut app, &ctx, None);
        assert!(
            egui::Popup::is_any_open(&ctx) && app.dialog == Dialog::None && !app.playing,
            "Space opens menu without starting slideshow"
        );
        for _ in 0..3 {
            frame(&mut app, &ctx, Some(egui::Key::ArrowDown));
            frame(&mut app, &ctx, None);
        }
        let settings_item: egui::Id = ctx.data(|data| {
            data.get_temp(egui::Id::unique("test-overflow-help-item"))
                .unwrap()
        });
        assert_eq!(
            ctx.memory(|memory| memory.focused()),
            Some(settings_item),
            "do not activate an unexpected menu action"
        );
        frame(&mut app, &ctx, Some(egui::Key::Space));
        assert!(
            app.dialog == Dialog::Help,
            "Space should activate the focused menu item"
        );
        app.dialog = Dialog::None;
        ctx.memory_mut(|memory| memory.request_focus(anchor));
        frame(&mut app, &ctx, None);
        let position = ctx.read_response(anchor).unwrap().rect.center();
        for pressed in [true, false] {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1400.0, 800.0),
                    )),
                    events: vec![
                        egui::Event::PointerMoved(position),
                        egui::Event::PointerButton {
                            pos: position,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    app.keyboard(ui.ctx());
                    app.native_header(ui.ctx(), ui.ctx().content_rect(), true);
                },
            );
            output.textures_delta.clear();
        }
        assert!(
            egui::Popup::is_any_open(&ctx),
            "pointer should open overflow menu"
        );
        frame(&mut app, &ctx, Some(egui::Key::ArrowDown));
        frame(&mut app, &ctx, None);
        frame(&mut app, &ctx, None);
        let mouse_focus = ctx
            .memory(|memory| memory.focused())
            .expect("mouse-opened popup should focus a menu item");
        assert_ne!(mouse_focus, anchor, "mouse-opened popup must accept Down");
        let closed_window = frame(&mut app, &ctx, Some(egui::Key::Escape));
        frame(&mut app, &ctx, None);
        assert!(
            !closed_window,
            "Escape in a mouse-opened popup must not close the viewer"
        );
        assert!(!egui::Popup::is_any_open(&ctx));
        assert_eq!(
            ctx.memory(|memory| memory.focused()),
            Some(anchor),
            "Escape must restore the mouse-opened menu anchor"
        );
        frame(&mut app, &ctx, Some(egui::Key::Enter));
        frame(&mut app, &ctx, None);
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(first));
        assert!(!frame(&mut app, &ctx, Some(egui::Key::ArrowUp)));
        frame(&mut app, &ctx, None);
        let quit = ctx.data(|data| {
            data.get_temp(egui::Id::unique("test-overflow-quit-item"))
                .unwrap()
        });
        assert_eq!(
            ctx.memory(|memory| memory.focused()),
            Some(quit),
            "Quit must be the last menu item"
        );
        assert!(
            frame(&mut app, &ctx, Some(egui::Key::Enter)),
            "activating Quit must close the viewer"
        );
    }

    #[test]
    fn header_arrows_only_focus_and_enter_or_space_activate() {
        fn frame(app: &mut Viewer, ctx: &egui::Context, key: Option<egui::Key>) {
            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 800.0));
            let events = key.map_or_else(Vec::new, |key| {
                [true, false]
                    .into_iter()
                    .map(|pressed| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    })
                    .collect()
            });
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events,
                    ..Default::default()
                },
                |ui| app.native_header(ui.ctx(), bounds, true),
            );
            output.textures_delta.clear();
        }
        let temp = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let settings = Settings {
            fullscreen: false,
            auto_reveal_panels: false,
            ..Default::default()
        };
        let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
        let media = media::Worker::start(policy.clone());
        let mut app = Viewer::new_in_context(
            ctx.clone(),
            0,
            String::new(),
            None,
            false,
            settings,
            policy,
            media,
            temp.path().join("settings.json"),
        );
        app.overlay = true;
        app.gallery.expanded = true;
        frame(&mut app, &ctx, None);
        frame(&mut app, &ctx, None);
        let ids = ctx.data(|data| {
            data.get_temp::<Vec<egui::Id>>(egui::Id::unique("header-keyboard-buttons"))
                .unwrap()
        });
        assert_eq!(ids.len(), 7);
        ctx.memory_mut(|memory| memory.request_focus(ids[3]));
        frame(&mut app, &ctx, None);
        for index in [2, 1, 0] {
            frame(&mut app, &ctx, Some(egui::Key::ArrowLeft));
            assert_eq!(ctx.memory(|memory| memory.focused()), Some(ids[index]));
            assert!(app.ui_collection == crate::gallery::Context::Folder);
            assert!(app.gallery.expanded);
        }
        for index in 1..=7 {
            frame(&mut app, &ctx, Some(egui::Key::ArrowRight));
            assert_eq!(ctx.memory(|memory| memory.focused()), Some(ids[index % 7]));
            assert!(app.ui_collection == crate::gallery::Context::Folder);
            assert!(!egui::Popup::is_any_open(&ctx));
        }
        ctx.memory_mut(|memory| memory.request_focus(ids[1]));
        frame(&mut app, &ctx, None);
        frame(&mut app, &ctx, Some(egui::Key::Enter));
        assert!(app.ui_collection == crate::gallery::Context::Favorites);
        ctx.memory_mut(|memory| memory.request_focus(ids[0]));
        frame(&mut app, &ctx, None);
        frame(&mut app, &ctx, Some(egui::Key::Space));
        assert!(app.ui_collection == crate::gallery::Context::Folder);
    }
    #[test]
    fn open_with_menu_focus_waits_for_handlers_and_returns_to_anchor() {
        fn frame(
            app: &mut Viewer,
            ctx: &egui::Context,
            key: Option<egui::Key>,
        ) -> egui::FullOutput {
            let events = key
                .into_iter()
                .flat_map(|key| {
                    [true, false].map(|pressed| egui::Event::Key {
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
                        egui::vec2(900.0, 700.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    app.keyboard(ui.ctx());
                    ui.horizontal(|ui| {
                        ui.button("Before").on_hover_text("Previous action");
                        app.open_with_menu(ui);
                        ui.button("After").on_hover_text("Next action");
                    });
                },
            );
            output.textures_delta.clear();
            output
        }
        let temp = tempfile::tempdir().unwrap();
        let (ctx, mut app) = hint_viewer(Settings::default(), temp.path().join("settings.json"));
        let path = temp.path().join("photo.jpg");
        app.path = Some(path.clone());
        app.displayed_path = Some(path.clone());
        app.open_with_path = Some(path);
        app.open_with_loading = true;
        frame(&mut app, &ctx, None);
        frame(&mut app, &ctx, None);
        let anchor = ctx
            .data(|d| d.get_temp::<egui::Id>(egui::Id::unique("test-open-with-anchor")))
            .unwrap();
        ctx.memory_mut(|m| m.request_focus(anchor));
        frame(&mut app, &ctx, None);
        frame(&mut app, &ctx, Some(egui::Key::Enter));
        frame(&mut app, &ctx, None);
        assert!(egui::Popup::is_any_open(&ctx));
        app.open_with_entries = (0..3)
            .map(|i| OpenWithEntry {
                handler: crate::open_with::Handler {
                    id: format!("fixture-{i}"),
                    name: format!("Application {i}"),
                    recommended: true,
                    icon: None,
                },
                texture: None,
            })
            .collect();
        app.open_with_loading = false;
        frame(&mut app, &ctx, None);
        let output = frame(&mut app, &ctx, None);
        for index in 0..3 {
            let label = format!("Application {index}");
            assert!(output.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(text)
                    if text.galley.text() == label
                        && shape.clip_rect.contains_rect(text.galley.rect.translate(text.pos.to_vec2())))
            }), "Short menu should show the whole row for {label}");
        }
        let first = ctx.memory(|m| m.focused()).unwrap();
        assert_ne!(first, anchor);
        frame(&mut app, &ctx, Some(egui::Key::ArrowDown));
        let second = ctx.memory(|m| m.focused()).unwrap();
        assert_ne!(first, second);
        frame(&mut app, &ctx, Some(egui::Key::ArrowUp));
        assert_eq!(ctx.memory(|m| m.focused()), Some(first));
        frame(&mut app, &ctx, Some(egui::Key::Escape));
        frame(&mut app, &ctx, None);
        assert_eq!(ctx.memory(|m| m.focused()), Some(anchor));
        assert!(!egui::Popup::is_any_open(&ctx));
        assert!(!app.playing);
        for key in [egui::Key::ArrowLeft, egui::Key::ArrowRight] {
            ctx.memory_mut(|m| m.request_focus(anchor));
            frame(&mut app, &ctx, None);
            frame(&mut app, &ctx, Some(egui::Key::Enter));
            frame(&mut app, &ctx, None);
            frame(&mut app, &ctx, Some(key));
            frame(&mut app, &ctx, None);
            assert!(!egui::Popup::is_any_open(&ctx));
            assert_ne!(ctx.memory(|m| m.focused()), Some(anchor));
            assert!(app.dialog == Dialog::None && !app.playing);
        }
    }

    fn hint_viewer(mut config: Settings, path: PathBuf) -> (egui::Context, Viewer) {
        // These shortcut-hint tests exercise the ordinary viewer after first run.
        config.association_prompt_seen = true;
        let ctx = egui::Context::default();
        let policy = Arc::new(RwLock::new(privacy::snapshot(&config.privacy, false)));
        let media = media::Worker::start(policy.clone());
        let app = Viewer::new_in_context(
            ctx.clone(),
            0,
            String::new(),
            None,
            false,
            config,
            policy,
            media,
            path,
        );
        (ctx, app)
    }

    #[test]
    fn update_button_fits_the_header_and_matches_its_theme() {
        for (theme, width, scale) in [
            (crate::settings::ThemeMode::Dark, 1200.0, 1.0),
            (crate::settings::ThemeMode::Light, 620.0, 1.25),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let (ctx, mut app) = hint_viewer(
                Settings {
                    theme_mode: theme,
                    font_size: if scale > 1.0 { 20.0 } else { 14.0 },
                    auto_reveal_panels: false,
                    ..Default::default()
                },
                temp.path().join("settings.json"),
            );
            ctx.set_pixels_per_point(scale);
            app.overlay = true;
            app.updates.release = Some(crate::updates::test_release());
            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 460.0));
            for _ in 0..3 {
                let mut frame = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        ..Default::default()
                    },
                    |_| app.native_header(&ctx, bounds, true),
                );
                frame.textures_delta.clear();
            }
            let button: egui::Rect = ctx
                .data(|data| data.get_temp(egui::Id::unique("test-update-button")))
                .unwrap();
            let (_, viewport): (egui::Vec2, egui::Rect) = ctx.data(|data| {
                data.get_temp(egui::Id::unique("test-header-scroll"))
                    .unwrap()
            });
            assert!(
                viewport.contains_rect(button),
                "button {button:?}, viewport {viewport:?}"
            );
            let color = crate::theme::update_warning(&ctx);
            assert!(color.r() > color.g() && color.g() > color.b());
            assert_eq!(crate::theme::on_update_warning(&ctx), egui::Color32::BLACK);
        }
    }

    #[test]
    fn header_retains_reachable_controls_and_moves_hidden_focus_to_menu() {
        for fullscreen in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let (ctx, mut app) = hint_viewer(
                Settings {
                    fullscreen,
                    auto_reveal_panels: false,
                    ..Default::default()
                },
                temp.path().join("settings.json"),
            );
            app.overlay = true;
            let render = |app: &mut Viewer, width: f32| {
                let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 800.0));
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        ..Default::default()
                    },
                    |_ui| app.native_header(&ctx, bounds, true),
                );
                output.textures_delta.clear();
            };
            render(&mut app, 1400.0);
            render(&mut app, 1400.0);
            let wide: Vec<egui::Id> = ctx.data(|d| {
                d.get_temp(egui::Id::unique("header-keyboard-buttons"))
                    .unwrap()
            });
            assert_eq!(wide.len(), 7);
            let settings = wide[wide.len() - 2];
            if fullscreen {
                render(&mut app, 420.0);
                let (visible, labels): ([bool; 6], [bool; 6]) = ctx.data(|d| {
                    d.get_temp(egui::Id::unique("test-header-visibility"))
                        .unwrap()
                });
                assert!(visible.iter().all(|shown| *shown));
                assert!(labels.iter().any(|shown| !shown));
                render(&mut app, 1400.0);
            }
            ctx.memory_mut(|m| m.request_focus(settings));
            let narrow_width = if fullscreen || !cfg!(windows) {
                240.0
            } else {
                420.0
            };
            render(&mut app, narrow_width);
            render(&mut app, narrow_width);
            let narrow: Vec<egui::Id> = ctx.data(|d| {
                d.get_temp(egui::Id::unique("header-keyboard-buttons"))
                    .unwrap()
            });
            let menu = *narrow.last().unwrap();
            assert!(!narrow.contains(&settings));
            assert_eq!(ctx.memory(|m| m.focused()), Some(menu));
            let (_, clip): (egui::Vec2, egui::Rect) =
                ctx.data(|d| d.get_temp(egui::Id::unique("test-header-scroll")).unwrap());
            let offset: f32 = ctx.data(|d| {
                d.get_temp(egui::Id::unique("test-header-scroll-offset"))
                    .unwrap()
            });
            assert!(
                offset.abs() < 0.1,
                "header retained a scroll offset: {offset}"
            );
            for id in &narrow {
                let rect = ctx.read_response(*id).unwrap().rect;
                assert!(
                    rect.left() >= clip.left() - 1.0 && rect.right() <= clip.right() + 1.0,
                    "{width:?} {rect:?} {clip:?}",
                    width = narrow_width
                );
            }
            let (visible, labels): ([bool; 6], [bool; 6]) = ctx.data(|d| {
                d.get_temp(egui::Id::unique("test-header-visibility"))
                    .unwrap()
            });
            assert!(!visible[5]);
            assert!(
                labels.iter().all(|shown| !shown),
                "labels must collapse before hiding actions"
            );
        }
    }
    #[test]
    fn controls_onboarding_uses_actual_bindings_and_manual_visibility_is_independent() {
        let mut config = Settings::default();
        assert_eq!(controls_restore_kind(&config), Some(true));
        config.shortcuts.insert(
            crate::shortcuts::Action::Overlay,
            vec![crate::shortcuts::Binding {
                key: "F8".into(),
                ctrl: true,
                ..Default::default()
            }],
        );
        assert!(
            controls_restore_text(&config, true)
                .ends_with(&format!("nebo stiskněte {PRIMARY_MODIFIER}+F8"))
        );
        assert_eq!(
            controls_restore_text(&config, false),
            format!("Ovládání · {PRIMARY_MODIFIER}+F8")
        );
        config
            .shortcuts
            .insert(crate::shortcuts::Action::Overlay, vec![]);
        assert!(!controls_restore_text(&config, true).contains("stiskněte"));
        config.controls_hint_learned = true;
        assert_eq!(controls_restore_kind(&config), None);
        config.auto_reveal_panels = false;
        assert_eq!(controls_restore_kind(&config), Some(false));
        config.show_controls_button = false;
        assert_eq!(controls_restore_kind(&config), None);
        config.auto_reveal_panels = true;
        assert_eq!(controls_restore_kind(&config), None);
    }
    #[test]
    fn controls_onboarding_hover_is_persisted_once_and_survives_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let (ctx, mut app) = hint_viewer(Settings::default(), path.clone());
        app.photo_in_flight = true;
        assert!(
            !app.restore_button_ready(&ctx),
            "first photo has priority over onboarding"
        );
        app.photo_in_flight = false;
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0));
        app.first_photo_at = Some(Instant::now() - Duration::from_secs(1));
        for (time, pos, loading, expected) in [
            (1.0, egui::pos2(500.0, 12.0), true, false),
            (2.0, egui::pos2(500.0, 350.0), false, false),
            (3.0, egui::pos2(500.0, 12.0), false, true),
        ] {
            app.photo_in_flight = loading;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    time: Some(time),
                    events: vec![egui::Event::PointerMoved(pos)],
                    ..Default::default()
                },
                |ui| app.update_hover_panels(ui.ctx(), rect),
            );
            output.textures_delta.clear();
            assert_eq!(app.config.controls_hint_learned, expected);
        }
        app.settings_writer.flush();
        let saved = std::fs::read(&path).unwrap();
        let restored: Settings = serde_json::from_slice(&saved).unwrap();
        assert!(restored.controls_hint_learned);
        assert_eq!(controls_restore_kind(&restored), None);
        app.config.ui_zoom = 1.3;
        app.acknowledge_controls_hint();
        assert_eq!(
            std::fs::read(path).unwrap(),
            saved,
            "discovered state must not save on every frame"
        );
    }
    #[test]
    fn controls_onboarding_acknowledges_rebound_shortcut_not_old_h() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Settings::default();
        config.shortcuts.insert(
            crate::shortcuts::Action::Overlay,
            vec![crate::shortcuts::Binding {
                key: "F8".into(),
                ..Default::default()
            }],
        );
        let path = dir.path().join("settings.json");
        let (ctx, mut app) = hint_viewer(config, path.clone());
        for (key, expected) in [(egui::Key::H, false), (egui::Key::F8, true)] {
            let mut output = ctx.run_ui(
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
                |ui| app.keyboard(ui.ctx()),
            );
            output.textures_delta.clear();
            assert_eq!(app.config.controls_hint_learned, expected);
        }
        app.settings_writer.flush();
        let restored: Settings = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert!(restored.controls_hint_learned);
    }
    #[test]
    fn controls_manual_button_context_menu_hides_and_persists() {
        fn hide_text(shape: &egui::Shape) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == "Skrýt" => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(hide_text),
                _ => None,
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let (ctx, mut app) = hint_viewer(
            Settings {
                auto_reveal_panels: false,
                ..Default::default()
            },
            path.clone(),
        );
        let mut time = 0.0;
        let mut run = |app: &mut Viewer, events| {
            time += 0.1;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 700.0),
                    )),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| app.controls_restore_button(ui.ctx(), 0.0),
            );
            output.textures_delta.clear();
            output
        };
        let button = |pos, button, pressed| egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        run(&mut app, vec![]);
        run(&mut app, vec![]);
        let position = ctx
            .memory(|m| m.area_rect(egui::Id::unique("restore-ui")))
            .unwrap()
            .center();
        run(&mut app, vec![egui::Event::PointerMoved(position)]);
        run(
            &mut app,
            vec![
                egui::Event::PointerMoved(position),
                button(position, egui::PointerButton::Secondary, true),
            ],
        );
        run(
            &mut app,
            vec![button(position, egui::PointerButton::Secondary, false)],
        );
        let output = run(&mut app, vec![]);
        let hide = output
            .shapes
            .iter()
            .find_map(|s| hide_text(&s.shape))
            .expect("manual button context menu missing");
        run(
            &mut app,
            vec![
                egui::Event::PointerMoved(hide),
                button(hide, egui::PointerButton::Primary, true),
            ],
        );
        run(
            &mut app,
            vec![button(hide, egui::PointerButton::Primary, false)],
        );
        assert!(!app.config.show_controls_button);
        assert_eq!(controls_restore_kind(&app.config), None);
        app.settings_writer.flush();
        let saved: Settings = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert!(!saved.show_controls_button);
    }
    #[test]
    fn welcome_shows_the_header_without_the_photo_dock() {
        for fullscreen in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let (ctx, mut app) = hint_viewer(
                Settings {
                    fullscreen,
                    auto_reveal_panels: false,
                    reduce_motion: true,
                    ..Settings::default()
                },
                temp.path().join("settings.json"),
            );
            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0));
            for overlay in [false, true] {
                app.overlay = overlay;
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        ..Default::default()
                    },
                    |ui| {
                        app.update_hover_panels(ui.ctx(), bounds);
                        app.toolbar(ui.ctx(), bounds, None);
                    },
                );
                output.textures_delta.clear();
                assert_eq!(app.top_controls_alpha(), 1.0);
                assert!(app.dock_rect.is_none());
            }
        }
    }

    #[test]
    fn labeled_dock_stays_inside_narrow_window_in_one_row() {
        for width in [760.0, 1280.0] {
            let temp = tempfile::tempdir().unwrap();
            let ctx = egui::Context::default();
            let config = Settings {
                bottom_action_labels: true,
                ..Default::default()
            };
            let policy = Arc::new(RwLock::new(privacy::snapshot(&config.privacy, false)));
            let media = media::Worker::start(policy.clone());
            let mut app = Viewer::new_in_context(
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
            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 720.0));
            for _ in 0..3 {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        ..Default::default()
                    },
                    |ui| app.photo_dock(ui.ctx(), bounds),
                );
                output.textures_delta.clear();
            }
            let dock = app.dock_rect.unwrap();
            assert!(
                dock.left() >= bounds.left() && dock.right() <= bounds.right(),
                "{dock:?}"
            );
            assert!(
                dock.height() <= 64.0,
                "dock must stay a single row: {dock:?}"
            );
        }
    }

    #[test]
    fn hover_edges_reveal_independent_panels_with_exit_grace() {
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0));
        let mut hover = HoverPanels::default();
        hover.update(
            rect,
            Some(egui::pos2(400.0, 350.0)),
            64.0,
            Some(&test_floating_zones(rect)),
            false,
            1.0,
        );
        assert!(!hover.top && !hover.bottom);
        hover.update(
            rect,
            Some(egui::pos2(400.0, 12.0)),
            64.0,
            Some(&test_floating_zones(rect)),
            false,
            2.0,
        );
        assert!(hover.top && !hover.bottom);
        hover.update(
            rect,
            Some(egui::pos2(400.0, 60.0)),
            64.0,
            Some(&test_floating_zones(rect)),
            false,
            2.5,
        );
        assert!(
            hover.top && !hover.bottom,
            "header remains usable after edge entry"
        );
        hover.update(
            rect,
            None,
            64.0,
            Some(&test_floating_zones(rect)),
            false,
            3.2,
        );
        assert!(!hover.top && !hover.bottom);
        hover.update(
            rect,
            Some(egui::pos2(400.0, 550.0)),
            64.0,
            Some(&test_floating_zones(rect)),
            false,
            4.0,
        );
        assert!(!hover.top && hover.bottom);
        hover.update(
            rect,
            Some(egui::pos2(400.0, 550.0)),
            64.0,
            Some(&test_floating_zones(rect)),
            false,
            4.4,
        );
        assert!(
            hover.bottom,
            "moving into filmstrip/dock must keep it usable"
        );
        hover.update(
            rect,
            None,
            64.0,
            Some(&test_floating_zones(rect)),
            true,
            5.2,
        );
        assert!(
            hover.bottom,
            "an open popup keeps its originating panel alive"
        );
        hover.update(
            rect,
            None,
            64.0,
            Some(&test_floating_zones(rect)),
            false,
            6.0,
        );
        assert!(!hover.top && !hover.bottom);
    }

    #[test]
    fn dock_and_strip_reveal_independently_and_keep_focus() {
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0));
        let mut hover = HoverPanels::default();
        hover.update(
            rect,
            Some(egui::pos2(500.0, 550.0)),
            64.0,
            Some(&test_floating_zones(rect)),
            false,
            1.0,
        );
        assert!(hover.bottom && !hover.strip);
        hover.update(
            rect,
            Some(egui::pos2(500.0, 620.0)),
            64.0,
            Some(&test_floating_zones(rect)),
            false,
            1.1,
        );
        assert!(!hover.bottom && hover.strip);
        hover.update(
            rect,
            Some(egui::pos2(500.0, 350.0)),
            64.0,
            Some(&test_floating_zones(rect)),
            false,
            1.4,
        );
        assert!(hover.strip, "exit grace retains the last panel");
        hover.update(
            rect,
            Some(egui::pos2(500.0, 350.0)),
            64.0,
            Some(&test_floating_zones(rect)),
            false,
            1.9,
        );
        assert!(!hover.bottom && !hover.strip);
        hover.update(
            rect,
            Some(egui::pos2(500.0, 550.0)),
            64.0,
            Some(&test_floating_zones(rect)),
            false,
            2.0,
        );
        hover.update(
            rect,
            Some(egui::pos2(500.0, 620.0)),
            64.0,
            Some(&test_floating_zones(rect)),
            true,
            2.8,
        );
        assert!(
            hover.bottom && hover.strip,
            "focused control or popup keeps its panel usable"
        );
        hover.update(
            rect,
            None,
            64.0,
            Some(&test_floating_zones(rect)),
            true,
            4.0,
        );
        assert!(hover.bottom && hover.strip);
        hover.update(
            rect,
            None,
            64.0,
            Some(&test_floating_zones(rect)),
            false,
            5.0,
        );
        assert!(!hover.bottom && !hover.strip);
    }

    #[test]
    fn keyboard_focus_and_popup_keep_dock_revealed() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut app) = hint_viewer(Settings::default(), dir.path().join("settings.json"));
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0));
        let focus = egui::Id::unique("dock-focus-test");
        let popup = egui::Id::unique("dock-popup-test");
        let run = |app: &mut Viewer, time, pos| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    time: Some(time),
                    events: vec![egui::Event::PointerMoved(pos)],
                    ..Default::default()
                },
                |ui| {
                    ui.interact(
                        egui::Rect::from_min_size(egui::pos2(5.0, 5.0), egui::vec2(10.0, 10.0)),
                        focus,
                        egui::Sense::click(),
                    );
                    app.update_hover_panels(ui.ctx(), rect);
                },
            );
            output.textures_delta.clear();
        };
        run(&mut app, 1.0, egui::pos2(500.0, 550.0));
        ctx.memory_mut(|memory| memory.request_focus(focus));
        app.ui_keyboard_focus = true;
        run(&mut app, 2.0, egui::pos2(500.0, 620.0));
        assert!(app.bottom_controls_visible() && app.strip_controls_visible());
        ctx.memory_mut(|memory| memory.surrender_focus(focus));
        app.ui_keyboard_focus = false;
        egui::Popup::open_id(&ctx, popup);
        assert!(egui::Popup::is_any_open(&ctx));
        run(&mut app, 3.0, egui::pos2(500.0, 350.0));
        assert!(app.bottom_controls_visible() && app.strip_controls_visible());
    }

    #[test]
    fn dock_and_strip_opacity_fade_separately_and_reduced_motion_is_instant() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut app) = hint_viewer(Settings::default(), dir.path().join("settings.json"));
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0));
        let run = |app: &mut Viewer, time, pos| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    time: Some(time),
                    events: vec![egui::Event::PointerMoved(pos)],
                    ..Default::default()
                },
                |ui| app.update_hover_panels(ui.ctx(), rect),
            );
            output.textures_delta.clear();
            (app.bottom_controls_alpha(), app.strip_controls_alpha())
        };
        run(&mut app, 1.0, egui::pos2(500.0, 350.0));
        run(&mut app, 2.0, egui::pos2(500.0, 550.0));
        let (dock, strip) = run(&mut app, 2.05, egui::pos2(500.0, 550.0));
        assert!(dock > 0.0 && dock < 1.0 && strip == 0.0);
        run(&mut app, 2.5, egui::pos2(500.0, 550.0));
        run(&mut app, 3.0, egui::pos2(500.0, 620.0));
        let (dock, strip) = run(&mut app, 3.05, egui::pos2(500.0, 620.0));
        assert!(dock > 0.0 && dock < 1.0 && strip > 0.0 && strip < 1.0);
        assert_eq!(run(&mut app, 3.5, egui::pos2(500.0, 620.0)), (0.0, 1.0));
        app.config.reduce_motion = true;
        assert_eq!(run(&mut app, 4.0, egui::pos2(500.0, 550.0)), (1.0, 0.0));
        assert_eq!(run(&mut app, 4.1, egui::pos2(500.0, 620.0)), (0.0, 1.0));
        run(&mut app, 5.0, egui::pos2(500.0, 350.0));
        assert_eq!(run(&mut app, 6.0, egui::pos2(500.0, 350.0)), (0.0, 0.0));
    }

    #[test]
    fn window_header_background_is_identical_when_maximized() {
        fn background(maximized: bool, fullscreen: bool) -> (egui::epaint::RectShape, egui::Rect) {
            fn find(
                shape: &egui::Shape,
                rect: egui::Rect,
                fill: Color32,
            ) -> Option<egui::epaint::RectShape> {
                match shape {
                    egui::Shape::Rect(shape) if shape.rect == rect && shape.fill == fill => {
                        Some(shape.clone())
                    }
                    egui::Shape::Vec(shapes) => {
                        shapes.iter().find_map(|shape| find(shape, rect, fill))
                    }
                    _ => None,
                }
            }
            let temp = tempfile::tempdir().unwrap();
            let ctx = egui::Context::default();
            let config = Settings {
                fullscreen,
                glass_panels: true,
                reduce_motion: true,
                theme_mode: crate::settings::ThemeMode::Dark,
                ..Default::default()
            };
            let policy = Arc::new(RwLock::new(privacy::snapshot(&config.privacy, false)));
            let media = media::Worker::start(policy.clone());
            let mut app = Viewer::new_in_context(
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
            app.hover_panels.top_alpha = 1.0;
            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0));
            let mut result = None;
            for frame in 0..3 {
                let mut input = egui::RawInput {
                    screen_rect: Some(bounds),
                    time: Some(frame as f64 * 0.1),
                    events: vec![egui::Event::PointerMoved(egui::pos2(500.0, 500.0))],
                    ..Default::default()
                };
                input
                    .viewports
                    .get_mut(&egui::ViewportId::ROOT)
                    .unwrap()
                    .maximized = Some(maximized);
                let mut output = ctx.run_ui(input, |ui| {
                    assert_eq!(ui.ctx().input(|i| i.viewport().maximized), Some(maximized));
                    app.native_header(ui.ctx(), bounds, true);
                });
                let floating = app.uses_floating_header();
                let header = egui::Rect::from_min_size(
                    bounds.min
                        + if floating {
                            egui::vec2(12.0, 12.0)
                        } else {
                            Vec2::ZERO
                        },
                    egui::vec2(
                        if floating {
                            floating_header_width(&ctx, bounds)
                        } else {
                            bounds.width()
                        },
                        if floating {
                            HEADER
                        } else {
                            app.window_header_height(&ctx)
                        },
                    ),
                );
                let fill = crate::theme::glass_tint(&ctx);
                result = output.shapes.iter().find_map(|clipped| {
                    find(&clipped.shape, header, fill).map(|shape| (shape, clipped.clip_rect))
                });
                output.textures_delta.clear();
            }
            result.expect("rounded glass header background")
        }
        let restored = background(false, false);
        let maximized = background(true, false);
        assert_eq!(restored, maximized);
        assert_eq!(
            restored.0.corner_radius,
            egui::CornerRadius::same(if cfg!(windows) { 0 } else { 14 })
        );
        let floating = background(false, true);
        assert_eq!(floating.0.corner_radius, egui::CornerRadius::same(14));
    }

    #[cfg(windows)]
    #[test]
    fn window_header_drag_from_title_requests_native_move() {
        let directory = tempfile::tempdir().unwrap();
        let (ctx, mut app) = hint_viewer(
            Settings {
                fullscreen: false,
                ..Default::default()
            },
            directory.path().join("settings.json"),
        );
        app.hover_panels.top_alpha = 1.0;
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0));
        let render = |app: &mut Viewer, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events,
                    ..Default::default()
                },
                |ui| app.native_header(ui.ctx(), bounds, true),
            );
            output.textures_delta.clear();
            output
        };
        render(&mut app, vec![]);
        let title: egui::Rect = ctx
            .data(|d| d.get_temp(egui::Id::unique("test-window-title-rect")))
            .unwrap();
        let start = title.center();
        render(&mut app, vec![egui::Event::PointerMoved(start)]);
        render(
            &mut app,
            vec![egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let moved = render(
            &mut app,
            vec![egui::Event::PointerMoved(start + egui::vec2(24.0, 2.0))],
        );
        assert!(moved.viewport_output.values().any(|viewport| {
            viewport
                .commands
                .iter()
                .any(|command| matches!(command, egui::ViewportCommand::StartDrag))
        }));
    }

    #[test]
    fn window_header_fades_controls_but_not_title_or_caption() {
        let temp = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let config = Settings::default();
        let policy = Arc::new(RwLock::new(privacy::snapshot(&config.privacy, false)));
        let media = media::Worker::start(policy.clone());
        let mut app = Viewer::new_in_context(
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
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0));
        app.hover_panels.top_alpha = 0.5;
        for full in [false, true] {
            app.config.fullscreen = full;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    ..Default::default()
                },
                |ui| app.native_header(ui.ctx(), rect, true),
            );
            output.textures_delta.clear();
            let (title, controls) = ctx.data_mut(|data| {
                (
                    data.get_temp::<f32>(egui::Id::unique("test-header-title-opacity"))
                        .unwrap(),
                    data.get_temp::<f32>(egui::Id::unique("test-header-controls-opacity"))
                        .unwrap(),
                )
            });
            assert!(title > 0.0);
            assert_eq!(
                controls,
                title * if app.uses_floating_header() { 1.0 } else { 0.5 }
            );
        }
    }

    #[test]
    fn hover_panels_fade_in_and_out_without_disappearing_immediately() {
        let temp = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let config = Settings::default();
        let policy = Arc::new(RwLock::new(privacy::snapshot(&config.privacy, false)));
        let media = media::Worker::start(policy.clone());
        let mut app = Viewer::new_in_context(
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
        app.content_requested = true;
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0));
        let mut run = |time, position| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    time: Some(time),
                    events: vec![egui::Event::PointerMoved(position)],
                    ..Default::default()
                },
                |ui| app.update_hover_panels(ui.ctx(), rect),
            );
            output.textures_delta.clear();
            app.top_controls_alpha()
        };
        let middle = egui::pos2(500.0, 350.0);
        let edge = egui::pos2(250.0, 12.0);
        assert_eq!(run(1.0, middle), 0.0);
        let _ = run(2.0, edge);
        let appearing = run(2.05, edge);
        assert!(appearing > 0.0 && appearing < 1.0);
        assert_eq!(run(2.5, edge), 1.0);
        let _ = run(3.2, middle);
        let fading = run(3.25, middle);
        assert!(fading > 0.0 && fading < 1.0);
        assert_eq!(run(3.7, middle), 0.0);
    }

    #[test]
    fn h_pins_hover_controls_until_pressed_again_and_disabling_auto_clears_hover() {
        let temp = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let config = Settings {
            auto_reveal_panels: true,
            ..Default::default()
        };
        let policy = Arc::new(RwLock::new(privacy::snapshot(&config.privacy, false)));
        let media = media::Worker::start(policy.clone());
        let mut app = Viewer::new_in_context(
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
        app.content_requested = true;
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0));
        let run = |app: &mut Viewer, time, position, h| {
            let mut events = vec![egui::Event::PointerMoved(position)];
            if h {
                for pressed in [true, false] {
                    events.push(egui::Event::Key {
                        key: egui::Key::H,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
            }
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    app.keyboard(ui.ctx());
                    app.update_hover_panels(ui.ctx(), rect);
                },
            );
            output.textures_delta.clear();
        };
        run(&mut app, 1.0, egui::pos2(250.0, 12.0), false);
        assert!(app.top_controls_visible() && !app.bottom_controls_visible());
        assert!(
            !app.overlay,
            "hover must not change the persistent H toggle"
        );
        run(&mut app, 2.0, egui::pos2(500.0, 350.0), true);
        run(&mut app, 20.0, egui::pos2(500.0, 350.0), false);
        assert!(
            app.overlay
                && app.top_controls_visible()
                && app.info_controls_visible()
                && app.bottom_controls_visible()
                && app.strip_controls_visible()
        );
        run(&mut app, 21.0, egui::pos2(500.0, 350.0), true);
        assert!(!app.any_controls_visible());
        run(&mut app, 22.0, egui::pos2(500.0, 550.0), false);
        assert!(!app.top_controls_visible() && app.bottom_controls_visible());
        app.config.auto_reveal_panels = false;
        run(&mut app, 22.1, egui::pos2(500.0, 550.0), false);
        assert!(!app.any_controls_visible());
        app.gallery.expanded = true;
        run(&mut app, 23.0, egui::pos2(500.0, 350.0), false);
        assert!(app.strip_controls_visible() && app.bottom_controls_visible());
        app.gallery.expanded = false;
        app.dialog = Dialog::Settings;
        run(&mut app, 24.0, egui::pos2(500.0, 350.0), false);
        assert!(!app.any_controls_visible());
        app.dialog = Dialog::Move;
        run(&mut app, 25.0, egui::pos2(500.0, 350.0), false);
        assert!(!app.any_controls_visible());
    }

    #[test]
    fn startup_header_group_remains_bounded_on_first_control_frames() {
        for fullscreen in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let ctx = egui::Context::default();
            let config = crate::settings::Settings {
                fullscreen,
                font_size: 14.0,
                ui_zoom: 1.0,
                auto_reveal_panels: false,
                ..Default::default()
            };
            let policy = Arc::new(RwLock::new(crate::privacy::snapshot(
                &config.privacy,
                false,
            )));
            let media = crate::media::Worker::start(policy.clone());
            let mut app = Viewer::new_in_context(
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
            let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 700.0));
            for frame in 0..5 {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(rect),
                        time: Some(frame as f64 * 0.016),
                        ..Default::default()
                    },
                    |ui| {
                        app.native_header(ui.ctx(), rect, frame > 0);
                    },
                );
                if app.uses_floating_header() && frame == 0 {
                    assert!(
                        ctx.data_mut(|data| data.get_temp::<(Vec2, egui::Rect)>(egui::Id::unique(
                            "test-header-scroll"
                        )))
                        .is_none()
                    );
                    assert!(
                        ctx.memory(|memory| memory.area_rect(egui::Id::unique("native-header")))
                            .is_none()
                    );
                    output.textures_delta.clear();
                    continue;
                }
                let (content, viewport) = ctx
                    .data_mut(|data| {
                        data.get_temp::<(Vec2, egui::Rect)>(egui::Id::unique("test-header-scroll"))
                    })
                    .unwrap();
                assert!(
                    content.x <= viewport.width(),
                    "unexpected overflow on frame {frame}: {content:?} / {viewport:?}"
                );
                assert!(
                    content.y <= viewport.height(),
                    "header content exceeds height on frame {frame}: {content:?} / {viewport:?}"
                );
                if frame > 0 {
                    let group = ctx
                        .data_mut(|data| {
                            data.get_temp::<egui::Rect>(egui::Id::unique("test-header-group"))
                        })
                        .unwrap();
                    assert!(
                        group.width() > 200.0 && group.width() < 400.0,
                        "unexpected group width on frame {frame}: {group:?}"
                    );
                    assert!(
                        group.top() >= viewport.top() && group.bottom() <= viewport.bottom(),
                        "group outside header on frame {frame}: {group:?} / {viewport:?}"
                    );
                }
                output.textures_delta.clear();
            }
        }
    }

    #[test]
    fn hints_follow_rebinding_and_empty_assignment() {
        let ctx = egui::Context::default();
        let mut map = crate::shortcuts::Overrides::new();
        map.insert(
            crate::shortcuts::Action::Gallery,
            vec![crate::shortcuts::Binding {
                key: "F6".into(),
                ctrl: true,
                shift: false,
                alt: false,
            }],
        );
        crate::shortcuts::publish(&ctx, &map);
        assert_eq!(
            shortcut_hint(&ctx, "Galerie · G", crate::shortcuts::Action::Gallery),
            format!("Galerie · {PRIMARY_MODIFIER}+F6")
        );
        map.insert(crate::shortcuts::Action::Gallery, vec![]);
        crate::shortcuts::publish(&ctx, &map);
        assert_eq!(
            shortcut_hint(&ctx, "Galerie · G", crate::shortcuts::Action::Gallery),
            "Galerie"
        );
    }
}
