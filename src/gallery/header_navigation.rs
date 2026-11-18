use super::egui;
use egui::{Context, Id, Key, Pos2, Rect, Response};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Button,
    Text,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Move {
    Handled,
    Exit { key: Key, origin: Rect },
}

#[derive(Default)]
pub(super) struct HeaderNavigation {
    controls: Vec<(Id, Kind)>,
}

impl HeaderNavigation {
    pub(super) fn begin(&mut self) {
        self.controls.clear();
    }

    pub(super) fn register(&mut self, response: &Response, kind: Kind) {
        if response.enabled() && response.sense.is_focusable() {
            self.controls.push((response.id, kind));
            if response.has_focus() {
                response.ctx.memory_mut(|memory| {
                    memory.set_focus_lock_filter(
                        response.id,
                        egui::EventFilter {
                            vertical_arrows: true,
                            horizontal_arrows: true,
                            tab: true,
                            ..Default::default()
                        },
                    )
                });
            }
        }
    }

    fn responses(&self, ctx: &Context) -> Vec<(Response, Kind)> {
        self.controls
            .iter()
            .filter_map(|(id, kind)| {
                ctx.read_response(*id)
                    .filter(|response| response.enabled() && response.sense.is_focusable())
                    .map(|response| (response, *kind))
            })
            .collect()
    }

    pub(super) fn has_focus(&self, ctx: &Context) -> bool {
        self.controls
            .iter()
            .any(|(id, _)| ctx.memory(|m| m.has_focus(*id)))
    }

    pub(super) fn focus_nearest(&self, ctx: &Context, point: Pos2) -> bool {
        let responses = self.responses(ctx);
        let Some((response, _)) = responses.iter().min_by(|(a, _), (b, _)| {
            point_distance_sq(a.rect, point).total_cmp(&point_distance_sq(b.rect, point))
        }) else {
            return false;
        };
        focus(ctx, response);
        true
    }

    pub(super) fn focus_first(&self, ctx: &Context) -> bool {
        let responses = self.responses(ctx);
        let Some((response, _)) = responses.iter().min_by(|(a, _), (b, _)| {
            a.rect
                .top()
                .total_cmp(&b.rect.top())
                .then(a.rect.left().total_cmp(&b.rect.left()))
        }) else {
            return false;
        };
        focus(ctx, response);
        true
    }

    pub(super) fn tab_ids(&self, ctx: &Context) -> Vec<Id> {
        let mut responses = self.responses(ctx);
        responses.sort_by(|(a, _), (b, _)| a.rect.center().x.total_cmp(&b.rect.center().x));
        responses
            .into_iter()
            .map(|(response, _)| response.id)
            .collect()
    }

    #[cfg(test)]
    pub(super) fn focus_tab_neighbor(&self, ctx: &Context, backwards: bool) -> bool {
        let mut responses = self.responses(ctx);
        responses.sort_by(|(a, _), (b, _)| a.rect.center().x.total_cmp(&b.rect.center().x));
        let Some(index) = responses
            .iter()
            .position(|(response, _)| response.has_focus())
        else {
            return false;
        };
        let next = if backwards {
            index.checked_sub(1)
        } else {
            index.checked_add(1)
        };
        if let Some((response, _)) = next.and_then(|index| responses.get(index)) {
            focus(ctx, response);
            true
        } else {
            false
        }
    }

    pub(super) fn route_arrows(&self, ctx: &Context) -> Option<Move> {
        if egui::Popup::is_any_open(ctx) || ctx.input(|i| i.modifiers != egui::Modifiers::NONE) {
            return None;
        }
        let responses = self.responses(ctx);
        let (origin, kind) = responses
            .iter()
            .find(|(response, _)| response.has_focus())?;
        for key in [
            Key::ArrowLeft,
            Key::ArrowRight,
            Key::ArrowUp,
            Key::ArrowDown,
        ] {
            if !handles_key(*kind, key)
                || !ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key))
            {
                continue;
            }
            ctx.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
            if matches!(key, Key::ArrowUp | Key::ArrowDown) {
                return Some(Move::Exit {
                    key,
                    origin: origin.rect,
                });
            }
            let neighbor = responses
                .iter()
                .filter(|(response, _)| response.id != origin.id)
                .filter_map(|(response, _)| {
                    direction_score(origin.rect, response.rect, key).map(|score| (response, score))
                })
                .min_by(|(_, a), (_, b)| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
            if let Some((response, _)) = neighbor {
                focus(ctx, response);
                return Some(Move::Handled);
            }
            return Some(Move::Exit {
                key,
                origin: origin.rect,
            });
        }
        None
    }
}

fn focus(ctx: &Context, response: &Response) {
    response.request_focus();
    ctx.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
}

fn handles_key(kind: Kind, key: Key) -> bool {
    matches!(key, Key::ArrowUp | Key::ArrowDown)
        || kind == Kind::Button && matches!(key, Key::ArrowLeft | Key::ArrowRight)
}

fn point_distance_sq(rect: Rect, point: Pos2) -> f32 {
    let dx = (rect.min.x - point.x).max(0.0).max(point.x - rect.max.x);
    let dy = (rect.min.y - point.y).max(0.0).max(point.y - rect.max.y);
    dx * dx + dy * dy
}

// Use edge-to-edge distance, with center distance as a deterministic tie-breaker.
fn direction_score(origin: Rect, target: Rect, key: Key) -> Option<(f32, f32)> {
    let a = origin.center();
    let b = target.center();
    let in_direction = match key {
        Key::ArrowLeft => b.x < a.x,
        Key::ArrowRight => b.x > a.x,
        Key::ArrowUp => b.y < a.y,
        Key::ArrowDown => b.y > a.y,
        _ => false,
    };
    if !in_direction {
        return None;
    }
    let dx = (origin.min.x - target.max.x)
        .max(0.0)
        .max(target.min.x - origin.max.x);
    let dy = (origin.min.y - target.max.y)
        .max(0.0)
        .max(target.min.y - origin.max.y);
    Some((dx * dx + dy * dy, a.distance_sq(b)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actual_focus_routes_tab_and_down_from_text_and_checkbox() {
        for from_text in [true, false] {
            let ctx = Context::default();
            let mut navigation = HeaderNavigation::default();
            let mut value = String::new();
            let mut checked = false;
            let mut ids = Vec::new();
            for pass in 0..2 {
                let mut out = ctx.run_ui(Default::default(), |ui| {
                    navigation.begin();
                    ui.horizontal(|ui| {
                        let text = ui.text_edit_singleline(&mut value);
                        let checkbox = ui.checkbox(&mut checked, "Option");
                        ids = vec![text.id, checkbox.id];
                        navigation.register(&text, Kind::Text);
                        navigation.register(&checkbox, Kind::Button);
                        if pass == 0 {
                            if from_text {
                                text.request_focus();
                            } else {
                                checkbox.request_focus();
                            }
                        }
                    });
                });
                out.textures_delta.clear();
            }
            if from_text {
                assert!(navigation.focus_tab_neighbor(&ctx, false));
                assert!(ctx.memory(|m| m.has_focus(ids[1])));
                assert!(navigation.focus_tab_neighbor(&ctx, true));
                assert!(ctx.memory(|m| m.has_focus(ids[0])));
            }
            let event = egui::Event::Key {
                key: Key::ArrowDown,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            let mut result = None;
            let mut out = ctx.run_ui(
                egui::RawInput {
                    events: vec![event],
                    ..Default::default()
                },
                |ui| {
                    navigation.begin();
                    ui.horizontal(|ui| {
                        let text = ui.text_edit_singleline(&mut value);
                        let checkbox = ui.checkbox(&mut checked, "Option");
                        navigation.register(&text, Kind::Text);
                        navigation.register(&checkbox, Kind::Button);
                    });
                    result = navigation.route_arrows(&ctx);
                },
            );
            out.textures_delta.clear();
            assert!(matches!(
                result,
                Some(Move::Exit {
                    key: Key::ArrowDown,
                    ..
                })
            ));
        }
    }

    #[test]
    fn chooses_closest_rectangle_in_requested_direction() {
        let rect = |x, y| Rect::from_min_size(egui::pos2(x, y), egui::vec2(40.0, 20.0));
        let origin = rect(50.0, 30.0);
        let candidates = [rect(0.0, 30.0), rect(95.0, 30.0), rect(50.0, 60.0)];
        let best = candidates
            .iter()
            .filter_map(|r| direction_score(origin, *r, Key::ArrowRight).map(|s| (r, s)))
            .min_by(|(_, a), (_, b)| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)))
            .unwrap();
        assert_eq!(*best.0, candidates[1]);
        assert!(direction_score(origin, candidates[0], Key::ArrowRight).is_none());
        assert!(direction_score(origin, candidates[2], Key::ArrowDown).is_some());
    }

    #[test]
    fn text_keeps_horizontal_arrows_for_cursor() {
        assert!(!handles_key(Kind::Text, Key::ArrowLeft));
        assert!(!handles_key(Kind::Text, Key::ArrowRight));
        assert!(handles_key(Kind::Text, Key::ArrowUp));
        assert!(handles_key(Kind::Text, Key::ArrowDown));
        assert!(handles_key(Kind::Button, Key::ArrowLeft));
        assert!(handles_key(Kind::Button, Key::ArrowRight));
    }
}
