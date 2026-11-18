//! Pane cycling is separate from tab traversal and spatial arrow navigation.
use eframe::egui::{self, Context, Id, Response};
use std::collections::BTreeMap;

pub(crate) const PHOTO: &str = "photo-navigation";
pub(crate) const CROP: &str = "crop-navigation";
pub(crate) const MOVE: &str = "move-navigation";
pub(crate) const INSTALL: &str = "installation-navigation";

pub(crate) fn take_pane_cycle(ctx: &Context) -> Option<bool> { take_key(ctx, egui::Key::F6) }
pub(crate) fn take_tab(ctx: &Context) -> Option<bool> { take_key(ctx, egui::Key::Tab) }
fn take_key(ctx: &Context, key: egui::Key) -> Option<bool> {
    let result = ctx.input_mut(|input| {
        if input.consume_key(egui::Modifiers::SHIFT, key) { Some(true) }
        else if input.consume_key(egui::Modifiers::NONE, key) { Some(false) }
        else { None }
    });
    if result.is_some() { ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None)); }
    result
}
pub(crate) fn focus(ctx: &Context, id: Id) {
    ctx.memory_mut(|memory| { memory.request_focus(id); memory.move_focus(egui::FocusDirection::None); });
}
pub(crate) fn tab_target(ids: &[Id], current: Option<Id>, backwards: bool) -> Option<Id> {
    if ids.is_empty() { return None; }
    let next = current.and_then(|id| ids.iter().position(|item| *item == id))
        .map(|index| if backwards { (index + ids.len() - 1) % ids.len() } else { (index + 1) % ids.len() })
        .unwrap_or(if backwards { ids.len() - 1 } else { 0 });
    Some(ids[next])
}

#[derive(Clone, Default)]
struct Pane { members: Vec<Id>, composite: bool }
#[derive(Clone, Default)]
struct State {
    frame: u64,
    panes: BTreeMap<usize, Pane>,
    remembered: BTreeMap<usize, Id>,
}
pub(crate) fn register(ctx: &Context, scope: &str, pane: usize, composite: bool, response: &Response) {
    if !response.enabled() || !response.sense.is_focusable() { return; }
    let frame = ctx.cumulative_frame_nr();
    let focused = response.has_focus();
    ctx.data_mut(|data| {
        let state = data.get_temp_mut_or_default::<State>(Id::new(scope));
        if state.frame != frame { state.frame = frame; state.panes.clear(); }
        let group = state.panes.entry(pane).or_default();
        group.composite = composite;
        if !group.members.contains(&response.id) { group.members.push(response.id); }
        if focused { state.remembered.insert(pane, response.id); }
    });
}
/// Called before rendering, using the preceding frame's visible controls.
pub(crate) fn route(ctx: &Context, scope: &str) -> bool {
    if egui::Popup::is_any_open(ctx) { return false; }
    let Some(mut state) = ctx.data(|d| d.get_temp::<State>(Id::new(scope))) else { return false; };
    if ctx.cumulative_frame_nr().saturating_sub(state.frame) > 1 { return false; }
    let focused = ctx.memory(|m| m.focused());
    let location = state.panes.iter().find(|(_, pane)| pane.members.iter().any(|id| Some(*id) == focused)).map(|(index, _)| *index);
    if let (Some(pane), Some(id)) = (location, focused) { state.remembered.insert(pane, id); }
    let target = if let Some(backwards) = take_pane_cycle(ctx) {
        let ids: Vec<_> = state.panes.keys().copied().collect();
        let index = location.and_then(|pane| ids.iter().position(|id| *id == pane));
        let next = index.map(|i| if backwards { (i + ids.len() - 1) % ids.len() } else { (i + 1) % ids.len() }).unwrap_or(if backwards { ids.len().saturating_sub(1) } else { 0 });
        ids.get(next).and_then(|pane| state.panes.get(pane).map(|members| (*pane, members)))
            .and_then(|(pane, members)| state.remembered.get(&pane).filter(|id| members.members.contains(id)).copied().or_else(|| members.members.first().copied()))
    } else if location.is_some() {
        if let Some(backwards) = take_tab(ctx) {
            let mut stops = Vec::new();
            for (pane, items) in &state.panes {
                if items.composite {
                    if let Some(id) = focused.filter(|id| items.members.contains(id)).or_else(|| state.remembered.get(pane).filter(|id| items.members.contains(id)).copied()).or_else(|| items.members.first().copied()) { stops.push(id); }
                } else { stops.extend(items.members.iter().copied()); }
            }
            tab_target(&stops, focused, backwards)
        } else { None }
    } else { None };
    ctx.data_mut(|d| d.insert_temp(Id::new(scope), state));
    if let Some(id) = target { focus(ctx, id); return true; }
    false
}
