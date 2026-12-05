//! Explicit gallery targets. The viewer validates the originating generation before dispatch.
use super::{Context, Item};
use crate::localization::text as tr;
use crate::shortcuts::Action;
use eframe::egui;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ActionKind {
    Probe,
    Info,
    Favorite,
    Rename,
    Move,
    Delete,
    RotateClockwise,
    RotateCounterclockwise,
    Crop,
    Copy,
    OpenWith,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    Grid,
    Strip,
}

#[derive(Clone)]
pub(crate) struct PhotoAction {
    pub item: Item,
    pub kind: ActionKind,
    pub context: Context,
    pub generation: u64,
    pub origin: Origin,
}

/// One persistent toggle state for both hover and keyboard-selected cards.
/// Hover controls visibility only; it must never invert the favorite color.
pub(crate) fn paint_favorite(
    ui: &egui::Ui,
    id: egui::Id,
    rect: egui::Rect,
    favorite: bool,
    hovered: bool,
    reduced_motion: bool,
) {
    let duration = if reduced_motion { 0.0 } else { 0.16 };
    let alpha = ui
        .ctx()
        .animate_bool_with_time(id.with("visible"), favorite || hovered, duration);
    let selected = ui
        .ctx()
        .animate_bool_with_time(id.with("selected"), favorite, duration);
    if alpha <= 0.0 {
        return;
    }
    let center = rect.center();
    let points: Vec<_> = (0..10)
        .map(|i| {
            let angle = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
            let radius = if i % 2 == 0 { 10.0 } else { 4.5 };
            center + egui::vec2(angle.cos() * radius, angle.sin() * radius)
        })
        .collect();
    let color = egui::Color32::from_rgba_unmultiplied(
        255,
        egui::lerp(255.0..=211.0, selected).round() as u8,
        egui::lerp(255.0..=45.0, selected).round() as u8,
        (egui::lerp(165.0..=255.0, selected) * alpha).round() as u8,
    );
    // One mesh avoids antialiased internal seams in the translucent fill.
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, color);
    for point in &points {
        mesh.colored_vertex(*point, color);
    }
    for i in 0..10u32 {
        mesh.add_triangle(0, i + 1, (i + 1) % 10 + 1);
    }
    ui.painter().add(egui::Shape::mesh(mesh));
    ui.painter().add(egui::Shape::closed_line(
        points,
        egui::Stroke::new(
            1.6,
            egui::Color32::from_black_alpha((245.0 * alpha).round() as u8),
        ),
    ));
}

pub(crate) const KEY_ACTIONS: [(Action, ActionKind); 9] = [
    (Action::PhotoInfo, ActionKind::Info),
    (Action::Favorite, ActionKind::Favorite),
    (Action::Rename, ActionKind::Rename),
    (Action::Move, ActionKind::Move),
    (Action::Delete, ActionKind::Delete),
    (Action::RotateClockwise, ActionKind::RotateClockwise),
    (
        Action::RotateCounterclockwise,
        ActionKind::RotateCounterclockwise,
    ),
    (Action::Crop, ActionKind::Crop),
    (Action::Copy, ActionKind::Copy),
];

pub(super) fn enqueue(queue: &mut VecDeque<PhotoAction>, action: PhotoAction) {
    const MAX_PENDING: usize = 16;
    if queue.len() < MAX_PENDING {
        queue.push_back(action);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn context_menu(
    response: &egui::Response,
    item: &Item,
    context: Context,
    generation: u64,
    full: bool,
    favorite: bool,
    capabilities: (bool, bool),
    queue: &mut VecDeque<PhotoAction>,
) {
    crate::menu_navigation::context_menu(response, |ui, navigation| {
        let mut row = |ui: &mut egui::Ui,
                       label: &str,
                       kind: ActionKind,
                       shortcut: Option<Action>| {
            let hint = shortcut
                .map(|action| {
                    crate::shortcuts::bindings(&crate::shortcuts::current(ui.ctx()), &action)
                        .iter()
                        .map(crate::shortcuts::Binding::display)
                        .collect::<Vec<_>>()
                        .join(" / ")
                })
                .unwrap_or_default();
            let enabled = match kind {
                ActionKind::Delete => crate::deletion::available(),
                ActionKind::OpenWith => crate::open_with::available(),
                ActionKind::Copy => crate::clipboard::available(),
                ActionKind::Crop => capabilities.0,
                ActionKind::RotateClockwise | ActionKind::RotateCounterclockwise => capabilities.1,
                _ => true,
            };
            let clicked = navigation
                .item(ui.add_enabled(enabled, egui::Button::new(label).shortcut_text(hint)))
                .clicked();
            if clicked {
                enqueue(
                    queue,
                    PhotoAction {
                        item: item.clone(),
                        kind,
                        context,
                        generation,
                        origin: if full { Origin::Grid } else { Origin::Strip },
                    },
                );
                ui.close();
            }
        };
        row(
            ui,
            tr("information"),
            ActionKind::Info,
            Some(Action::PhotoInfo),
        );
        ui.separator();
        row(
            ui,
            if favorite {
                tr("remove-from-favorites")
            } else {
                tr("add-to-favorites")
            },
            ActionKind::Favorite,
            Some(Action::Favorite),
        );
        row(ui, tr("rename"), ActionKind::Rename, Some(Action::Rename));
        row(ui, tr("move"), ActionKind::Move, Some(Action::Move));
        row(ui, tr("delete"), ActionKind::Delete, Some(Action::Delete));
        ui.separator();
        row(
            ui,
            tr("rotate-clockwise"),
            ActionKind::RotateClockwise,
            Some(Action::RotateClockwise),
        );
        row(
            ui,
            tr("rotate-counterclockwise"),
            ActionKind::RotateCounterclockwise,
            Some(Action::RotateCounterclockwise),
        );
        row(ui, tr("crop"), ActionKind::Crop, Some(Action::Crop));
        ui.separator();
        row(ui, tr("copy"), ActionKind::Copy, Some(Action::Copy));
        row(ui, tr("open-with"), ActionKind::OpenWith, None);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn favorite_paint_fades_and_changes_color_without_visibility_flicker() {
        let ctx = egui::Context::default();
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(120.0, 100.0));
        let rect = egui::Rect::from_center_size(egui::pos2(60.0, 50.0), egui::vec2(24.0, 24.0));
        let id = egui::Id::unique("favorite-animation-test");
        let unpremultiplied = |color: egui::Color32| {
            let alpha = color.a().max(1) as f32;
            (
                (color.r() as f32 * 255.0 / alpha).round() as u8,
                (color.g() as f32 * 255.0 / alpha).round() as u8,
                (color.b() as f32 * 255.0 / alpha).round() as u8,
            )
        };
        let paint_at = |time: f64, favorite: bool, hovered: bool| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                |ui| paint_favorite(ui, id, rect, favorite, hovered, false),
            );
            let mesh_color = output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Mesh(mesh) => mesh.vertices.first().map(|vertex| vertex.color),
                _ => None,
            });
            output.textures_delta.clear();
            mesh_color
        };

        assert!(paint_at(0.00, false, false).is_none());
        let fade_in = paint_at(0.08, false, true).expect("visible star should begin fading in");
        assert!(
            fade_in.a() > 0 && fade_in.a() < 165,
            "fade-in alpha: {fade_in:?}"
        );
        let hovered = paint_at(0.17, false, true).expect("hovered star remains visible");
        assert_eq!(unpremultiplied(hovered), (255, 255, 255));

        let color_mid =
            paint_at(0.25, true, true).expect("favorite remains visible while turning yellow");
        let mid_rgb = unpremultiplied(color_mid);
        assert!(
            mid_rgb.1 < 255 && mid_rgb.1 > 211,
            "mid-transition green: {color_mid:?}"
        );
        assert!(
            mid_rgb.2 < 255 && mid_rgb.2 > 45,
            "mid-transition blue: {color_mid:?}"
        );
        assert!(
            color_mid.a() >= hovered.a(),
            "color transition must not dim the hovered star"
        );
        let favorite = paint_at(0.34, true, true).expect("favorite star remains painted");
        assert_eq!(unpremultiplied(favorite), (255, 211, 45));
        assert_eq!(favorite.a(), 255);

        let hovered_favorite =
            paint_at(0.42, true, false).expect("favorite remains visible off-hover");
        assert_eq!(
            hovered_favorite, favorite,
            "hover exit must not alter favorite color or opacity"
        );
        let unstar_mid =
            paint_at(0.50, false, true).expect("hover keeps the unstarred star visible");
        let unstar_rgb = unpremultiplied(unstar_mid);
        assert!(
            unstar_rgb.1 < 255 && unstar_rgb.1 > 211,
            "unfavorite green: {unstar_mid:?}"
        );
        assert!(
            unstar_mid.a() >= 165,
            "unfavorite color change must not fade visibility"
        );
        let fade_out =
            paint_at(0.58, false, false).expect("fade-out retains a visible intermediate frame");
        assert!(
            fade_out.a() > 0 && fade_out.a() < 165,
            "fade-out alpha: {fade_out:?}"
        );
        assert!(
            paint_at(0.75, false, false).is_none(),
            "unhovered nonfavorite eventually hides"
        );
    }

    #[test]
    fn real_context_menu_navigates_and_dispatches_clicked_card() {
        let ctx = egui::Context::default();
        let item = Item {
            index: 3,
            path: PathBuf::from("target.jpg"),
            root: None,
            source_position: 3,
            playback: None,
        };
        let mut queue = VecDeque::new();
        let anchor = std::cell::Cell::new(egui::Rect::NOTHING);
        let text_shapes = std::cell::RefCell::new(Vec::<(String, egui::Pos2)>::new());
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 500.0));
        let mut frame = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let response = ui.button("card");
                    anchor.set(response.rect);
                    context_menu(
                        &response,
                        &item,
                        Context::Folder,
                        4,
                        true,
                        false,
                        (false, false),
                        &mut queue,
                    );
                },
            );
            *text_shapes.borrow_mut() = output
                .shapes
                .iter()
                .filter_map(|clipped| {
                    if let egui::Shape::Text(text) = &clipped.shape {
                        Some((text.galley.job.text.clone(), text.pos))
                    } else {
                        None
                    }
                })
                .collect();
            output.textures_delta.clear();
        };
        frame(vec![]);
        let pos = anchor.get().center();
        let event = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(pos), event(true)]);
        frame(vec![event(false)]);
        frame(vec![]);
        {
            let shapes = text_shapes.borrow();
            let pos = |label: &str| {
                shapes
                    .iter()
                    .find(|(text, _)| text == label)
                    .map(|(_, p)| *p)
                    .unwrap_or_else(|| panic!("missing menu text {label}: {shapes:?}"))
            };
            let labels = [
                "Informace",
                "Přidat do oblíbených",
                "Přejmenovat",
                "Přesunout",
                "Smazat",
                "Otočit doprava",
                "Otočit doleva",
                "Oříznout",
                "Kopírovat",
                "Otevřít v",
            ];
            for pair in labels.windows(2) {
                assert!(pos(pair[0]).y < pos(pair[1]).y);
            }
            let ordinary = pos("Přesunout").y - pos("Přejmenovat").y;
            assert!(pos("Přidat do oblíbených").y - pos("Informace").y > ordinary);
            assert!(pos("Otočit doprava").y - pos("Smazat").y > ordinary);
            assert!(pos("Kopírovat").y - pos("Oříznout").y > ordinary);
            assert!(pos("F2").x > pos("Přejmenovat").x);
            assert!((pos("F2").y - pos("Přejmenovat").y).abs() < 8.0);
        }
        let key = |key| {
            vec![
                egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        frame(key(egui::Key::ArrowDown));
        frame(key(egui::Key::ArrowDown));
        frame(key(egui::Key::Enter));
        drop(frame);
        let action = queue.pop_front().expect("menu action");
        assert_eq!(action.kind, ActionKind::Favorite);
        assert_eq!(action.item.path, PathBuf::from("target.jpg"));
        assert_eq!(action.origin, Origin::Grid);
        assert_eq!(action.generation, 4);
    }
}
