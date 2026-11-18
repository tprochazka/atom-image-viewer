//! Pane cycling is separate from tab traversal and spatial arrow navigation.
use eframe::egui::{self, Context, Id, Response};
use std::collections::BTreeMap;

pub(crate) const PHOTO: &str = "photo-navigation";
pub(crate) const CROP: &str = "crop-navigation";
pub(crate) const MOVE: &str = "move-navigation";
pub(crate) const INSTALL: &str = "installation-navigation";

pub(crate) fn take_pane_cycle(ctx: &Context) -> Option<bool> {
    take_key(ctx, egui::Key::F6)
}
pub(crate) fn take_tab(ctx: &Context) -> Option<bool> {
    take_key(ctx, egui::Key::Tab)
}
fn take_key(ctx: &Context, key: egui::Key) -> Option<bool> {
    let result = ctx.input_mut(|input| {
        if input.consume_key(egui::Modifiers::SHIFT, key) {
            Some(true)
        } else if input.consume_key(egui::Modifiers::NONE, key) {
            Some(false)
        } else {
            None
        }
    });
    if result.is_some() {
        ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
    }
    result
}
pub(crate) fn focus(ctx: &Context, id: Id) {
    ctx.memory_mut(|memory| {
        memory.request_focus(id);
        memory.move_focus(egui::FocusDirection::None);
    });
}
pub(crate) fn pane_ids(ctx: &Context, scope: &str, pane: usize) -> Vec<Id> {
    ctx.data(|data| data.get_temp::<State>(Id::unique(scope)))
        .filter(|state| ctx.cumulative_frame_nr().saturating_sub(state.frame) <= 1)
        .and_then(|state| state.panes.get(&pane).map(|pane| pane.members.clone()))
        .unwrap_or_default()
}
pub(crate) fn tab_target(ids: &[Id], current: Option<Id>, backwards: bool) -> Option<Id> {
    if ids.is_empty() {
        return None;
    }
    let next = current
        .and_then(|id| ids.iter().position(|item| *item == id))
        .map(|index| {
            if backwards {
                (index + ids.len() - 1) % ids.len()
            } else {
                (index + 1) % ids.len()
            }
        })
        .unwrap_or(if backwards { ids.len() - 1 } else { 0 });
    Some(ids[next])
}

#[derive(Clone, Default)]
struct Pane {
    members: Vec<Id>,
    composite: bool,
}
#[derive(Clone, Default)]
struct State {
    frame: u64,
    panes: BTreeMap<usize, Pane>,
    remembered: BTreeMap<usize, Id>,
}
pub(crate) fn register(
    ctx: &Context,
    scope: &str,
    pane: usize,
    composite: bool,
    response: &Response,
) {
    if !response.enabled() || !response.sense.is_focusable() {
        return;
    }
    let frame = ctx.cumulative_frame_nr();
    let focused = response.has_focus();
    ctx.data_mut(|data| {
        let state = data.get_temp_mut_or_default::<State>(Id::unique(scope));
        if state.frame != frame {
            state.frame = frame;
            state.panes.clear();
        }
        let group = state.panes.entry(pane).or_default();
        group.composite = composite;
        if !group.members.contains(&response.id) {
            group.members.push(response.id);
        }
        if focused {
            state.remembered.insert(pane, response.id);
        }
    });
}
/// Called before rendering, using the preceding frame's visible controls.
pub(crate) fn route(ctx: &Context, scope: &str) -> bool {
    if egui::Popup::is_any_open(ctx) {
        return false;
    }
    let Some(mut state) = ctx.data(|d| d.get_temp::<State>(Id::unique(scope))) else {
        return false;
    };
    if ctx.cumulative_frame_nr().saturating_sub(state.frame) > 1 {
        return false;
    }
    for pane in state.panes.values_mut() {
        pane.members.retain(|id| {
            ctx.read_response(*id)
                .is_some_and(|response| response.enabled() && response.sense.is_focusable())
        });
    }
    state.panes.retain(|_, pane| !pane.members.is_empty());
    if state.panes.is_empty() {
        return false;
    }
    let focused = ctx.memory(|m| m.focused());
    let location = state
        .panes
        .iter()
        .find(|(_, pane)| pane.members.iter().any(|id| Some(*id) == focused))
        .map(|(index, _)| *index);
    if let (Some(pane), Some(id)) = (location, focused) {
        state.remembered.insert(pane, id);
    }
    let target = if let Some(backwards) = take_pane_cycle(ctx) {
        let ids: Vec<_> = state.panes.keys().copied().collect();
        let index = location.and_then(|pane| ids.iter().position(|id| *id == pane));
        let next = index
            .map(|i| {
                if backwards {
                    (i + ids.len() - 1) % ids.len()
                } else {
                    (i + 1) % ids.len()
                }
            })
            .unwrap_or(if backwards {
                ids.len().saturating_sub(1)
            } else {
                0
            });
        ids.get(next)
            .and_then(|pane| state.panes.get(pane).map(|members| (*pane, members)))
            .and_then(|(pane, members)| {
                state
                    .remembered
                    .get(&pane)
                    .filter(|id| members.members.contains(id))
                    .copied()
                    .or_else(|| members.members.first().copied())
            })
    } else if location.is_some() {
        if let Some(backwards) = take_tab(ctx) {
            let mut stops = Vec::new();
            for (pane, items) in &state.panes {
                if items.composite {
                    if let Some(id) = focused
                        .filter(|id| items.members.contains(id))
                        .or_else(|| {
                            state
                                .remembered
                                .get(pane)
                                .filter(|id| items.members.contains(id))
                                .copied()
                        })
                        .or_else(|| items.members.first().copied())
                    {
                        stops.push(id);
                    }
                } else {
                    stops.extend(items.members.iter().copied());
                }
            }
            tab_target(&stops, focused, backwards)
        } else {
            None
        }
    } else {
        None
    };
    ctx.data_mut(|d| d.insert_temp(Id::unique(scope), state));
    if let Some(id) = target {
        focus(ctx, id);
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(ctx: &Context, key: Option<(egui::Key, bool)>, disable_second: bool) -> bool {
        let events = key
            .into_iter()
            .map(|(key, shift)| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: if shift {
                    egui::Modifiers::SHIFT
                } else {
                    egui::Modifiers::NONE
                },
            })
            .collect();
        let mut routed = false;
        let mut output = ctx.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                routed = route(ctx, "test-pane-scope");
                for (pane, composite, index) in [
                    (0, true, 0),
                    (0, true, 1),
                    (1, false, 2),
                    (1, false, 3),
                    (2, true, 4),
                ] {
                    ui.push_id(index, |ui| {
                        let response = ui.add_enabled(
                            !(disable_second && pane == 1),
                            egui::Button::new(format!("button {index}")),
                        );
                        register(ctx, "test-pane-scope", pane, composite, &response);
                    });
                }
            },
        );
        output.textures_delta.clear();
        routed
    }

    fn members(ctx: &Context, pane: usize) -> Vec<Id> {
        ctx.data(|data| {
            data.get_temp::<State>(Id::unique("test-pane-scope"))
                .unwrap()
                .panes[&pane]
                .members
                .clone()
        })
    }

    #[test]
    fn pane_cycle_remembers_members_wraps_and_skips_disabled() {
        let ctx = Context::default();
        frame(&ctx, None, false);
        let a = members(&ctx, 0);
        let b = members(&ctx, 1);
        let c = members(&ctx, 2);
        focus(&ctx, a[1]);
        frame(&ctx, None, false);
        assert!(frame(&ctx, Some((egui::Key::F6, false)), false));
        assert_eq!(ctx.memory(|m| m.focused()), Some(b[0]));
        focus(&ctx, b[1]);
        frame(&ctx, None, false);
        frame(&ctx, Some((egui::Key::F6, false)), false);
        assert_eq!(ctx.memory(|m| m.focused()), Some(c[0]));
        frame(&ctx, Some((egui::Key::F6, false)), false);
        assert_eq!(ctx.memory(|m| m.focused()), Some(a[1]));
        frame(&ctx, Some((egui::Key::F6, true)), false);
        assert_eq!(ctx.memory(|m| m.focused()), Some(c[0]));
        frame(&ctx, None, true);
        frame(&ctx, Some((egui::Key::F6, true)), true);
        assert_eq!(ctx.memory(|m| m.focused()), Some(a[1]));
    }

    #[test]
    fn tab_treats_composite_as_one_stop_and_independent_items_separately() {
        let ctx = Context::default();
        frame(&ctx, None, false);
        let a = members(&ctx, 0);
        let b = members(&ctx, 1);
        focus(&ctx, a[1]);
        frame(&ctx, None, false);
        frame(&ctx, Some((egui::Key::Tab, false)), false);
        assert_eq!(ctx.memory(|m| m.focused()), Some(b[0]));
        frame(&ctx, Some((egui::Key::Tab, false)), false);
        assert_eq!(ctx.memory(|m| m.focused()), Some(b[1]));
        frame(&ctx, Some((egui::Key::Tab, true)), false);
        assert_eq!(ctx.memory(|m| m.focused()), Some(b[0]));
    }

    #[test]
    fn f6_leaves_text_field_and_shift_f6_returns_to_it() {
        let ctx = Context::default();
        let mut value = String::new();
        let input_id = Id::unique("pane-text-input");
        let button_id = std::cell::Cell::new(None);
        let mut run = |key: Option<(egui::Key, bool)>| {
            let events = key
                .into_iter()
                .map(|(key, shift)| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: if shift {
                        egui::Modifiers::SHIFT
                    } else {
                        egui::Modifiers::NONE
                    },
                })
                .collect();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    route(&ctx, "text-scope");
                    let input = ui.add(egui::TextEdit::singleline(&mut value).id(input_id));
                    register(&ctx, "text-scope", 0, false, &input);
                    let button = ui.button("Next");
                    button_id.set(Some(button.id));
                    register(&ctx, "text-scope", 1, false, &button);
                },
            );
            output.textures_delta.clear();
        };
        run(None);
        focus(&ctx, input_id);
        run(None);
        run(Some((egui::Key::F6, false)));
        assert_eq!(ctx.memory(|m| m.focused()), button_id.get());
        run(Some((egui::Key::F6, true)));
        assert_eq!(ctx.memory(|m| m.focused()), Some(input_id));
    }

    #[test]
    fn empty_or_unregistered_scope_is_safe() {
        let ctx = Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |_| {
            assert!(!route(&ctx, "missing"));
            ctx.data_mut(|d| d.insert_temp(Id::unique("empty"), State::default()));
            assert!(!route(&ctx, "empty"));
        });
        output.textures_delta.clear();
    }
}
