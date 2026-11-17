//! Explicit gallery targets. The viewer validates the originating generation before dispatch.
use super::{Context, Item};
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
        row(ui, "Informace", ActionKind::Info, Some(Action::PhotoInfo));
        ui.separator();
        row(
            ui,
            if favorite {
                "Odebrat z oblíbených"
            } else {
                "Přidat do oblíbených"
            },
            ActionKind::Favorite,
            Some(Action::Favorite),
        );
        row(ui, "Přejmenovat", ActionKind::Rename, Some(Action::Rename));
        row(ui, "Přesunout", ActionKind::Move, Some(Action::Move));
        row(ui, "Smazat", ActionKind::Delete, Some(Action::Delete));
        ui.separator();
        row(
            ui,
            "Otočit doprava",
            ActionKind::RotateClockwise,
            Some(Action::RotateClockwise),
        );
        row(
            ui,
            "Otočit doleva",
            ActionKind::RotateCounterclockwise,
            Some(Action::RotateCounterclockwise),
        );
        row(ui, "Oříznout", ActionKind::Crop, Some(Action::Crop));
        ui.separator();
        row(ui, "Kopírovat", ActionKind::Copy, Some(Action::Copy));
        row(ui, "Otevřít v", ActionKind::OpenWith, None);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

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
