//! Keyboard behavior shared by action menus and choice lists.
use eframe::egui::{self, Context, Id, Response, Ui};

#[derive(Clone, Default)]
struct State {
    items: Vec<Id>,
    first_after: Option<u64>,
}

#[derive(Default)]
pub(crate) struct Items(Vec<Response>);

impl Items {
    pub(crate) fn item(&mut self, response: Response) -> Response {
        if response.enabled() && response.sense.is_focusable() {
            self.0.push(response.clone());
        }
        response
    }

    pub(crate) fn reveal_focused(&self, ui: &Ui) {
        if let Some(item) = self.0.iter().find(|item| item.gained_focus())
            && !ui.clip_rect().contains_rect(item.rect)
        {
            item.scroll_to_me(None);
        }
    }
}

pub(crate) struct Navigation {
    anchor: Id,
    popup: Id,
    state: State,
    escape: bool,
}

impl Navigation {
    fn begin(ctx: &Context, anchor: Id, popup: Id, neighbors: Option<[Id; 2]>) -> Self {
        let mut state = ctx
            .data(|d| d.get_temp::<State>(popup.with("navigation")))
            .unwrap_or_default();
        let open = egui::Popup::is_id_open(ctx, popup);
        let escape = open && ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if open {
            ctx.memory_mut(|m| m.set_focus_lock_filter(anchor, egui::EventFilter::default()));
            let horizontal = ctx.input_mut(|i| {
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft) {
                    Some(0)
                } else if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight) {
                    Some(1)
                } else {
                    None
                }
            });
            if let Some(direction) = horizontal {
                egui::Popup::close_id(ctx, popup);
                ctx.memory_mut(|m| {
                    m.request_focus(neighbors.map_or(anchor, |ids| ids[direction]));
                    m.move_focus(if neighbors.is_some() {
                        egui::FocusDirection::None
                    } else if direction == 0 {
                        egui::FocusDirection::Left
                    } else {
                        egui::FocusDirection::Right
                    });
                });
                state.first_after = None;
            } else {
                let step = ctx.input_mut(|i| {
                    if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                        Some(-1)
                    } else if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                        Some(1)
                    } else {
                        None
                    }
                });
                if let Some(step) = step {
                    let current = ctx.memory(|m| m.focused());
                    let next = current
                        .and_then(|id| state.items.iter().position(|item| *item == id))
                        .map(|i| {
                            (i as isize + step).rem_euclid(state.items.len() as isize) as usize
                        })
                        .or_else(|| {
                            (!state.items.is_empty()).then_some(if step < 0 {
                                state.items.len().saturating_sub(1)
                            } else {
                                0
                            })
                        });
                    if let Some(index) = next {
                        ctx.memory_mut(|m| {
                            m.request_focus(state.items[index]);
                            m.move_focus(egui::FocusDirection::None);
                        });
                        state.first_after = None;
                    }
                }
            }
        }
        Self {
            anchor,
            popup,
            state,
            escape,
        }
    }

    fn finish(mut self, ctx: &Context, response: &Response, mut items: Items, sizing: bool) {
        let open = egui::Popup::is_id_open(ctx, self.popup);
        if self.escape && !open {
            ctx.memory_mut(|m| {
                m.request_focus(self.anchor);
                m.move_focus(egui::FocusDirection::None);
            });
        }
        if !open {
            ctx.data_mut(|d| d.remove::<State>(self.popup.with("navigation")));
            return;
        }
        if response.clicked()
            && !response.clicked_by(egui::PointerButton::Primary)
            && response.has_focus()
        {
            self.state.first_after = Some(ctx.cumulative_pass_nr());
        }
        // A collapsing header is returned after its children have been drawn.
        // Navigate in visual order, not in the order responses were collected.
        items
            .0
            .sort_by(|a, b| a.rect.top().total_cmp(&b.rect.top()));
        self.state.items = items.0.iter().map(|r| r.id).collect();
        if let Some(pass) = self.state.first_after {
            if !sizing
                && ctx.cumulative_pass_nr() > pass
                && let Some(first) = items.0.first()
            {
                first.request_focus();
                first.scroll_to_me(Some(egui::Align::Center));
                ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
                self.state.first_after = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
            }
        }
        for item in &items.0 {
            if item.has_focus() {
                item.scroll_to_me(None);
            }
        }
        ctx.data_mut(|d| d.insert_temp(self.popup.with("navigation"), self.state));
    }
}

/// Open a normal navigable popup from an explicit target rather than a click.
pub(crate) fn open_popup(response: &Response) {
    let popup_id = egui::Popup::menu(response).get_id();
    let ctx = &response.ctx;
    egui::Popup::open_id(ctx, popup_id);
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| {
        data.insert_temp(
            popup_id.with("navigation"),
            State {
                items: Vec::new(),
                first_after: Some(pass),
            },
        )
    });
    response.request_focus();
    ctx.request_repaint();
}

pub(crate) fn popup<R>(
    response: &Response,
    neighbors: Option<[Id; 2]>,
    contents: impl FnOnce(&mut Ui, &mut Items) -> R,
) -> Option<egui::InnerResponse<R>> {
    show(response, egui::Popup::menu(response), neighbors, contents)
}

pub(crate) fn popup_above<R>(
    response: &Response,
    contents: impl FnOnce(&mut Ui, &mut Items) -> R,
) -> Option<egui::InnerResponse<R>> {
    show(
        response,
        egui::Popup::menu(response).align(egui::RectAlign::TOP_START),
        None,
        contents,
    )
}

pub(crate) fn context_menu<R>(
    response: &Response,
    contents: impl FnOnce(&mut Ui, &mut Items) -> R,
) -> Option<egui::InnerResponse<R>> {
    show(
        response,
        egui::Popup::context_menu(response),
        None,
        contents,
    )
}

fn show<R>(
    response: &Response,
    popup: egui::Popup<'_>,
    neighbors: Option<[Id; 2]>,
    contents: impl FnOnce(&mut Ui, &mut Items) -> R,
) -> Option<egui::InnerResponse<R>> {
    let ctx = &response.ctx;
    let navigation = Navigation::begin(ctx, response.id, popup.get_id(), neighbors);
    let mut items = Items::default();
    let mut sizing = true;
    let result = popup.show(|ui| {
        sizing = ui.is_sizing_pass();
        contents(ui, &mut items)
    });
    navigation.finish(ctx, response, items, sizing);
    result
}

pub(crate) fn combo<R>(
    ui: &mut Ui,
    salt: impl egui::AsIdSalt,
    combo: egui::ComboBox,
    contents: impl FnOnce(&mut Ui, &mut Items) -> R,
) -> egui::InnerResponse<Option<R>> {
    let anchor = ui.make_persistent_id(egui::IdSalt::new(salt));
    let ctx = ui.ctx().clone();
    let navigation = Navigation::begin(&ctx, anchor, anchor.with("popup"), None);
    let mut items = Items::default();
    let mut sizing = true;
    let result = combo.show_ui(ui, |ui| {
        sizing = ui.is_sizing_pass();
        contents(ui, &mut items)
    });
    navigation.finish(&ctx, &result.response, items, sizing);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menus_and_combos_share_keyboard_navigation_without_changing_values_on_focus() {
        for choice_list in [false, true] {
            let ctx = Context::default();
            let mut value = 0;
            let mut ids = [Id::NULL; 3];
            let mut frame = |key: Option<egui::Key>, ready: bool| {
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
                            egui::vec2(800.0, 500.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        ui.horizontal(|ui| {
                            ids[0] = ui.button("Before").id;
                            let mut contents = |ui: &mut Ui, items: &mut Items| {
                                if ready {
                                    items.item(
                                        ui.add_enabled(false, egui::Button::new("Unavailable")),
                                    );
                                    for index in 0..3 {
                                        if items
                                            .item(ui.selectable_label(
                                                value == index,
                                                format!("Item {index}"),
                                            ))
                                            .clicked()
                                        {
                                            value = index;
                                            ui.close();
                                        }
                                    }
                                } else {
                                    ui.label("Loading…");
                                }
                            };
                            ids[1] = if choice_list {
                                combo(
                                    ui,
                                    "test-choice",
                                    egui::ComboBox::from_id_salt("test-choice")
                                        .selected_text("Choose"),
                                    &mut contents,
                                )
                                .response
                                .id
                            } else {
                                let response = ui.button("Actions");
                                popup(&response, None, &mut contents);
                                response.id
                            };
                            ids[2] = ui.button("After").id;
                        });
                    },
                );
                output.textures_delta.clear();
                (ids, value)
            };
            let (ids, _) = frame(None, true);
            frame(None, true);
            ctx.memory_mut(|m| m.request_focus(ids[1]));
            frame(None, true);
            frame(Some(egui::Key::Enter), false);
            frame(None, false);
            assert!(egui::Popup::is_any_open(&ctx));
            frame(None, true);
            frame(None, true);
            let first = ctx.memory(|m| m.focused()).unwrap();
            assert_ne!(
                first, ids[1],
                "async arrival must acquire first enabled item"
            );
            let (_, unchanged) = frame(Some(egui::Key::ArrowDown), true);
            assert_eq!(unchanged, 0);
            assert_ne!(ctx.memory(|m| m.focused()), Some(first));
            let (_, selected) = frame(Some(egui::Key::Space), true);
            assert_eq!(selected, 1, "Space confirms once");
            assert!(!egui::Popup::is_any_open(&ctx));
            for (key, target) in [
                (egui::Key::Escape, ids[1]),
                (egui::Key::ArrowLeft, ids[0]),
                (egui::Key::ArrowRight, ids[2]),
            ] {
                ctx.memory_mut(|m| m.request_focus(ids[1]));
                frame(None, true);
                frame(Some(egui::Key::Space), true);
                frame(None, true);
                frame(Some(key), true);
                frame(None, true);
                assert!(!egui::Popup::is_any_open(&ctx));
                assert_eq!(
                    ctx.memory(|m| m.focused()),
                    Some(target),
                    "{choice_list} {key:?}"
                );
            }
        }
    }
}
