use super::*;
use crate::localization::{count as trn, format as trf, text as tr};
use crate::widgets::middle_ellipsize_path;

use crate::shortcuts::{self, Action, Binding};

#[derive(Clone, Copy)]
struct PanelFocusItem {
    id: egui::Id,
    edits_arrows: bool,
    rect: egui::Rect,
    tab_group: Option<egui::Id>,
    tab_preferred: bool,
}
#[derive(Clone, Default)]
struct PanelFocusGroups {
    settings: bool,
    current: usize,
    groups: Vec<Vec<PanelFocusItem>>,
}

fn panel_focus_work_id() -> egui::Id {
    egui::Id::unique("side-panel-focus-work")
}
fn panel_focus_id() -> egui::Id {
    egui::Id::unique("side-panel-focus-groups")
}
fn panel_focus_region(ctx: &egui::Context, region: usize) {
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<PanelFocusGroups>(panel_focus_work_id())
            .current = region;
    });
}
fn privacy_field_error(ui: &mut egui::Ui, response: &egui::Response, error: &Option<String>) {
    if let Some(error) = error {
        let color = ui.visuals().error_fg_color;
        ui.painter().rect_stroke(
            response.rect,
            4.0,
            egui::Stroke::new(1.5, color),
            egui::StrokeKind::Inside,
        );
        ui.colored_label(color, error);
    }
}

fn unlock_error_space(
    ui: &mut egui::Ui,
    input: &egui::Response,
    error: Option<String>,
    waiting: bool,
) {
    let height = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
    let width = ui.available_width();
    ui.allocate_ui_with_layout(
        egui::vec2(width, height),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_min_height(height);
            if let Some(message) = error
                .as_deref()
                .or(waiting.then_some(tr("wait-a-moment-before-trying-again")))
            {
                let color = if error.is_some() {
                    ui.visuals().error_fg_color
                } else {
                    ui.visuals().weak_text_color()
                };
                if error.is_some() {
                    ui.painter().rect_stroke(
                        input.rect,
                        4.0,
                        egui::Stroke::new(1.5, color),
                        egui::StrokeKind::Inside,
                    );
                }
                ui.add(egui::Label::new(egui::RichText::new(message).color(color)).truncate())
                    .on_hover_text(message);
            }
        },
    );
}

pub(super) fn panel_focus_item(ui: &egui::Ui, response: &egui::Response, edits_arrows: bool) {
    panel_focus_item_group(ui, response, edits_arrows, None, false);
}
fn panel_focus_item_group(
    ui: &egui::Ui,
    response: &egui::Response,
    edits_arrows: bool,
    tab_group: Option<egui::Id>,
    tab_preferred: bool,
) {
    if !response.enabled() || !response.sense.is_focusable() {
        return;
    }
    if response.gained_focus() {
        response.scroll_to_me(Some(egui::Align::Center));
    }
    ui.ctx().data_mut(|data| {
        let groups = data.get_temp_mut_or_default::<PanelFocusGroups>(panel_focus_work_id());
        if let Some(group) = groups.groups.get_mut(groups.current)
            && !group.iter().any(|item| item.id == response.id)
        {
            group.push(PanelFocusItem {
                id: response.id,
                edits_arrows,
                rect: response.rect,
                tab_group,
                tab_preferred,
            });
        }
    });
}
pub(super) fn route_panel_keys(ctx: &egui::Context, dialog: Dialog) -> bool {
    if !matches!(
        dialog,
        Dialog::Settings | Dialog::Slideshow | Dialog::PhotoInfo | Dialog::Formats
    ) || egui::Popup::is_any_open(ctx)
    {
        return false;
    }
    if dialog == Dialog::PhotoInfo
        && ctx.input(|input| input.key_pressed(egui::Key::F6) || input.key_pressed(egui::Key::Tab))
    {
        return false;
    }
    let Some(groups) = ctx.data(|data| data.get_temp::<PanelFocusGroups>(panel_focus_id())) else {
        return false;
    };
    if groups.settings != (dialog == Dialog::Settings) {
        return false;
    }
    let groups: Vec<_> = groups
        .groups
        .iter()
        .filter(|group| !group.is_empty())
        .collect();
    if groups.is_empty() {
        return false;
    }
    let focused = ctx.memory(|memory| memory.focused());
    let location = focused.and_then(|id| {
        groups
            .iter()
            .enumerate()
            .find_map(|(g, items)| items.iter().position(|item| item.id == id).map(|i| (g, i)))
    });
    // The information panel is nonmodal: navigation outside it remains with the gallery.
    if dialog == Dialog::PhotoInfo && location.is_none() {
        return false;
    }
    // Spatial groups retain individual source cards; F6 treats all sources as
    // one large pane and remembers the last focused control in each pane.
    let panes: Vec<Vec<PanelFocusItem>> = if dialog == Dialog::Slideshow && groups.len() >= 3 {
        vec![
            groups[0].clone(),
            groups[1..groups.len() - 2]
                .iter()
                .flat_map(|g| g.iter().copied())
                .collect(),
            groups[groups.len() - 2..]
                .iter()
                .flat_map(|g| g.iter().copied())
                .collect(),
        ]
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect()
    } else {
        groups.iter().map(|group| (*group).clone()).collect()
    };
    let memory_id = egui::Id::unique((
        "side-panel-pane-focus",
        match dialog {
            Dialog::Settings => 0,
            Dialog::Slideshow => 1,
            _ => 2,
        },
    ));
    let mut remembered = ctx
        .data(|d| d.get_temp::<Vec<Option<egui::Id>>>(memory_id))
        .unwrap_or_default();
    remembered.resize(panes.len(), None);
    let pane_location = focused.and_then(|id| {
        panes
            .iter()
            .position(|pane| pane.iter().any(|item| item.id == id))
    });
    if let (Some(pane), Some(id)) = (pane_location, focused) {
        remembered[pane] = Some(id);
    }
    let shift = egui::Modifiers {
        shift: true,
        ..Default::default()
    };
    let pane_cycle = ctx.input_mut(|input| {
        if input.consume_key(shift, egui::Key::F6) {
            Some(-1)
        } else if input.consume_key(egui::Modifiers::NONE, egui::Key::F6) {
            Some(1)
        } else {
            None
        }
    });
    let tab = if pane_cycle.is_none() {
        ctx.input_mut(|input| {
            if input.consume_key(shift, egui::Key::Tab) {
                Some(-1)
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::Tab) {
                Some(1)
            } else {
                None
            }
        })
    } else {
        None
    };
    let target = if let Some(direction) = pane_cycle {
        let pane = pane_location.unwrap_or(if direction > 0 { panes.len() - 1 } else { 0 });
        let next = (pane as isize + direction).rem_euclid(panes.len() as isize) as usize;
        Some(
            remembered[next]
                .filter(|id| panes[next].iter().any(|item| item.id == *id))
                .unwrap_or(panes[next][0].id),
        )
    } else if let Some(direction) = tab {
        let mut stops: Vec<(egui::Id, Option<egui::Id>)> = Vec::new();
        for (pane_index, pane) in panes.iter().enumerate() {
            if dialog == Dialog::Settings && pane_index == 0 {
                let id = remembered[0]
                    .filter(|id| pane.iter().any(|item| item.id == *id))
                    .unwrap_or(pane[0].id);
                stops.push((id, None));
                continue;
            }
            for item in pane {
                if let Some(group_id) = item.tab_group {
                    if let Some(stop) = stops.iter_mut().find(|(_, group)| *group == Some(group_id))
                    {
                        if focused == Some(item.id)
                            || (item.tab_preferred && focused != Some(stop.0))
                        {
                            stop.0 = item.id;
                        }
                    } else {
                        stops.push((item.id, Some(group_id)));
                    }
                } else {
                    stops.push((item.id, None));
                }
            }
        }
        let index = focused
            .and_then(|id| {
                stops.iter().position(|(stop, group)| {
                    *stop == id
                        || group.is_some_and(|group| {
                            panes
                                .iter()
                                .flatten()
                                .any(|item| item.id == id && item.tab_group == Some(group))
                        })
                })
            })
            .unwrap_or(if direction > 0 { stops.len() - 1 } else { 0 });
        Some(stops[(index as isize + direction).rem_euclid(stops.len() as isize) as usize].0)
    } else if let Some((g, i)) = location {
        let editing = groups[g][i].edits_arrows || ctx.text_edit_focused();
        let key = ctx.input_mut(|input| {
            let keys: &[egui::Key] = if editing {
                &[egui::Key::ArrowUp, egui::Key::ArrowDown]
            } else {
                &[
                    egui::Key::ArrowLeft,
                    egui::Key::ArrowRight,
                    egui::Key::ArrowUp,
                    egui::Key::ArrowDown,
                ]
            };
            keys.iter()
                .copied()
                .find(|key| input.consume_key(egui::Modifiers::NONE, *key))
        });
        key.map(|key| {
            let forward = matches!(key, egui::Key::ArrowRight | egui::Key::ArrowDown);
            let current = groups[g][i].rect;
            let horizontal = matches!(key, egui::Key::ArrowLeft | egui::Key::ArrowRight);
            let neighbor = groups[g]
                .iter()
                .filter(|item| item.id != groups[g][i].id)
                .filter_map(|item| {
                    let delta = item.rect.center() - current.center();
                    let primary = if horizontal { delta.x } else { delta.y }
                        * if forward { 1.0 } else { -1.0 };
                    let cross = if horizontal {
                        delta.y.abs()
                    } else {
                        delta.x.abs()
                    };
                    if primary <= 1.0
                        || (horizontal && cross > current.height().max(item.rect.height()) * 0.6)
                    {
                        return None;
                    }
                    Some((item.id, primary + cross * 2.0))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((id, _)) = neighbor {
                id
            } else {
                if groups.len() == 3
                    && dialog == Dialog::Settings
                    && g == 1
                    && key == egui::Key::ArrowLeft
                {
                    return groups[0][0].id;
                }
                let next = if forward {
                    (g + 1) % groups.len()
                } else {
                    (g + groups.len() - 1) % groups.len()
                };
                if forward {
                    groups[next][0].id
                } else {
                    groups[next].last().unwrap().id
                }
            }
        })
    } else {
        None
    };
    if let Some(id) = target {
        if let Some(pane) = panes
            .iter()
            .position(|items| items.iter().any(|item| item.id == id))
        {
            remembered[pane] = Some(id);
        }
        ctx.data_mut(|d| d.insert_temp(memory_id, remembered));
        ctx.memory_mut(|memory| {
            memory.request_focus(id);
            memory.move_focus(egui::FocusDirection::None);
        });
        return true;
    }
    ctx.data_mut(|d| d.insert_temp(memory_id, remembered));
    false
}

pub(super) fn has_focus(ctx: &egui::Context, dialog: Dialog) -> bool {
    if !matches!(
        dialog,
        Dialog::Settings | Dialog::Slideshow | Dialog::PhotoInfo | Dialog::Formats
    ) {
        return false;
    }
    let Some(focused) = ctx.memory(|m| m.focused()) else {
        return false;
    };
    ctx.data(|d| {
        d.get_temp::<PanelFocusGroups>(panel_focus_id())
            .is_some_and(|groups| {
                groups.settings == (dialog == Dialog::Settings)
                    && groups
                        .groups
                        .iter()
                        .flatten()
                        .any(|item| item.id == focused)
            })
    })
}

#[derive(Clone)]
struct ShortcutCapture {
    action: Action,
    old: Option<Binding>,
    candidate: Option<Binding>,
    error: Option<String>,
    armed: bool,
}
#[cfg(test)]
pub(super) fn visual_shortcut_capture(ctx: &egui::Context, captured: bool) {
    let binding = shortcuts::bindings(&Settings::default().shortcuts, &Action::Close)[0].clone();
    ctx.data_mut(|d| {
        d.insert_temp(
            shortcut_capture_id(),
            ShortcutCapture {
                action: Action::Close,
                old: None,
                candidate: captured.then_some(binding),
                error: None,
                armed: !captured,
            },
        )
    });
}
fn shortcut_capture_id() -> egui::Id {
    egui::Id::unique("shortcut-capture")
}
fn shortcut_reset_confirm_id() -> egui::Id {
    egui::Id::unique("shortcut-reset-confirm")
}
pub(super) fn shortcut_reset_pending(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<Option<Option<Action>>>(shortcut_reset_confirm_id()))
        .is_some()
}
pub(super) fn shortcut_reset_handles_keys(ctx: &egui::Context) -> bool {
    if !shortcut_reset_pending(ctx) {
        return false;
    }
    if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        ctx.data_mut(|d| d.remove::<Option<Option<Action>>>(shortcut_reset_confirm_id()));
    }
    true
}
fn request_shortcut_reset(ctx: &egui::Context, action: Option<Action>) {
    ctx.data_mut(|d| {
        d.remove::<ShortcutCapture>(shortcut_capture_id());
        d.insert_temp(shortcut_reset_confirm_id(), Some(action));
    });
}
fn shortcut_reset_error_id() -> egui::Id {
    egui::Id::unique("shortcut-reset-error")
}
fn capture_validation(
    settings: &Settings,
    capture: &ShortcutCapture,
    binding: &Binding,
) -> Result<(), String> {
    let mut map = settings.shortcuts.clone();
    let mut current = shortcuts::bindings(&map, &capture.action);
    if let Some(old) = &capture.old
        && let Some(index) = current.iter().position(|b| b == old)
    {
        current.remove(index);
    }
    map.insert(capture.action, current);
    shortcuts::validate_assignment(&map, capture.action, binding)
}
/// Consume recorder input before any application shortcut dispatch.
pub(super) fn capture_shortcut_input(ctx: &egui::Context, settings: &Settings) -> bool {
    let id = shortcut_capture_id();
    let Some(mut capture) = ctx.data(|d| d.get_temp::<ShortcutCapture>(id)) else {
        return false;
    };
    let events = ctx.input_mut(|input| {
        let events = input.events.clone();
        input.events.retain(|event| match event {
            egui::Event::Key {
                key: egui::Key::Tab | egui::Key::Enter,
                ..
            } if !capture.armed => true,
            egui::Event::Key { .. } | egui::Event::Text(_) => false,
            egui::Event::Copy if capture.armed => false,
            _ => true,
        });
        events
    });
    for event in &events {
        if let egui::Event::Key {
            key: egui::Key::Escape,
            pressed: true,
            repeat: false,
            ..
        } = event
        {
            ctx.data_mut(|d| d.remove::<ShortcutCapture>(id));
            return true;
        }
        if capture.armed
            && matches!(
                event,
                egui::Event::Copy
                    | egui::Event::Key {
                        pressed: true,
                        repeat: false,
                        ..
                    }
            )
            && let Some(binding) = Binding::from_event(event)
        {
            capture.error = capture_validation(settings, &capture, &binding).err();
            capture.armed = false;
            capture.candidate = Some(binding);
            break;
        }
    }
    if capture.armed
        && let Some(binding) = crate::shortcuts::take_native_capture(ctx)
    {
        capture.error = capture_validation(settings, &capture, &binding).err();
        capture.armed = false;
        capture.candidate = Some(binding);
    }
    ctx.data_mut(|d| d.insert_temp(id, capture));
    true
}

const SHORTCUT_GROUPS: &[(&str, &[Action])] = &[
    (
        "application",
        &[
            Action::Close,
            Action::Fullscreen,
            Action::OpenImage,
            Action::OpenFolder,
            Action::Lock,
            Action::FolderPanel,
            Action::Overlay,
            Action::Gallery,
            Action::Settings,
            Action::Help,
        ],
    ),
    (
        "slideshow-and-navigation",
        &[
            Action::SlideshowSettings,
            Action::PhotoInfo,
            Action::TogglePlayback,
            Action::PlaybackFaster,
            Action::PlaybackSlower,
            Action::Previous,
            Action::Next,
            Action::First,
            Action::Last,
            Action::GalleryUp,
            Action::GalleryDown,
            Action::Activate,
            Action::FolderSearch,
            Action::ParentFolder,
        ],
    ),
    (
        "view",
        &[
            Action::GalleryNames,
            Action::GalleryRecursive,
            Action::Fit,
            Action::ActualSize,
            Action::CycleImageScale,
            Action::ZoomIn,
            Action::ZoomOut,
            Action::PanLeft,
            Action::PanRight,
            Action::PanUp,
            Action::PanDown,
        ],
    ),
    (
        "photos-and-files",
        &[
            Action::Favorite,
            Action::Rename,
            Action::Move,
            Action::Delete,
            Action::UndoDelete,
            Action::Copy,
            Action::RotateClockwise,
            Action::RotateCounterclockwise,
            Action::Crop,
        ],
    ),
];
fn shortcut_matches(action: Action, bindings: &[Binding], query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty()
        || action.label().to_lowercase().contains(&query)
        || bindings
            .iter()
            .any(|b| b.display().to_lowercase().contains(&query))
}

fn control_track_color(ui: &egui::Ui) -> egui::Color32 {
    ui.visuals().weak_text_color()
}
fn control_style(ui: &mut egui::Ui) {
    let track = control_track_color(ui);
    ui.visuals_mut().widgets.inactive.bg_fill = track;
    ui.visuals_mut().widgets.inactive.bg_stroke.color = track;
    ui.visuals_mut().selection.bg_fill = crate::theme::accent(ui.ctx());
}
fn numeric_field_width(
    ui: &egui::Ui,
    available: f32,
    range: &std::ops::RangeInclusive<f64>,
    unit: &str,
    decimals: usize,
) -> f32 {
    let examples = [
        format!("{:.*} {unit}", decimals, range.start()),
        format!("{:.*} {unit}", decimals, range.end()),
        "1000 ms".to_owned(),
    ];
    let fonts = [
        egui::TextStyle::Monospace.resolve(ui.style()),
        egui::TextStyle::Button.resolve(ui.style()),
    ];
    let mut measured = 0.0_f32;
    for text in &examples {
        for font in &fonts {
            measured = measured.max(
                ui.painter()
                    .layout_no_wrap(text.clone(), font.clone(), ui.visuals().text_color())
                    .size()
                    .x,
            );
        }
    }
    (measured + 2.0 * ui.spacing().button_padding.x + 4.0)
        .max(72.0)
        .min((available - 44.0).max(1.0))
}
pub(super) fn settings_slider(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    unit: &str,
    decimals: usize,
) -> bool {
    ui.label(label);
    let width = ui.available_width();
    let font = egui::TextStyle::Button.resolve(ui.style());
    let text_height = ui
        .painter()
        .layout_no_wrap("1000 ms".to_owned(), font, ui.visuals().text_color())
        .size()
        .y;
    let row_height = (text_height + 2.0 * ui.spacing().button_padding.y).max(32.0);
    let (row, _) = ui.allocate_exact_size(egui::vec2(width, row_height), egui::Sense::hover());
    let value_width = numeric_field_width(ui, width, &range, unit, decimals);
    let gap = 12.0_f32.min((width - value_width).max(0.0));
    let rail_width = (width - value_width - gap).max(1.0);
    let rail_rect = egui::Rect::from_min_size(row.min, egui::vec2(rail_width, row_height));
    let value_rect =
        egui::Rect::from_min_max(egui::pos2(row.right() - value_width, row.top()), row.max);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(row)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.set_clip_rect(child.clip_rect().intersect(row));
    let slider = child
        .scope(|ui| {
            control_style(ui);
            ui.spacing_mut().slider_width = rail_width;
            ui.put(
                rail_rect,
                egui::Slider::new(value, range.clone())
                    .show_value(false)
                    .trailing_fill(true),
            )
        })
        .inner;
    slider.widget_info(|| egui::WidgetInfo::slider(child.is_enabled(), *value, label));
    let number = child.put(
        value_rect,
        egui::DragValue::new(value)
            .range(range)
            .fixed_decimals(decimals)
            .custom_formatter(move |value, _| crate::number_format::decimal(value, decimals))
            .custom_parser(crate::number_format::parse_decimal)
            .suffix(format!(" {unit}")),
    );
    panel_focus_item(&child, &slider, true);
    panel_focus_item(&child, &number, true);
    number.widget_info(|| {
        let mut info = egui::WidgetInfo::drag_value(child.is_enabled(), *value);
        info.label = Some(trf("value", &[("label", (label).to_string())]));
        info
    });
    #[cfg(test)]
    child.ctx().data_mut(|d| {
        d.insert_temp(
            egui::Id::unique("settings-slider-test-rects"),
            (slider.rect, number.rect),
        )
    });
    slider.changed() || number.changed()
}
fn settings_checkbox_description(ui: &mut egui::Ui, text: impl Into<String>) {
    let inset = 22.0 + ui.spacing().icon_spacing.max(8.0);
    let color = ui.visuals().weak_text_color();
    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: inset.round() as i8,
            ..Default::default()
        })
        .show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(text.into()).color(color)).wrap());
        });
}

fn settings_checkbox(ui: &mut egui::Ui, value: &mut bool, label: &str) -> egui::Response {
    let response = crate::widgets::checkbox(ui, value, label);
    panel_focus_item(ui, &response, false);
    response
}
fn settings_segment_width<T>(ui: &egui::Ui, font: &egui::FontId, options: &[(T, &str)]) -> f32 {
    options
        .iter()
        .map(|(_, label)| {
            ui.painter()
                .layout_no_wrap((*label).to_owned(), font.clone(), ui.visuals().text_color())
                .size()
                .x
        })
        .fold(0.0_f32, f32::max)
        + ui.spacing().button_padding.x * 2.0
}

fn settings_segments<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    value: &mut T,
    options: &[(T, &str)],
) -> bool {
    let mut changed = false;
    let font = egui::TextStyle::Button.resolve(ui.style());
    let width = settings_segment_width(ui, &font, options);
    let height = (font.size + ui.spacing().button_padding.y * 2.0).max(32.0);
    let width = width.min(((ui.available_width() - 8.0) / options.len() as f32).max(1.0));
    let track = crate::theme::surface(ui.ctx());
    let accent = crate::theme::accent(ui.ctx());
    let selected_fill = egui::Color32::from_rgb(
        ((track.r() as u16 * 4 + accent.r() as u16) / 5) as u8,
        ((track.g() as u16 * 4 + accent.g() as u16) / 5) as u8,
        ((track.b() as u16 * 4 + accent.b() as u16) / 5) as u8,
    );
    egui::Frame::new()
        .fill(track)
        .corner_radius(9)
        .inner_margin(3)
        .show(ui, |ui| {
            let tab_group = ui.scope_id().with("settings-segments");
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for (option, label) in options {
                    let selected = *value == *option;
                    let response = ui.add_sized(
                        [width, height],
                        egui::Button::new(*label)
                            .fill(if selected {
                                selected_fill
                            } else {
                                egui::Color32::TRANSPARENT
                            })
                            .stroke(egui::Stroke::NONE)
                            .corner_radius(7)
                            .wrap_mode(egui::TextWrapMode::Extend),
                    );
                    panel_focus_item_group(ui, &response, false, Some(tab_group), selected);
                    if response.has_focus() {
                        ui.painter().rect_stroke(
                            response.rect.shrink(1.0),
                            7.0,
                            egui::Stroke::new(1.5, Color32::WHITE),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if response.clicked() && !selected {
                        *value = *option;
                        changed = true;
                    }
                }
            });
        });
    changed
}

// Long translated labels stay legible in a narrow pane or at high UI zoom.
fn startup_choice<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    key: &str,
    value: &mut T,
    options: &[(T, &str)],
) -> bool {
    let font = egui::TextStyle::Button.resolve(ui.style());
    if settings_segment_width(ui, &font, options) * options.len() as f32 + 8.0
        <= ui.available_width()
    {
        return settings_segments(ui, value, options);
    }
    let old = *value;
    let selected = options
        .iter()
        .find(|(option, _)| *option == old)
        .map(|(_, label)| *label);
    let response = crate::menu_navigation::combo(
        ui,
        key,
        egui::ComboBox::from_id_salt(key)
            .width(ui.available_width())
            .selected_text(selected.unwrap_or_default()),
        |ui, menu| {
            for &(option, label) in options {
                menu.item(ui.selectable_value(value, option, label));
            }
        },
    );
    panel_focus_item(ui, &response.response, false);
    *value != old
}

fn settings_vertical_band(
    bounds: egui::Rect,
    metadata: Option<egui::Rect>,
    strip: Option<egui::Rect>,
    minimum: f32,
) -> (f32, f32) {
    let safe_top = (bounds.top() + 72.0).min(bounds.bottom());
    let safe_bottom = (bounds.bottom() - 8.0).max(safe_top);
    let top = metadata.map_or(safe_top, |r| {
        (r.bottom() + 12.0).clamp(safe_top, safe_bottom)
    });
    let bottom = strip.map_or(safe_bottom, |r| {
        (r.top() - 12.0).clamp(safe_top, safe_bottom)
    });
    let center = (top + bottom) * 0.5;
    let wanted = (bottom - top).max(minimum).min(safe_bottom - safe_top);
    let top = (center - wanted * 0.5).clamp(safe_top, safe_bottom - wanted);
    (top, top + wanted)
}
pub(super) fn panel_vertical_band(
    bounds: egui::Rect,
    _settings: bool,
    fullscreen: bool,
    metadata: Option<egui::Rect>,
    strip: Option<egui::Rect>,
    comfort: f32,
    title_height: f32,
) -> (f32, f32) {
    let (top, bottom) = settings_vertical_band(bounds, metadata, strip, 0.0);
    if comfort > bottom - top + 1.0 {
        let safe_top =
            (bounds.top() + if fullscreen { 0.0 } else { title_height }).min(bounds.bottom());
        (safe_top, bounds.bottom())
    } else {
        (top, bottom)
    }
}

#[cfg(test)]
pub(super) fn visual_panel_required_height(ctx: &egui::Context) -> Option<f32> {
    ctx.data(|data| data.get_temp::<f32>(egui::Id::unique("side-panel-content-measure")))
}
pub(super) fn current_panel_anchor(ctx: &egui::Context, key: &str) -> Option<egui::Rect> {
    ctx.data(|d| d.get_temp::<(u64, egui::Rect)>(egui::Id::unique(key)))
        .filter(|(pass, _)| *pass == ctx.cumulative_pass_nr())
        .map(|(_, rect)| rect)
}

#[derive(Clone, Copy)]
struct PanelMetadataAnchor {
    bounds: egui::Rect,
    pixels_per_point: f32,
    font_size: f32,
    fullscreen: bool,
    settings: bool,
    last_pass: u64,
    rect: egui::Rect,
}

// Freeze the metadata reservation while the panel remains open. Transitions can
// temporarily omit the path bubble and a new photo can have a different path
// length; neither should make the panel jump. Layout changes start a new anchor.
pub(super) fn stable_panel_metadata_anchor(
    ctx: &egui::Context,
    bounds: egui::Rect,
    fullscreen: bool,
    settings: bool,
    metadata: Option<egui::Rect>,
) -> egui::Rect {
    let pass = ctx.cumulative_pass_nr();
    let pixels_per_point = ctx.pixels_per_point();
    let font_size = crate::theme::font_size(ctx, 15.0);
    let resolution_font_size = crate::theme::font_size(ctx, 12.0);
    let id = egui::Id::unique("side-panel-metadata-reservation");
    ctx.data_mut(|data| {
        let previous = data.get_temp::<PanelMetadataAnchor>(id).filter(|entry| {
            entry.bounds == bounds
                && entry.pixels_per_point == pixels_per_point
                && entry.font_size == font_size
                && entry.fullscreen == fullscreen
                && entry.settings == settings
                && pass.saturating_sub(entry.last_pass) <= 1
        });
        let rect = previous.map(|entry| entry.rect).unwrap_or_else(|| {
            metadata.unwrap_or_else(|| {
                // Reserve one path line and the resolution line before the first
                // bubble appears, including its frame and line spacing.
                let top = bounds.top() + 76.0;
                let height = 20.0 + font_size + resolution_font_size + 4.0;
                egui::Rect::from_min_size(egui::pos2(bounds.right(), top), egui::vec2(0.0, height))
            })
        });
        data.insert_temp(
            id,
            PanelMetadataAnchor {
                bounds,
                pixels_per_point,
                font_size,
                fullscreen,
                settings,
                last_pass: pass,
                rect,
            },
        );
        rect
    })
}

const SHORTCUTS_CATEGORY: usize = 4;

impl Viewer {
    pub(super) fn dialogs(&mut self, ctx: &egui::Context) {
        self.process_delete_confirmation();
        if self.dialog == Dialog::ConfirmPermanentDelete {
            self.permanent_delete_panel(ctx);
            return;
        }
        if self.dialog == Dialog::None {
            return;
        }
        if self.dialog.is_unlock() && self.config.privacy.pin_hash.is_none() {
            self.finish_unlock_dialog();
            return;
        }
        if self.dialog.has_side_panel() {
            self.side_panel(ctx);
            if !self.dialog.is_unlock() {
                return;
            }
        }
        if self.dialog == Dialog::Move {
            self.move_panel(ctx);
            return;
        }
        if self.dialog == Dialog::Updates {
            self.update_panel(ctx);
            return;
        }
        if self.dialog == Dialog::About {
            self.about_panel(ctx);
            return;
        }
        if self.dialog == Dialog::Help {
            self.keyboard_shortcuts_panel(ctx);
            return;
        }
        if self.dialog == Dialog::Rename {
            self.rename_panel(ctx);
            return;
        }
        let id = egui::Id::unique("viewer-auxiliary-dialog");
        let title = match self.dialog {
            Dialog::Unlock | Dialog::UnlockSettings => tr("private-mode"),
            Dialog::Browse => tr("open"),
            _ => return,
        };
        if let SystemUnlock::Pending(token) = self.system_unlock
            && token != self.operation_generation
        {
            self.system_unlock = SystemUnlock::PinFallback;
        }
        if self.dialog.is_unlock() && self.can_use_system_unlock() {
            if self.system_unlock == SystemUnlock::Ready && !self.privacy_session.restoring() {
                if self.system_unlock_owner_visible() {
                    self.start_system_unlock();
                } else {
                    ctx.request_repaint_after(std::time::Duration::from_millis(16));
                }
            }
            if self.system_unlock != SystemUnlock::PinFallback || self.privacy_session.restoring() {
                // Keep parent-window input modal without drawing a PIN form
                // underneath the system prompt or while restoring a token.
                egui::Modal::new(id)
                    .frame(egui::Frame::NONE)
                    .backdrop_color(Color32::TRANSPARENT)
                    .show(ctx, |_| {});
                return;
            }
        }
        let width = 510.0_f32.min((ctx.content_rect().width() - 32.0).max(1.0));
        let mut close = false;
        let mut unlock = false;
        let mut system_unlock = false;
        let mut open_folder = None;
        let unlock_frame_key = egui::Id::unique("unlock-dialog-last-frame");
        let frame = ctx.cumulative_frame_nr();
        let unlock_first = self.dialog.is_unlock()
            && ctx.data_mut(|d| {
                let previous = d.get_temp::<u64>(unlock_frame_key);
                d.insert_temp(unlock_frame_key, frame);
                previous.is_none_or(|last| frame.saturating_sub(last) > 1)
            });
        if unlock_first {
            ctx.data_mut(|d| d.remove::<String>(egui::Id::unique("unlock-dialog-error")));
        }
        let modal = egui::Modal::new(id)
            .area(
                crate::widgets::centered_floating_area(ctx, id, egui::vec2(width, 360.0))
                    .order(egui::Order::Foreground),
            )
            .frame(crate::widgets::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width((width - 40.0).max(1.0));
                close = crate::widgets::dialog_header(ui, id, title).clicked();
                ui.add_space(8.0);
                match self.dialog {
                    Dialog::Unlock | Dialog::UnlockSettings if self.privacy_session.restoring() => {
                        ui.spinner();
                        ui.label(tr("verifying-remembered-access"));
                        ui.ctx().request_repaint_after(Duration::from_millis(100));
                    }
                    Dialog::Unlock | Dialog::UnlockSettings => {
                        ui.label("PIN");
                        let input = ui.add(crate::widgets::text_input(
                            egui::TextEdit::singleline(&mut self.pin)
                                .id(id.with("pin"))
                                .password(true)
                                .desired_width(ui.available_width())
                                .hint_text("PIN"),
                        ));
                        if unlock_first {
                            input.request_focus();
                        }
                        if input.changed() {
                            ctx.data_mut(|d| {
                                d.remove::<String>(egui::Id::unique("unlock-dialog-error"))
                            });
                        }
                        let error = ctx.data(|d| {
                            d.get_temp::<String>(egui::Id::unique("unlock-dialog-error"))
                        });
                        unlock_error_space(ui, &input, error, Instant::now() < self.retry_at);
                        if (input.has_focus() || input.lost_focus())
                            && ui.input(|i| i.key_pressed(egui::Key::Enter))
                            && !self.busy
                            && Instant::now() >= self.retry_at
                        {
                            unlock = true;
                        }
                        crate::widgets::dialog_footer(ui, |ui| {
                            if ui.button(tr("cancel")).clicked() {
                                close = true;
                            }
                            if ui
                                .add_enabled(
                                    !self.busy && Instant::now() >= self.retry_at,
                                    egui::Button::new(tr("unlock")),
                                )
                                .clicked()
                            {
                                unlock = true;
                            }
                            if self.can_use_system_unlock()
                                && ui
                                    .add_enabled(
                                        !self.busy,
                                        egui::Button::new(if cfg!(target_os = "macos") {
                                            "Touch ID"
                                        } else {
                                            "Windows Hello"
                                        }),
                                    )
                                    .clicked()
                            {
                                system_unlock = true;
                            }
                            ui.with_layout(
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(
                                                if self.config.privacy.session_minutes > 0 {
                                                    tr("access-is-remembered-after-closing")
                                                } else {
                                                    tr("this-session-only")
                                                },
                                            )
                                            .color(ui.visuals().weak_text_color()),
                                        )
                                        .wrap(),
                                    );
                                },
                            );
                        });
                    }
                    Dialog::Browse => {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button(tr("parent-folder")).clicked()
                                && let Some(p) = self
                                    .browse_path
                                    .as_ref()
                                    .and_then(|p| p.parent())
                                    .map(|p| p.to_owned())
                            {
                                self.browse_to(p);
                            }
                            let response = ui.add(crate::widgets::text_input(
                                egui::TextEdit::singleline(&mut self.browse_input)
                                    .desired_width(320.0)
                                    .hint_text(tr("folder-or-image-path")),
                            ));
                            if ui.button(tr("go")).clicked()
                                || (response.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                            {
                                let path = self
                                    .browse_path
                                    .as_ref()
                                    .filter(|p| display_path(p) == self.browse_input.trim())
                                    .cloned()
                                    .unwrap_or_else(|| PathBuf::from(self.browse_input.trim()));
                                self.browse_input = self
                                    .browse_path
                                    .as_ref()
                                    .map(|p| display_path(p))
                                    .unwrap_or_default();
                                self.browse_to(path);
                            }
                        });
                        if self.browse_loading {
                            ui.spinner();
                        }
                        let mut chosen = None;
                        egui::ScrollArea::vertical()
                            .max_height((ctx.content_rect().height() - 250.0).clamp(40.0, 320.0))
                            .show(ui, |ui| {
                                for entry in &self.browse_entries {
                                    if ui
                                        .selectable_label(
                                            false,
                                            if entry.directory {
                                                trf("folder-2", &[("a", (entry.name).to_string())])
                                            } else {
                                                entry.name.clone()
                                            },
                                        )
                                        .clicked()
                                    {
                                        chosen = Some(entry.path.clone());
                                    }
                                }
                            });
                        if let Some(path) = chosen {
                            self.browse_to(path);
                        }
                        crate::widgets::dialog_footer(ui, |ui| {
                            if ui.button(tr("close")).clicked() {
                                close = true;
                            }
                            if self.browse_folder
                                && ui
                                    .add_enabled(
                                        !self.browse_loading && self.browse_path.is_some(),
                                        egui::Button::new(tr("use-this-folder")),
                                    )
                                    .clicked()
                            {
                                open_folder = self.browse_path.clone();
                            }
                        });
                    }
                    _ => {}
                }
            });
        if self.dialog == Dialog::UnlockSettings {
            ctx.move_to_top(modal.response.layer_id);
        }
        if unlock {
            self.unlock();
        }
        if system_unlock {
            ctx.data_mut(|d| d.remove::<String>(egui::Id::unique("unlock-dialog-error")));
            self.start_system_unlock();
        }
        if let Some(path) = open_folder {
            let catalog = self.browse_catalog;
            self.close_browse();
            if catalog {
                self.add_source(path);
            } else {
                self.open_target(path, true);
            }
        } else if close {
            if self.dialog == Dialog::Browse {
                self.close_browse();
                return;
            }
            if self.dialog.is_unlock() {
                self.dismiss_unlock_dialog();
                return;
            }
            self.dialog = Dialog::None;
            self.browse_clear();
            self.reset_privacy_form();
            ctx.data_mut(|d| d.remove::<String>(egui::Id::unique("unlock-dialog-error")));
            self.save();
        }
    }
    fn permanent_delete_panel(&mut self, ctx: &egui::Context) {
        let Some(request) = self.delete_confirmations.front() else {
            self.dialog = Dialog::None;
            return;
        };
        if !self.allowed(&request.path) {
            self.finish_delete_confirmation(false);
            return;
        }
        let id = egui::Id::unique("permanent-delete-confirmation");
        let width = (ctx.content_rect().width() - 24.0).clamp(1.0, 520.0);
        let frame = crate::widgets::dialog_frame(ctx);
        let mut answer = None;
        let modal = egui::Modal::new(id)
            .area(crate::widgets::centered_floating_area(
                ctx,
                id,
                egui::vec2(width, 210.0),
            ))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width((width - frame.total_margin().sum().x).max(1.0));
                if crate::widgets::dialog_header(ui, id, tr("permanent-delete-question-title"))
                    .clicked()
                {
                    answer = Some(false);
                }
                ui.add_space(ui.spacing().item_spacing.y);
                ui.label(tr("permanent-delete-no-trash-question"));
                let path = crate::path_display::display_path(&request.path);
                let font = egui::TextStyle::Body.resolve(ui.style());
                let label = middle_ellipsize_path(ui, &path, ui.available_width(), &font);
                ui.weak(label).on_hover_text(path);
                if request.source.is_some() {
                    ui.add_space(crate::ui_design::group_gap(ui));
                    crate::widgets::checkbox(
                        ui,
                        &mut self.remember_delete_source,
                        tr("remember-permanent-delete-source"),
                    );
                }
                crate::widgets::dialog_footer(ui, |ui| {
                    if ui.button(tr("confirm-permanent-delete-no")).clicked() {
                        answer = Some(false);
                    }
                    if ui.button(tr("confirm-permanent-delete-yes")).clicked() {
                        answer = Some(true);
                    }
                });
            });
        if let Some(answer) = answer.or_else(|| modal.should_close().then_some(false)) {
            self.finish_delete_confirmation(answer);
        }
    }

    fn keyboard_shortcuts_panel(&mut self, ctx: &egui::Context) {
        let window = ctx.content_rect();
        let margin = 12.0;
        let mut area = window.shrink(margin);
        let title_bottom = window.top() + self.window_header_height(ctx);
        let floating_header = (self.uses_floating_header() && self.top_controls_alpha() > 0.0)
            .then(|| ctx.memory(|m| m.area_rect(egui::Id::unique("native-header"))))
            .flatten();
        for upper in [
            floating_header,
            current_panel_anchor(ctx, "settings-metadata-rect"),
        ]
        .into_iter()
        .flatten()
        {
            area.min.y = area.min.y.max(upper.bottom() + margin);
        }
        if title_bottom > window.top() {
            area.min.y = area.min.y.max(title_bottom + margin);
        }
        for lower in [
            self.dock_rect,
            current_panel_anchor(ctx, "settings-filmstrip-rect"),
        ]
        .into_iter()
        .flatten()
        {
            area.max.y = area.max.y.min(lower.top() - margin);
        }
        // On very short windows the scroll body needs at least one visible row.
        if area.height() < 170.0 * (crate::theme::font_size(ctx, 14.0) / 14.0).max(1.0) {
            area.min.y = title_bottom.max(window.top() + margin);
            area.max.y = window.bottom() - margin;
        }
        let width = area.width().clamp(1.0, 640.0);
        let id = egui::Id::unique("keyboard-shortcuts-panel");
        let frame = crate::widgets::dialog_frame(ctx);
        let mut close = false;
        let mut edit = false;
        egui::Modal::new(id)
            .area(
                crate::widgets::centered_floating_area_in(
                    ctx,
                    id,
                    egui::vec2(width, area.height().max(1.0)),
                    area,
                )
                .order(egui::Order::Foreground),
            )
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width((width - frame.total_margin().sum().x).max(1.0));
                close = crate::widgets::dialog_header(ui, id, tr("keyboard-shortcuts")).clicked();
                ui.add_space(ui.spacing().item_spacing.y);
                let spacing = ui.spacing();
                let footer_row = (ui.text_style_height(&egui::TextStyle::Button)
                    + 2.0 * spacing.button_padding.y)
                    .max(spacing.interact_size.y);
                let footer_height = footer_row
                    + 2.0 * crate::ui_design::group_gap(ui)
                    + 4.0 * spacing.item_spacing.y
                    + 2.0;
                let body_height = (area.height()
                    - frame.total_margin().sum().y
                    - ui.min_rect().height()
                    - footer_height)
                    .max(1.0);
                egui::ScrollArea::vertical()
                    .max_height(body_height)
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(tr("f6-shift-f6-next-previous-window-region"))
                                .color(ui.visuals().weak_text_color()),
                        );
                        ui.label(
                            RichText::new(tr("tab-shift-tab-next-previous-control"))
                                .color(ui.visuals().weak_text_color()),
                        );
                        ui.add_space(crate::ui_design::group_gap(ui));
                        egui::Grid::new("shortcuts").striped(true).show(ui, |ui| {
                            for action in Action::ALL {
                                let names = shortcuts::bindings(&self.config.shortcuts, &action)
                                    .iter()
                                    .map(Binding::display)
                                    .collect::<Vec<_>>()
                                    .join(" / ");
                                ui.label(
                                    RichText::new(if names.is_empty() { "—" } else { &names })
                                        .color(crate::theme::accent_text(ui.ctx())),
                                );
                                if action == Action::Lock && self.config.privacy.pin_hash.is_none()
                                {
                                    ui.vertical(|ui| {
                                        ui.label(action.label());
                                        ui.weak(tr("shortcut-lock-requires-pin"));
                                    });
                                } else {
                                    ui.label(action.label());
                                }
                                ui.end_row();
                            }
                        });
                        ui.label(tr("mouse-left-and-right-buttons-go-to-the"));
                    });
                crate::widgets::dialog_footer_with_row_height(ui, footer_row, |ui| {
                    edit = ui.button(tr("edit-keyboard-shortcuts")).clicked();
                    close |= ui.button(tr("close")).clicked();
                });
            });
        if edit {
            ctx.data_mut(|d| {
                d.insert_temp(egui::Id::unique("settings-category"), SHORTCUTS_CATEGORY)
            });
            self.dialog = Dialog::Settings;
        } else if close {
            self.dialog = Dialog::None;
        }
    }
    fn rename_panel(&mut self, ctx: &egui::Context) {
        let Some(session) = self.rename_session.as_ref() else {
            self.dialog = Dialog::None;
            return;
        };
        let session_id = session.id;
        let source = session.source.clone();
        let id = egui::Id::unique("rename-panel");
        let focus_key = id.with(("focus", session_id));
        let error_key = id.with(("error", session_id));
        let size = egui::vec2(
            460.0_f32.min((ctx.content_rect().width() - 32.0).max(1.0)),
            200.0,
        );
        let mut close = false;
        let mut submit = false;
        egui::Modal::new(id)
            .area(
                crate::widgets::centered_floating_area(ctx, id, size)
                    .order(egui::Order::Foreground),
            )
            .frame(crate::widgets::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width((size.x - 40.0).max(1.0));
                close = crate::widgets::dialog_header(ui, id, tr("rename-photo")).clicked();
                ui.add_space(8.0);
                ui.label(tr("filename"));
                let pending = self.rename_pending.is_some();
                let input = ui.add_enabled(
                    !pending,
                    crate::widgets::text_input(
                        egui::TextEdit::singleline(&mut self.rename)
                            .id(id.with("input"))
                            .desired_width(ui.available_width()),
                    ),
                );
                if !pending && !ctx.data(|d| d.get_temp::<bool>(focus_key).unwrap_or(false)) {
                    input.request_focus();
                    ctx.data_mut(|d| d.insert_temp(focus_key, true));
                }
                if input.changed() {
                    ctx.data_mut(|d| d.remove::<String>(error_key));
                }
                let error = ctx.data(|d| d.get_temp::<String>(error_key));
                privacy_field_error(ui, &input, &error);
                if pending
                    && let Some(started) =
                        ctx.data(|d| d.get_temp::<Instant>(id.with(("started", session_id))))
                {
                    let delay = std::time::Duration::from_millis(150);
                    if let Some(remaining) = delay.checked_sub(started.elapsed()) {
                        ctx.request_repaint_after(remaining);
                    } else {
                        ui.label(tr("renaming"));
                    }
                }
                if !pending
                    && (input.has_focus() || input.lost_focus())
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    submit = true;
                }
                crate::widgets::dialog_footer(ui, |ui| {
                    if ui.button(tr("cancel")).clicked() {
                        close = true;
                    }
                    if ui
                        .add_enabled(
                            self.rename_session_current(),
                            egui::Button::new(tr("rename")),
                        )
                        .clicked()
                    {
                        submit = true;
                    }
                });
            });
        if close {
            self.dialog = Dialog::None;
            self.rename_session = None;
            ctx.data_mut(|d| {
                d.remove::<String>(error_key);
                d.remove::<bool>(focus_key);
            });
        } else if submit && self.rename_session_current() {
            match crate::files::renamed_path(&source, &self.rename) {
                Ok(_) => self.submit_rename(),
                Err(error) => {
                    ctx.data_mut(|d| d.insert_temp(error_key, error.to_string()));
                }
            }
        }
    }
    pub(super) fn recent_side_panel_rect(&self, ctx: &egui::Context) -> Option<egui::Rect> {
        // Hover runs before painting. On open or resize wait until the current
        // panel has been placed, including any position set by dragging.
        let frame = ctx.cumulative_frame_nr();
        ctx.data(|data| {
            data.get_temp::<(u64, Dialog, egui::Rect, egui::Rect)>(egui::Id::unique(
                "side-panel-hit-rect",
            ))
        })
        .filter(|(last, dialog, bounds, _)| {
            frame.saturating_sub(*last) <= 1
                && *dialog == self.dialog
                && *bounds == ctx.content_rect()
        })
        .map(|(_, _, _, panel)| panel)
    }
    pub(super) fn side_panel(&mut self, ctx: &egui::Context) -> egui::Rect {
        let bounds = ctx.content_rect();
        let modal_unlock = self.dialog == Dialog::UnlockSettings;
        let settings = self.dialog == Dialog::Settings || modal_unlock;
        let formats = self.dialog == Dialog::Formats;
        let info = matches!(self.dialog, Dialog::PhotoInfo | Dialog::Formats);
        let close_region = if settings {
            2
        } else if info {
            1
        } else {
            self.config.slideshow_sources.len() + 1
        };
        let group_count = if settings { 3 } else { close_region + 2 };
        ctx.data_mut(|data| {
            data.insert_temp(
                panel_focus_work_id(),
                PanelFocusGroups {
                    settings,
                    current: 0,
                    groups: vec![Vec::new(); group_count],
                },
            )
        });
        let font_size = crate::theme::font_size(ctx, 14.0);
        let metadata = Some(stable_panel_metadata_anchor(
            ctx,
            bounds,
            self.config.fullscreen,
            settings,
            current_panel_anchor(ctx, "settings-metadata-rect"),
        ));
        let strip = current_panel_anchor(ctx, "settings-filmstrip-rect");
        // Navigation and content share stable window-relative geometry.
        let comfort = 420.0 * (font_size / 14.0).max(1.0);
        let (top, bottom) = panel_vertical_band(
            bounds,
            settings,
            self.config.fullscreen,
            metadata,
            strip,
            comfort,
            self.window_header_height(ctx),
        );
        let height = (bottom - top).max(1.0);
        let panel_rect = if formats {
            let width = (bounds.width() - 24.0).clamp(1.0, 1000.0);
            egui::Rect::from_center_size(bounds.center(), egui::vec2(width, height))
        } else {
            let width = (if settings { 700.0_f32 } else { 650.0_f32 })
                .min((bounds.width() - 16.0).max(1.0));
            egui::Rect::from_min_size(
                egui::pos2(bounds.right() - width - 8.0, top),
                egui::vec2(width, height),
            )
        };
        let mut close = false;
        let panel_id = egui::Id::unique(if formats {
            "viewer-formats-panel"
        } else {
            "viewer-side-panel"
        });
        let panel = crate::widgets::floating_area(ctx, panel_id, panel_rect)
            .order(egui::Order::Foreground)
            .enabled(!modal_unlock)
            .constrain(false)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(panel_rect.size(), egui::Sense::hover());
                self.panel_glass_background(ui, rect);
                let fill = if self.config.glass_panels {
                    panel_surface(ui.ctx())
                } else {
                    crate::theme::surface(ui.ctx())
                };
                ui.painter().rect_filled(rect, 12.0, fill);
                ui.painter().rect_stroke(
                    rect,
                    12.0,
                    egui::Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
                    egui::StrokeKind::Inside,
                );
                let inner = rect.shrink(ui.spacing().window_margin.left as f32);
                let mut header = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(inner)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                header.set_clip_rect(header.clip_rect().intersect(inner));
                panel_focus_region(ctx, close_region);
                let response = crate::widgets::dialog_header(
                    &mut header,
                    panel_id,
                    if settings {
                        tr("settings")
                    } else if formats {
                        tr("supported-formats")
                    } else if info {
                        tr("photo-information")
                    } else {
                        tr("slideshow")
                    },
                );
                panel_focus_item(&header, &response, false);
                if self.dialog == Dialog::PhotoInfo {
                    crate::keyboard_navigation::register(
                        ctx,
                        crate::keyboard_navigation::PHOTO,
                        3,
                        false,
                        &response,
                    );
                }
                close = response.clicked();
                header.separator();
                let (body_bottom, _footer_height) = if info {
                    (inner.bottom(), 0.0)
                } else {
                    let mut footer = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(inner)
                            .layout(egui::Layout::bottom_up(egui::Align::Min)),
                    );
                    footer.set_clip_rect(footer.clip_rect().intersect(inner));
                    let playing = self.playing && self.collection_active;
                    panel_focus_region(
                        ctx,
                        if settings {
                            close_region
                        } else {
                            close_region + 1
                        },
                    );
                    if panel_footer(&mut footer, &self.status, settings, playing) {
                        if settings {
                            close = true;
                        } else if playing {
                            self.user_set_playing(false);
                        } else {
                            let automatic = self.config.slideshow_mode == SlideshowMode::Automatic;
                            self.start_selected_slideshow(automatic);
                        }
                    }
                    footer.separator();
                    (
                        footer.min_rect().top() - ui.spacing().item_spacing.y,
                        footer.min_rect().height(),
                    )
                };
                let top =
                    (header.min_rect().bottom() + ui.spacing().item_spacing.y).min(inner.bottom());
                let bottom = body_bottom.max(top);
                let body_rect = egui::Rect::from_min_max(
                    egui::pos2(inner.left(), top),
                    egui::pos2(inner.right(), bottom),
                );
                let mut body = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(body_rect)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                body.set_clip_rect(body.clip_rect().intersect(body_rect));
                body.set_max_size(body_rect.size());
                body.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                let body_height = body_rect.height();
                #[cfg(test)]
                let mut needed_body_height = 0.0_f32;
                if settings {
                    let category_id = egui::Id::unique("settings-category");
                    let mut category = ctx.data(|d| d.get_temp::<usize>(category_id).unwrap_or(0));
                    let nav_width = 180.0_f32.min((body_rect.width() * 0.35).max(1.0));
                    let gap = crate::ui_design::section_gap(ui);
                    let body_width = (body_rect.width() - nav_width - gap).max(1.0);
                    let horizontal_spacing = body.spacing().item_spacing.x;
                    body.allocate_ui_with_layout(
                        body_rect.size(),
                        egui::Layout::left_to_right(egui::Align::Min),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            ui.allocate_ui_with_layout(
                                egui::vec2(nav_width, body_height),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = horizontal_spacing;
                                    ui.set_width(nav_width);
                                    let _navigation = egui::ScrollArea::vertical()
                                        .id_salt("settings-navigation")
                                        .max_height(body_height)
                                        .auto_shrink([false, false])
                                        .show(ui, |ui| {
                                            egui::Frame::new()
                                                .inner_margin(egui::Margin::symmetric(8, 0))
                                                .show(ui, |ui| {
                                                    panel_focus_region(ctx, 0);
                                                    ui.set_max_width((nav_width - 16.0).max(1.0));
                                                    ui.set_width((nav_width - 16.0).max(1.0));
                                                    for &(index, title) in &[
                                                        (0, tr("appearance")),
                                                        (5, tr("browsing")),
                                                        (1, tr("animations")),
                                                        (6, tr("performance")),
                                                        (2, tr("editing")),
                                                        (7, tr("application")),
                                                        (3, tr("privacy")),
                                                        (SHORTCUTS_CATEGORY, tr("shortcuts-2")),
                                                    ] {
                                                        if navigation_button(
                                                            ui,
                                                            category == index,
                                                            title,
                                                        )
                                                        .clicked()
                                                        {
                                                            if category != index {
                                                                if category == 3 {
                                                                    self.reset_privacy_form();
                                                                }
                                                                ctx.data_mut(|d| {
                                                                    d.remove::<ShortcutCapture>(
                                                                        shortcut_capture_id(),
                                                                    )
                                                                });
                                                            }
                                                            category = index;
                                                        }
                                                    }
                                                });
                                        });
                                    #[cfg(test)]
                                    {
                                        needed_body_height =
                                            needed_body_height.max(_navigation.content_size.y);
                                    }
                                },
                            );
                            let divider_x = body_rect.left() + nav_width + (gap + 10.0 - 8.0) * 0.5;
                            ui.painter().line_segment(
                                [
                                    egui::pos2(divider_x, body_rect.top()),
                                    egui::pos2(divider_x, body_rect.bottom()),
                                ],
                                ui.visuals().widgets.noninteractive.bg_stroke,
                            );
                            ui.add_space(gap);
                            ui.allocate_ui_with_layout(
                                egui::vec2(body_width, body_height),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = horizontal_spacing;
                                    ui.set_width(body_width);
                                    ui.set_max_width(body_width);
                                    let _contents = egui::ScrollArea::vertical()
                                        .id_salt(("settings-body", category))
                                        .max_height(body_height)
                                        .auto_shrink([false, false])
                                        .show(ui, |ui| {
                                            panel_focus_region(ctx, 1);
                                            egui::Frame::new()
                                                .inner_margin(egui::Margin::symmetric(10, 0))
                                                .show(ui, |ui| {
                                                    let width = ui.available_width().max(1.0);
                                                    ui.set_width(width);
                                                    ui.set_max_width(width);
                                                    self.settings_panel_body(ui, category);
                                                });
                                        });
                                    #[cfg(test)]
                                    {
                                        needed_body_height =
                                            needed_body_height.max(_contents.content_size.y);
                                    }
                                },
                            );
                        },
                    );
                    ctx.data_mut(|d| d.insert_temp(category_id, category));
                } else if formats {
                    panel_focus_region(ctx, 0);
                    self.formats_panel_body(&mut body);
                } else {
                    panel_focus_region(ctx, 0);
                    let _contents = egui::ScrollArea::vertical()
                        .id_salt("side-panel-body")
                        .max_height(body_height)
                        .auto_shrink([false, false])
                        .show(&mut body, |ui| {
                            egui::Frame::new()
                                .inner_margin(egui::Margin::symmetric(10, 0))
                                .show(ui, |ui| {
                                    let width = ui.available_width().max(1.0);
                                    ui.set_width(width);
                                    ui.set_max_width(width);
                                    #[cfg(test)]
                                    ui.ctx().data_mut(|d| {
                                        d.insert_temp(
                                            egui::Id::unique("slideshow-body-test-rects"),
                                            (body_rect, ui.max_rect()),
                                        )
                                    });
                                    if info {
                                        self.photo_info_body(ui);
                                    } else {
                                        self.slideshow_panel_body(ui);
                                    }
                                });
                        });
                    #[cfg(test)]
                    {
                        needed_body_height = _contents.content_size.y;
                        ctx.data_mut(|d| {
                            d.insert_temp(
                                egui::Id::unique("test-side-panel-scroll-offset"),
                                _contents.state.clamped_offset().y,
                            )
                        });
                    }
                }
                #[cfg(test)]
                let needed_height = 28.0
                    + header.min_rect().height()
                    + _footer_height
                    + 2.0 * ui.spacing().item_spacing.y
                    + needed_body_height;
                #[cfg(test)]
                ctx.data_mut(|d| {
                    d.insert_temp(
                        egui::Id::unique("test-side-panel-body"),
                        (body_rect, needed_body_height),
                    )
                });
                #[cfg(test)]
                ctx.data_mut(|d| {
                    d.insert_temp(
                        egui::Id::unique("side-panel-content-measure"),
                        needed_height,
                    )
                });
            });
        ctx.data_mut(|data| {
            if let Some(groups) = data.get_temp::<PanelFocusGroups>(panel_focus_work_id()) {
                data.insert_temp(panel_focus_id(), groups);
            }
            data.remove::<PanelFocusGroups>(panel_focus_work_id());
        });
        // The gallery and transport dock are also foreground Areas. Their
        // creation/click order must never cover this panel or intercept its footer.
        if !modal_unlock && !egui::Popup::is_any_open(ctx) {
            ctx.move_to_top(panel.response.layer_id);
        }
        if close {
            if info {
                self.close_photo_info();
                if formats {
                    return panel.response.rect;
                }
            } else {
                self.dialog = Dialog::None;
            }
            self.reset_privacy_form();
            ctx.data_mut(|d| d.remove::<ShortcutCapture>(shortcut_capture_id()));
            self.save();
        } else {
            let frame = ctx.cumulative_frame_nr();
            ctx.data_mut(|data| {
                data.insert_temp(
                    egui::Id::unique("side-panel-hit-rect"),
                    (frame, self.dialog, bounds, panel.response.rect),
                );
            });
        }
        panel.response.rect
    }

    fn settings_card(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui)) {
        egui::Frame::new()
            .fill(panel_card_fill(ui.ctx()))
            .stroke(egui::Stroke::new(
                1.0,
                ui.visuals().widgets.noninteractive.bg_stroke.color,
            ))
            .corner_radius(8)
            .inner_margin(crate::ui_design::card_padding(ui))
            .show(ui, |ui| {
                let width = ui.available_width().max(1.0);
                ui.set_width(width);
                ui.set_max_width(width);
                ui.spacing_mut().item_spacing.y = 8.0;
                contents(ui);
            });
        ui.add_space((20.0 - ui.spacing().item_spacing.y).max(0.0));
    }

    fn settings_card_heading(ui: &mut egui::Ui, text: &str) {
        ui.heading(text);
        ui.add_space(8.0);
    }

    fn settings_panel_body(&mut self, ui: &mut egui::Ui, category: usize) {
        if category == 0 {
            Self::settings_card(ui, |ui| {
                use crate::localization::{LanguagePreference, set_language, text};
                Self::settings_card_heading(ui, text("interface-language"));
                let changed = ui
                    .push_id("interface-language", |ui| {
                        settings_segments(
                            ui,
                            &mut self.config.language,
                            &[
                                (LanguagePreference::System, text("use-system-language")),
                                (LanguagePreference::Czech, "Čeština"),
                                (LanguagePreference::English, "English"),
                            ],
                        )
                    })
                    .inner;
                if changed {
                    set_language(self.config.language);
                    self.status.clear();
                    if let Some(info) = &mut self.photo_info {
                        info.select(None, ui.ctx());
                    }
                    self.save();
                    ui.ctx().request_repaint();
                }
            });
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, tr("interface-colors"));
                ui.label(tr("theme"));
                let mut changed = settings_segments(
                    ui,
                    &mut self.config.theme_mode,
                    &[
                        (crate::settings::ThemeMode::System, tr("system")),
                        (crate::settings::ThemeMode::Dark, tr("dark")),
                        (crate::settings::ThemeMode::Light, tr("light")),
                    ],
                );
                ui.add_space(8.0);
                ui.label(tr("accent-color"));
                ui.horizontal(|ui| {
                    let custom =
                        self.config.palette_source == crate::settings::PaletteSource::Custom;
                    let segment_width =
                        (ui.available_width() - if custom { 48.0 } else { 0.0 }).max(1.0);
                    changed |= ui
                        .scope(|ui| {
                            ui.set_max_width(segment_width);
                            settings_segments(
                                ui,
                                &mut self.config.palette_source,
                                &[
                                    (crate::settings::PaletteSource::Original, tr("default")),
                                    (crate::settings::PaletteSource::System, tr("system-2")),
                                    (crate::settings::PaletteSource::Custom, tr("custom")),
                                ],
                            )
                        })
                        .inner;
                    if self.config.palette_source == crate::settings::PaletteSource::Custom {
                        changed |= ui
                            .scope(|ui| {
                                ui.spacing_mut().interact_size.y =
                                    (egui::TextStyle::Button.resolve(ui.style()).size + 8.0)
                                        .max(32.0);
                                let popup_id = ui.auto_id_with("popup");
                                let response = ui
                                    .color_edit_button_srgb(&mut self.config.base_color)
                                    .on_hover_text(tr("custom-color"));
                                panel_focus_item(ui, &response, false);
                                if egui::Popup::is_id_open(ui.ctx(), popup_id) {
                                    ui.ctx().move_to_top(egui::LayerId::new(
                                        egui::Order::Foreground,
                                        popup_id,
                                    ));
                                }
                                #[cfg(test)]
                                ui.ctx().data_mut(|d| {
                                    d.insert_temp(
                                        egui::Id::unique("test-color-swatch"),
                                        response.rect,
                                    );
                                    d.insert_temp(
                                        egui::Id::unique("test-color-popup-id"),
                                        popup_id,
                                    );
                                });
                                response
                            })
                            .inner
                            .changed();
                    }
                });
                if changed {
                    self.save();
                }
            });
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, tr("text-and-scaling"));
                let mut font = self.config.font_size as f64;
                if settings_slider(ui, tr("font-size"), &mut font, 11.0..=24.0, "px", 0) {
                    self.config.font_size = font as f32;
                    self.save();
                }
                ui.label(tr("changes-the-size-of-text"));
                ui.add_space(8.0);
                let mut filename_font = self.config.grid_filename_font_size as f64;
                if settings_slider(
                    ui,
                    tr("thumbnail-filename-size"),
                    &mut filename_font,
                    11.0..=24.0,
                    "px",
                    0,
                ) {
                    self.config.grid_filename_font_size = filename_font as f32;
                    self.gallery
                        .set_filename_font_size(self.config.grid_filename_font_size);
                    self.save();
                }
                ui.label(tr(
                    "changes-filename-size-below-thumbnails-independently-of-other",
                ));
                ui.add_space(8.0);
                let mut zoom = self.config.ui_zoom as f64 * 100.0;
                if settings_slider(ui, tr("interface-scale"), &mut zoom, 65.0..=250.0, "%", 0) {
                    self.config.ui_zoom = (zoom / 100.0) as f32;
                    self.save();
                }
                ui.label(tr("scales-the-entire-interface-on-top-of-windows"));
            });
        }
        if category == 5 {
            Self::settings_card(ui, |ui| {
                use crate::settings::{StartupPanelVisibility, StartupWindowMode};
                Self::settings_card_heading(ui, tr("startup-settings"));
                ui.label(tr("startup-window-mode"));
                let mut changed = startup_choice(
                    ui,
                    "startup-window-mode",
                    &mut self.config.startup_window_mode,
                    &[
                        (StartupWindowMode::LastUsed, tr("startup-last-window-mode")),
                        (StartupWindowMode::Windowed, tr("startup-windowed")),
                        (StartupWindowMode::Fullscreen, tr("full-screen")),
                    ],
                );
                ui.add_space(
                    (crate::ui_design::group_gap(ui) - ui.spacing().item_spacing.y).max(0.0),
                );
                ui.label(tr("startup-panel-visibility"));
                changed |= startup_choice(
                    ui,
                    "startup-panel-visibility",
                    &mut self.config.startup_panel_visibility,
                    &[
                        (
                            StartupPanelVisibility::LastUsed,
                            tr("startup-last-panel-state"),
                        ),
                        (StartupPanelVisibility::Pinned, tr("startup-panels-pinned")),
                        (StartupPanelVisibility::Hidden, tr("startup-panels-hidden")),
                    ],
                );
                ui.add_space(
                    (crate::ui_design::group_gap(ui) - ui.spacing().item_spacing.y).max(0.0),
                );
                let remember_position = settings_checkbox(
                    ui,
                    &mut self.config.remember_window_position,
                    tr("startup-remember-window-position"),
                );
                if remember_position.changed() {
                    if self.config.remember_window_position {
                        self.update_window_geometry(ui.ctx());
                    } else {
                        self.config.window_maximized = true;
                        self.config.window_position = None;
                        self.config.window_inner_size = None;
                    }
                    changed = true;
                }
                settings_checkbox_description(ui, tr("startup-remember-window-layout-description"));
                #[cfg(target_os = "linux")]
                if ui.ctx().input(|i| i.viewport().outer_rect.is_none()) {
                    settings_checkbox_description(ui, tr("startup-position-unavailable"));
                }
                if changed {
                    self.save();
                }
            });
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, tr("photos-and-panels"));
                ui.label(tr("default-view-on-startup"));
                let mut initial = self.config.initial_scale_mode();
                if settings_segments(
                    ui,
                    &mut initial,
                    &[
                        (crate::settings::InitialScaleMode::ActualSize, "1:1"),
                        (crate::settings::InitialScaleMode::Canvas, tr("full-canvas")),
                        (
                            crate::settings::InitialScaleMode::BetweenPanels,
                            tr("between-panels"),
                        ),
                    ],
                ) {
                    self.config.initial_scale_mode = Some(initial);
                    self.save();
                }
                settings_checkbox_description(
                    ui,
                    tr("applies-at-startup-between-panels-makes-room-for"),
                );
                let mut changed =
                    settings_checkbox(ui, &mut self.config.glass_panels, tr("translucent-panels"))
                        .changed();
                settings_checkbox_description(
                    ui,
                    tr("makes-controls-translucent-and-blurs-the-area-under"),
                );
                changed |= settings_checkbox(
                    ui,
                    &mut self.config.auto_reveal_panels,
                    tr("reveal-panels-when-the-pointer-reaches-the-edges"),
                )
                .changed();
                let keys = shortcuts::bindings(&self.config.shortcuts, &Action::Overlay)
                    .iter()
                    .map(Binding::display)
                    .collect::<Vec<_>>()
                    .join(" / ");
                if keys.is_empty() {
                    settings_checkbox_description(
                        ui,
                        tr("no-shortcut-is-assigned-to-pin-the-panels"),
                    );
                } else {
                    settings_checkbox_description(
                        ui,
                        trf(
                            "toggles-both-panels-this-option-reveals-the-top",
                            &[("keys", (keys).to_string())],
                        ),
                    );
                }
                if !self.config.auto_reveal_panels {
                    changed |= settings_checkbox(
                        ui,
                        &mut self.config.show_controls_button,
                        tr("show-the-controls-button"),
                    )
                    .changed();
                }
                changed |= settings_checkbox(
                    ui,
                    &mut self.config.bottom_action_labels,
                    tr("show-labels-on-the-bottom-toolbar"),
                )
                .changed();
                if changed {
                    self.save();
                }
            });
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, tr("thumbnails"));
                if settings_checkbox(
                    ui,
                    &mut self.config.thumbnail_fill,
                    tr("crop-thumbnails-to-fill"),
                )
                .changed()
                {
                    self.save();
                }
                settings_checkbox_description(
                    ui,
                    tr("applies-to-the-grid-and-filmstrip-cropping-only"),
                );
            });
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, tr("repeat-browsing"));
                if settings_checkbox(
                    ui,
                    &mut self.config.folder_repeat,
                    tr("start-over-after-the-last-photo"),
                )
                .changed()
                {
                    self.update_repeat_policy();
                }
                settings_checkbox_description(
                    ui,
                    tr("browsing-returns-to-the-beginning-after-the-last"),
                );
            });
        }
        if category == 6 {
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, tr("graphics-rendering"));
                let old_renderer = self.config.renderer;
                let choices = crate::settings::RendererPreference::selectable_options();
                if !choices.is_empty() {
                    let displayed_renderer = if choices.contains(&old_renderer) {
                        old_renderer
                    } else {
                        crate::settings::RendererPreference::Auto
                    };
                    ui.label(tr("graphics-api"));
                    let renderer = crate::menu_navigation::combo(
                        ui,
                        "renderer-preference",
                        egui::ComboBox::from_id_salt("renderer-preference")
                            .width(ui.available_width())
                            .selected_text(displayed_renderer.label()),
                        |ui, menu| {
                            for &value in choices {
                                menu.item(ui.selectable_value(
                                    &mut self.config.renderer,
                                    value,
                                    value.label(),
                                ));
                            }
                        },
                    );
                    panel_focus_item(ui, &renderer.response, false);
                    if self.config.renderer != old_renderer {
                        self.save();
                    }
                    ui.label(tr("takes-effect-after-restarting-the-app"));
                    #[cfg(windows)]
                    if self.renderer_info.starts_with("Direct3D 11") {
                        ui.colored_label(
                            ui.visuals().weak_text_color(),
                            tr("directx11-panel-appearance"),
                        );
                    }
                }
                ui.label(trf(
                    "active-renderer",
                    &[("a", (self.renderer_info).to_string())],
                ));
            });
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, tr("thumbnail-cache"));
                let mut changed = settings_segments(
                    ui,
                    &mut self.config.thumbnail_cache_auto,
                    &[(true, tr("automatic")), (false, tr("custom-limit"))],
                );
                if !self.config.thumbnail_cache_auto {
                    let mut limit = self.config.thumbnail_cache_mib.clamp(32, 2048) as f64;
                    if settings_slider(ui, tr("upper-limit"), &mut limit, 32.0..=2048.0, "MiB", 0) {
                        self.config.thumbnail_cache_mib = limit.round() as u32;
                        changed = true;
                    }
                }
                if changed {
                    self.save();
                }
                ui.label(tr("automatic-uses-about-96-512-mib-depending-on"));
                let (count, used, limit, snapshot) = self.gallery.cache_stats();
                ui.label(trf("used-mib", &[("a", crate::number_format::one_decimal(used as f32 / 1048576.0)), ("b", crate::number_format::integer((limit as f64 / 1048576.0).round() as u64)), ("c", trn("thumbnail-count", count as u64))]));
                if let Some(sample) = snapshot {
                    if sample.sampled_at.elapsed() <= Duration::from_secs(10) {
                        ui.label(trf(
                            "available-ram-of-gib",
                            &[
                                (
                                    "a",
                                    format!("{:.1}", sample.available_ram as f64 / 1073741824.0),
                                ),
                                (
                                    "b",
                                    format!("{:.1}", sample.total_ram as f64 / 1073741824.0),
                                ),
                            ],
                        ));
                        if sample.gpu.is_none() {
                            ui.label(tr("gpu-budget-unavailable-a-conservative-limit-of-at"));
                        }
                    } else {
                        ui.label(tr("updating-available-memory"));
                    }
                }
            });
        }
        if category == 1 {
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, tr("animations"));
                let mut photo_settings_changed = settings_checkbox(
                    ui,
                    &mut self.config.animate_opening,
                    tr("fade-and-gently-zoom-in-when-opening-a"),
                )
                .changed();
                let mut ui_animations = !self.config.reduce_motion;
                let ui_motion =
                    settings_checkbox(ui, &mut ui_animations, tr("interface-animations"));
                let ui_motion_changed = ui_motion.changed();
                if ui_motion_changed {
                    self.config.reduce_motion = !ui_animations;
                    self.feedback = None;
                    self.delete_capture = None;
                    self.restore_feedback_path = None;
                }
                ui.label(tr("photo-transition"));
                let old = self.config.transition_style;
                let transition = crate::menu_navigation::combo(
                    ui,
                    "transition-style",
                    egui::ComboBox::from_id_salt("transition-style")
                        .width(ui.available_width())
                        .selected_text(old.label()),
                    |ui, menu| {
                        for style in TransitionStyle::ALL {
                            menu.item(ui.selectable_value(
                                &mut self.config.transition_style,
                                style,
                                style.label(),
                            ));
                        }
                    },
                );
                #[cfg(test)]
                ui.ctx().data_mut(|data| {
                    data.insert_temp(
                        egui::Id::unique("motion-controls-test"),
                        (
                            ui_motion.rect,
                            transition.response.enabled(),
                            ui.is_enabled(),
                            ui_animations,
                        ),
                    )
                });
                panel_focus_item(ui, &transition.response, false);
                photo_settings_changed |= old != self.config.transition_style;
                self.config.transition_ms = self.config.transition_ms.clamp(100, 1000);
                let mut duration = self.config.transition_ms as f64;
                if settings_slider(
                    ui,
                    tr("transition-duration"),
                    &mut duration,
                    100.0..=1000.0,
                    "ms",
                    0,
                ) {
                    self.config.transition_ms = duration.round() as u32;
                    photo_settings_changed = true;
                }
                if photo_settings_changed {
                    self.finish_transition();
                }
                if photo_settings_changed || ui_motion_changed {
                    self.save();
                }
            });
        }
        if category == 2 {
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, tr("photo-editing"));
                ui.label(tr("exif-rotation"));
                let old = self.config.exif_rotation;
                let rotation = crate::menu_navigation::combo(
                    ui,
                    "exif-rotation",
                    egui::ComboBox::from_id_salt("exif-rotation")
                        .width(ui.available_width())
                        .selected_text(old.label()),
                    |ui, menu| {
                        for mode in crate::settings::ExifRotation::ALL {
                            menu.item(ui.selectable_value(
                                &mut self.config.exif_rotation,
                                mode,
                                mode.label(),
                            ));
                        }
                    },
                );
                panel_focus_item(ui, &rotation.response, false);
                ui.label(
                    egui::RichText::new(tr("exif-rotation-description"))
                        .color(ui.visuals().weak_text_color()),
                );
                if self.config.exif_rotation != old {
                    self.save();
                }
            });
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, tr("photo-deletion"));
                let delete_checkbox = settings_checkbox(
                    ui,
                    &mut self.config.delete_permanently,
                    tr("delete-permanently-skip-the-recycle-bin"),
                );
                #[cfg(test)]
                ui.ctx().data_mut(|data| {
                    data.insert_temp(
                        egui::Id::unique("delete-permanently-checkbox"),
                        delete_checkbox.id,
                    );
                });
                if delete_checkbox.changed() {
                    self.save();
                }
                ui.add(
                    egui::Label::new(tr("deletion-removes-the-photo-without-asking-you-have"))
                        .wrap(),
                );
            });
        }
        if category == 7 {
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, tr("updates"));
                let automatic = settings_checkbox(
                    ui,
                    &mut self.config.automatic_update_checks,
                    tr("check-for-updates-automatically"),
                );
                let beta = settings_checkbox(
                    ui,
                    &mut self.config.allow_beta_updates,
                    tr("offer-beta-updates"),
                );
                #[cfg(windows)]
                let auto_install_changed = ui
                    .add_enabled_ui(self.config.automatic_update_checks, |ui| {
                        let response = settings_checkbox(
                            ui,
                            &mut self.config.automatic_updates,
                            tr("install-updates-automatically"),
                        );
                        settings_checkbox_description(
                            ui,
                            tr("install-updates-automatically-description"),
                        );
                        if self.config.automatic_updates
                            && crate::installation::update_needs_elevation()
                        {
                            settings_checkbox_description(ui, tr("update-windows-elevation"));
                        }
                        response.changed()
                    })
                    .inner;
                #[cfg(not(windows))]
                let auto_install_changed = false;
                if automatic.changed() || beta.changed() || auto_install_changed {
                    self.save();
                }
            });
            #[cfg(windows)]
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, tr("default-windows-app"));
                ui.label(tr("register-the-supported-formats-then-choose-the-default"));
                let defaults = ui.button(tr("set-as-the-default-image-viewer"));
                panel_focus_item(ui, &defaults, false);
                #[cfg(not(test))]
                if defaults.clicked() {
                    self.status = match crate::windows::register()
                        .and_then(|()| crate::windows::open_default_apps())
                    {
                        Ok(()) => tr("choose-the-default-app-in-windows-settings").into(),
                        Err(e) => e.to_string(),
                    };
                }
            });
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, tr("default-image-app"));
                ui.label(tr("set-default-image-app-description"));
                let button = ui.add_enabled(
                    !self.default_app_pending,
                    egui::Button::new(tr("set-as-the-default-image-viewer")),
                );
                panel_focus_item(ui, &button, false);
                if button.clicked() {
                    let events = self.send.clone();
                    let ctx = ui.ctx().clone();
                    self.default_app_pending = true;
                    self.default_app_result = None;
                    if std::thread::Builder::new()
                        .name("default-image-app".into())
                        .spawn(move || {
                            let _ =
                                events.send(Event::DefaultAppUpdated(crate::default_app::set()));
                            ctx.request_repaint();
                        })
                        .is_err()
                    {
                        self.default_app_pending = false;
                        self.default_app_result = Some(Err("default-image-app-failed"));
                    }
                }
                if self.default_app_pending {
                    ui.label(tr("default-image-app-updating"));
                } else if let Some(result) = self.default_app_result {
                    match result {
                        Ok(report) if report.changed == report.total => {
                            ui.label(tr("default-image-app-updated"));
                        }
                        Ok(report) if report.changed > 0 => {
                            ui.label(crate::localization::format(
                                "default-image-app-partial",
                                &[
                                    ("changed", report.changed.to_string()),
                                    ("total", report.total.to_string()),
                                ],
                            ));
                        }
                        Ok(_) => {
                            ui.label(tr("default-image-app-failed"));
                        }
                        Err(key) => {
                            ui.label(tr(key));
                        }
                    };
                }
            });
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, tr("technical-support"));
                let enabled_changed = settings_checkbox(
                    ui,
                    &mut self.config.support_logging,
                    tr("save-a-diagnostic-log"),
                )
                .changed();
                settings_checkbox_description(
                    ui,
                    tr("records-errors-and-timing-in-daily-utc-files"),
                );
                let names_changed = settings_checkbox(
                    ui,
                    &mut self.config.support_log_photo_names,
                    tr("include-photo-filenames-in-the-log"),
                )
                .changed();
                settings_checkbox_description(
                    ui,
                    tr("adds-filenames-and-extensions-to-the-log-omits"),
                );
                if enabled_changed || names_changed {
                    let _ = crate::support_log::configure(
                        self.config.support_logging,
                        self.config.support_log_photo_names,
                    );
                    self.save();
                }
                if self.config.support_logging && crate::support_log::write_failed() {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        tr("the-log-folder-is-not-writable"),
                    );
                }
                #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
                {
                    ui.add_space(
                        (crate::ui_design::group_gap(ui) - ui.spacing().item_spacing.y).max(0.0),
                    );
                    let open = ui.button(tr("open-log-folder"));
                    panel_focus_item(ui, &open, false);
                    if open.clicked() {
                        let events = self.send.clone();
                        let ctx = ui.ctx().clone();
                        if let Err(error) = std::thread::Builder::new()
                            .name("open-log-folder".into())
                            .spawn(move || {
                                if let Err(error) = crate::support_log::open_directory() {
                                    let _ =
                                        events.send(Event::LogFolderOpenFailed(error.to_string()));
                                    ctx.request_repaint();
                                }
                            })
                        {
                            let _ = self
                                .send
                                .send(Event::LogFolderOpenFailed(error.to_string()));
                            ui.ctx().request_repaint();
                        }
                    }
                }
            });
        }
        if category == SHORTCUTS_CATEGORY {
            self.shortcut_settings(ui);
        }
        if category == 3 {
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, tr("private-mode"));
                if self.config.privacy.pin_hash.is_none() || self.change_pin && self.unlocked {
                    let changing = self.config.privacy.pin_hash.is_some();
                    ui.label(if changing {
                        tr("enter-a-new-pin-at-least-4-digits")
                    } else {
                        tr("first-set-a-backup-pin-at-least-4")
                    });
                    ui.label(tr("new-pin"));
                    let pin = ui.add(crate::widgets::text_input(
                        egui::TextEdit::singleline(&mut self.pin)
                            .desired_width(ui.available_width())
                            .password(true)
                            .hint_text(tr("new-pin")),
                    ));
                    panel_focus_item(ui, &pin, true);
                    if pin.changed() {
                        self.pin_error = None;
                        self.pin_confirm_error = None;
                    }
                    privacy_field_error(ui, &pin, &self.pin_error);
                    ui.label(tr("confirm-pin"));
                    let confirmation = ui.add(crate::widgets::text_input(
                        egui::TextEdit::singleline(&mut self.pin_confirm)
                            .desired_width(ui.available_width())
                            .password(true)
                            .hint_text(tr("confirm-pin")),
                    ));
                    panel_focus_item(ui, &confirmation, true);
                    if confirmation.changed() {
                        self.pin_confirm_error = None;
                    }
                    privacy_field_error(ui, &confirmation, &self.pin_confirm_error);
                    ui.horizontal(|ui| {
                        let submit = ui.button(if changing {
                            tr("save-new-pin")
                        } else {
                            tr("set-pin")
                        });
                        panel_focus_item(ui, &submit, false);
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(egui::Id::unique("privacy-pin-submit-rect"), submit.rect)
                        });
                        if submit.clicked() {
                            self.submit_privacy_pin();
                        }
                        if changing {
                            let cancel = ui.button(tr("cancel"));
                            panel_focus_item(ui, &cancel, false);
                            #[cfg(test)]
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(
                                    egui::Id::unique("privacy-pin-cancel-rect"),
                                    cancel.rect,
                                )
                            });
                            if cancel.clicked() {
                                self.change_pin = false;
                                self.pin.clear();
                                self.pin_confirm.clear();
                                self.pin_error = None;
                                self.pin_confirm_error = None;
                            }
                        }
                    });
                } else if self.unlocked {
                    let change = ui.button(tr("change-pin"));
                    panel_focus_item(ui, &change, false);
                    if change.clicked() {
                        self.change_pin = true;
                        self.pin.clear();
                        self.pin_confirm.clear();
                    }
                    if cfg!(windows)
                        && settings_checkbox(
                            ui,
                            &mut self.config.privacy.use_windows_hello,
                            tr("try-windows-hello-before-entering-the-pin"),
                        )
                        .changed()
                    {
                        self.save();
                    }
                    if cfg!(target_os = "macos")
                        && settings_checkbox(
                            ui,
                            &mut self.config.privacy.use_touch_id,
                            tr("try-touch-id-before-entering-the-pin"),
                        )
                        .changed()
                    {
                        self.save();
                    }
                    let keys = shortcuts::bindings(&self.config.shortcuts, &Action::Lock)
                        .iter()
                        .map(Binding::display)
                        .collect::<Vec<_>>()
                        .join(" / ");
                    let lock_label = if keys.is_empty() {
                        tr("lock-now").to_owned()
                    } else {
                        trf("lock-now-2", &[("keys", (keys).to_string())])
                    };
                    let lock = ui.button(lock_label);
                    panel_focus_item(ui, &lock, false);
                    if lock.clicked() {
                        self.lock();
                    }
                } else {
                    ui.label(tr("private-mode-is-locked"));
                }
                ui.label(tr(
                    "protection-applies-within-atomimageviewer-it-does-not-encrypt",
                ));
            });
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, tr("remember-access"));
                ui.add_enabled_ui(
                    self.unlocked
                        && self.config.privacy.pin_hash.is_some()
                        && crate::privacy_session::available(),
                    |ui| {
                        let mut remember = self.config.privacy.session_minutes > 0;
                        if settings_checkbox(
                            ui,
                            &mut remember,
                            tr("stay-unlocked-between-launches"),
                        )
                        .changed()
                        {
                            self.config.privacy.session_minutes = if remember { 10 } else { 0 };
                            self.save();
                        }
                        if remember {
                            ui.add_space(ui.spacing().item_spacing.y);
                            ui.label(tr("unlock-duration-after-closing"));
                            let previous = self.config.privacy.session_minutes;
                            let selected = crate::privacy_session::DURATIONS
                                .iter()
                                .find(|(m, _)| *m == previous)
                                .map_or(tr("select-a-duration"), |(_, label)| *label);
                            let response = crate::menu_navigation::combo(
                                ui,
                                "private-session-duration",
                                egui::ComboBox::from_id_salt("private-session-duration")
                                    .selected_text(selected)
                                    .width(150.0),
                                |ui, menu| {
                                    for (minutes, label) in crate::privacy_session::DURATIONS {
                                        menu.item(ui.selectable_value(
                                            &mut self.config.privacy.session_minutes,
                                            minutes,
                                            label,
                                        ));
                                    }
                                },
                            );
                            panel_focus_item(ui, &response.response, false);
                            if previous != self.config.privacy.session_minutes {
                                self.save();
                            }
                        }
                    },
                );
                ui.add_space(ui.spacing().item_spacing.y);
                ui.label(RichText::new(tr("the-timer-starts-when-the-app-closes")).weak());
                if !self.unlocked {
                    ui.label(
                        RichText::new(tr("unlock-private-mode-to-change-this-setting")).weak(),
                    );
                }
                if let Some(error) = self.privacy_session.error() {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
            });
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, tr("protected-folders"));
                if self.config.privacy.pin_hash.is_none() {
                    ui.label(tr("set-a-pin-before-adding-protected-folders"));
                } else if self.unlocked {
                    ui.label(tr("full-folder-path"));
                    let private_path = ui
                        .horizontal(|ui| {
                            let width = (ui.available_width() - 40.0 - ui.spacing().item_spacing.x)
                                .max(1.0);
                            let height =
                                (egui::TextStyle::Button.resolve(ui.style()).size + 10.0).max(32.0);
                            let path = ui.add_sized(
                                [width, height],
                                crate::widgets::text_input(
                                    egui::TextEdit::singleline(&mut self.new_private)
                                        .hint_text(tr("full-folder-path")),
                                ),
                            );
                            panel_focus_item(ui, &path, true);
                            let browse = super::move_panel::folder_picker_button(
                                ui,
                                !self.private_picker_busy,
                            );
                            panel_focus_item(ui, &browse, false);
                            #[cfg(test)]
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(
                                    egui::Id::unique("test-private-picker-row"),
                                    (path.rect, browse.rect),
                                )
                            });
                            if browse.clicked() {
                                self.pick_private_folder();
                            }
                            path
                        })
                        .inner;
                    if private_path.changed() {
                        self.private_error = None;
                    }
                    privacy_field_error(ui, &private_path, &self.private_error);
                    let lane = crate::thumbnails::path_lane(Path::new(self.new_private.trim()));
                    let pending = self.private_validation_lanes.contains(&lane);
                    let add_private = ui.add_enabled(
                        !pending && !self.new_private.trim().is_empty(),
                        egui::Button::new(tr("add-protected-folder")),
                    );
                    panel_focus_item(ui, &add_private, false);
                    if add_private.clicked() {
                        self.validate_private_directory();
                    }
                    if pending {
                        ui.spinner();
                        ui.label(tr("verifying-folder"));
                    }
                    if !self.config.privacy.protected_folders.is_empty() {
                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(8.0);
                    }
                    let mut remove = None;
                    for (i, path) in self.config.privacy.protected_folders.iter().enumerate() {
                        ui.horizontal(|ui| {
                            let width = (ui.available_width() - 32.0 - ui.spacing().item_spacing.x)
                                .max(1.0);
                            let row = egui::Frame::new()
                                .fill(ui.visuals().widgets.inactive.weak_bg_fill)
                                .corner_radius(8)
                                .inner_margin(egui::Margin::symmetric(10, 6))
                                .show(ui, |ui| {
                                    ui.set_width((width - 20.0).max(1.0));
                                    ui.set_min_height(20.0);
                                    ui.with_layout(
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.add(
                                                egui::Label::new(display_path(path))
                                                    .truncate()
                                                    .selectable(false),
                                            )
                                            .on_hover_text(display_path(path));
                                        },
                                    );
                                });
                            let response = crate::widgets::remove_button(
                                ui,
                                tr("remove-from-protected-folders"),
                            );
                            panel_focus_item(ui, &response, false);
                            #[cfg(test)]
                            ui.ctx().data_mut(|data| {
                                data.insert_temp(
                                    egui::Id::unique(("test-private-folder-row", i)),
                                    (row.response.rect, response.rect),
                                )
                            });
                            #[cfg(not(test))]
                            let _ = row;
                            if response.clicked() {
                                remove = Some(i);
                            }
                        });
                    }
                    if let Some(i) = remove {
                        let removed = self.config.privacy.protected_folders.remove(i);
                        self.config
                            .privacy
                            .canonical_locations
                            .retain(|path| path.as_os_str() != removed.as_os_str());
                        self.sync_unlocked_privacy_policy();
                        self.save();
                    }
                } else {
                    ui.label(tr("the-protected-folder-list-is-hidden"));
                    let unlock = ui.button(tr("unlock-to-edit"));
                    panel_focus_item(ui, &unlock, false);
                    #[cfg(test)]
                    ui.ctx().data_mut(|data| {
                        data.insert_temp(
                            egui::Id::unique("test-privacy-unlock-button"),
                            unlock.rect,
                        )
                    });
                    if unlock.clicked() {
                        self.dialog = Dialog::UnlockSettings;
                    }
                }
            });
        }
    }

    fn shortcut_settings(&mut self, ui: &mut egui::Ui) {
        use super::chrome::Icon;
        fn focus_icon_button(
            ui: &mut egui::Ui,
            icon: Icon,
            label: &str,
            help: &str,
            selected: bool,
        ) -> egui::Response {
            let response = super::chrome::icon_button(ui, icon, label, help, selected);
            panel_focus_item(ui, &response, false);
            response
        }
        let search_id = egui::Id::unique("shortcut-search");
        let mut query = ui
            .ctx()
            .data(|d| d.get_temp::<String>(search_id).unwrap_or_default());
        Self::settings_card_heading(ui, tr("keyboard-shortcuts"));
        ui.label(
            RichText::new(tr("tab-and-f6-with-or-without-shift-navigate"))
                .color(ui.visuals().weak_text_color()),
        );
        ui.add_space(ui.spacing().item_spacing.y);
        ui.horizontal(|ui| {
            let search_width = (ui.available_width() - 42.0).max(20.0);
            let search = ui.add_sized(
                [search_width, 32.0],
                crate::widgets::text_input(
                    egui::TextEdit::singleline(&mut query)
                        .hint_text(tr("search-actions-or-shortcuts")),
                ),
            );
            panel_focus_item(ui, &search, true);
            let reset = focus_icon_button(
                ui,
                Icon::Reset,
                "",
                tr("reset-all-shortcuts-to-defaults"),
                false,
            );
            panel_focus_item(ui, &reset, false);
            if reset.clicked() {
                request_shortcut_reset(ui.ctx(), None);
            }
        });
        ui.ctx()
            .data_mut(|d| d.insert_temp(search_id, query.clone()));
        let mut found = false;
        for (group, actions) in SHORTCUT_GROUPS {
            let visible: Vec<_> = actions
                .iter()
                .copied()
                .filter(|action| {
                    shortcut_matches(
                        *action,
                        &shortcuts::bindings(&self.config.shortcuts, action),
                        &query,
                    )
                })
                .collect();
            if visible.is_empty() {
                continue;
            }
            found = true;
            ui.add_space(8.0);
            ui.label(
                RichText::new(tr(group))
                    .strong()
                    .color(crate::theme::accent_text(ui.ctx())),
            );
            for action in visible {
                let current = shortcuts::bindings(&self.config.shortcuts, &action);
                let mut removed = None;
                ui.horizontal_top(|ui| {
                    let label_width = (ui.available_width() * 0.40).max(65.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(label_width, 32.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_min_width(label_width);
                            ui.set_max_width(label_width);
                            ui.add(egui::Label::new(action.label()).wrap());
                        },
                    );
                    ui.vertical(|ui| {
                        let column_width = ui.available_width();
                        ui.set_width(column_width);
                        for (index, binding) in current.iter().enumerate() {
                            ui.horizontal(|ui| {
                                let name = binding.display();
                                let font = egui::TextStyle::Button.resolve(ui.style());
                                let text_width = ui
                                    .painter()
                                    .layout_no_wrap(name.clone(), font, ui.visuals().text_color())
                                    .size()
                                    .x;
                                let max_width =
                                    (column_width - 3.0 * 34.0 - 3.0 * ui.spacing().item_spacing.x)
                                        .max(20.0);
                                let button_width = (text_width
                                    + 2.0 * ui.spacing().button_padding.x)
                                    .min(max_width);
                                let response = ui.add_sized(
                                    [button_width, 32.0],
                                    egui::Button::new(RichText::new(&name).strong())
                                        .truncate()
                                        .fill(panel_card_fill(ui.ctx())),
                                );
                                panel_focus_item(ui, &response, false);
                                response.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::Button,
                                        ui.is_enabled(),
                                        trf(
                                            "change-for",
                                            &[
                                                ("name", (name).to_string()),
                                                ("a", (action.label()).to_string()),
                                            ],
                                        ),
                                    )
                                });
                                if response
                                    .on_hover_text(tr("change-keyboard-shortcut"))
                                    .clicked()
                                {
                                    ui.ctx().data_mut(|d| {
                                        d.insert_temp(
                                            shortcut_capture_id(),
                                            ShortcutCapture {
                                                action,
                                                old: Some(binding.clone()),
                                                candidate: None,
                                                error: None,
                                                armed: true,
                                            },
                                        )
                                    });
                                }
                                if focus_icon_button(
                                    ui,
                                    Icon::Trash,
                                    "",
                                    &trf(
                                        "remove-shortcut-for",
                                        &[
                                            ("name", (name).to_string()),
                                            ("a", (action.label()).to_string()),
                                        ],
                                    ),
                                    false,
                                )
                                .clicked()
                                {
                                    removed = Some(binding.clone());
                                }
                                if index + 1 == current.len() {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if focus_icon_button(
                                                ui,
                                                Icon::Reset,
                                                "",
                                                &trf(
                                                    "reset-shortcuts-to-defaults",
                                                    &[("a", (action.label()).to_string())],
                                                ),
                                                false,
                                            )
                                            .clicked()
                                            {
                                                request_shortcut_reset(ui.ctx(), Some(action));
                                            }
                                            if focus_icon_button(
                                                ui,
                                                Icon::Plus,
                                                "",
                                                &trf(
                                                    "add-shortcut-for",
                                                    &[("a", (action.label()).to_string())],
                                                ),
                                                false,
                                            )
                                            .clicked()
                                            {
                                                ui.ctx().data_mut(|d| {
                                                    d.insert_temp(
                                                        shortcut_capture_id(),
                                                        ShortcutCapture {
                                                            action,
                                                            old: None,
                                                            candidate: None,
                                                            error: None,
                                                            armed: true,
                                                        },
                                                    )
                                                });
                                            }
                                        },
                                    );
                                }
                            });
                        }
                        if current.is_empty() {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if focus_icon_button(
                                        ui,
                                        Icon::Reset,
                                        "",
                                        &trf(
                                            "reset-shortcuts-to-defaults",
                                            &[("a", (action.label()).to_string())],
                                        ),
                                        false,
                                    )
                                    .clicked()
                                    {
                                        request_shortcut_reset(ui.ctx(), Some(action));
                                    }
                                    if focus_icon_button(
                                        ui,
                                        Icon::Plus,
                                        "",
                                        &trf(
                                            "add-shortcut-for",
                                            &[("a", (action.label()).to_string())],
                                        ),
                                        false,
                                    )
                                    .clicked()
                                    {
                                        ui.ctx().data_mut(|d| {
                                            d.insert_temp(
                                                shortcut_capture_id(),
                                                ShortcutCapture {
                                                    action,
                                                    old: None,
                                                    candidate: None,
                                                    error: None,
                                                    armed: true,
                                                },
                                            )
                                        });
                                    }
                                },
                            );
                        }
                        if let Some((_, error)) = ui
                            .ctx()
                            .data(|d| d.get_temp::<(Action, String)>(shortcut_reset_error_id()))
                            .filter(|(a, _)| *a == action)
                        {
                            ui.colored_label(
                                ui.visuals().error_fg_color,
                                trf(
                                    "could-not-restore-the-default-shortcuts",
                                    &[("error", (error).to_string())],
                                ),
                            );
                        }
                        let capture = ui
                            .ctx()
                            .data(|d| d.get_temp::<ShortcutCapture>(shortcut_capture_id()));
                        if let Some(capture) = capture.filter(|c| c.action == action) {
                            let capture_frame = egui::Frame::new()
                                .fill(panel_card_fill(ui.ctx()))
                                .corner_radius(6)
                                .inner_margin(7)
                                .show(ui, |ui| {
                                    ui.set_width((column_width - 14.0).max(0.0));
                                    let status = match &capture.candidate {
                                        Some(binding) => trf(
                                            "captured",
                                            &[("a", (binding.display()).to_string())],
                                        ),
                                        None => tr("press-a-new-key-combination").to_owned(),
                                    };
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&status)
                                                .strong()
                                                .color(crate::theme::accent_text(ui.ctx())),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(status);
                                    if let Some(error) = &capture.error {
                                        ui.colored_label(ui.visuals().error_fg_color, error);
                                    }
                                    ui.horizontal_wrapped(|ui| {
                                        if ui
                                            .add_enabled(
                                                capture.candidate.is_some()
                                                    && capture.error.is_none(),
                                                egui::Button::new(tr("apply")),
                                            )
                                            .clicked()
                                            && let Some(binding) = capture.candidate.clone()
                                        {
                                            let mut updated = shortcuts::bindings(
                                                &self.config.shortcuts,
                                                &action,
                                            );
                                            if let Some(old) = capture.old.clone()
                                                && let Some(index) =
                                                    updated.iter().position(|b| *b == old)
                                            {
                                                updated.remove(index);
                                            }
                                            updated.push(binding);
                                            self.config.shortcuts.insert(action, updated);
                                            ui.ctx().data_mut(|d| {
                                                d.remove::<ShortcutCapture>(shortcut_capture_id())
                                            });
                                            self.save();
                                        }
                                        if ui
                                            .add_enabled(
                                                !capture.armed,
                                                egui::Button::new(tr("record-again")),
                                            )
                                            .clicked()
                                        {
                                            ui.ctx().data_mut(|d| {
                                                d.insert_temp(
                                                    shortcut_capture_id(),
                                                    ShortcutCapture {
                                                        action,
                                                        old: capture.old.clone(),
                                                        candidate: None,
                                                        error: None,
                                                        armed: true,
                                                    },
                                                )
                                            });
                                        }
                                        if ui.button(tr("cancel")).clicked() {
                                            ui.ctx().data_mut(|d| {
                                                d.remove::<ShortcutCapture>(shortcut_capture_id())
                                            });
                                        }
                                    });
                                });
                            #[cfg(test)]
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(
                                    egui::Id::unique("shortcut-capture-test-rect"),
                                    capture_frame.response.rect,
                                )
                            });
                            #[cfg(not(test))]
                            let _ = capture_frame;
                        }
                    });
                });
                if let Some(binding) = removed {
                    let mut updated = current.clone();
                    if let Some(index) = updated.iter().position(|b| *b == binding) {
                        updated.remove(index);
                    }
                    self.config.shortcuts.insert(action, updated);
                    ui.ctx()
                        .data_mut(|d| d.remove::<ShortcutCapture>(shortcut_capture_id()));
                    self.save();
                }
                ui.separator();
            }
        }
        if !found {
            ui.label(tr("no-action-or-shortcut-matches-the-search"));
        }
        if let Some(Some(target)) = ui
            .ctx()
            .data(|d| d.get_temp::<Option<Option<Action>>>(shortcut_reset_confirm_id()))
        {
            let mut decision = None;
            let id = egui::Id::unique("shortcut-reset-modal");
            egui::Modal::new(id)
                .area(
                    crate::widgets::centered_floating_area(ui.ctx(), id, egui::vec2(420.0, 180.0))
                        .order(egui::Order::Foreground),
                )
                .frame(crate::widgets::dialog_frame(ui.ctx()))
                .show(ui.ctx(), |ui| {
                    ui.set_width((ui.ctx().content_rect().width() - 56.0).clamp(1.0, 380.0));
                    if crate::widgets::dialog_header(ui, id, tr("reset-shortcuts-to-defaults-2"))
                        .clicked()
                    {
                        decision = Some(false);
                    }
                    match target {
                        Some(action) => {
                            ui.label(trf(
                                "reset-shortcuts-for-to-defaults",
                                &[("a", (action.label()).to_string())],
                            ));
                        }
                        None => {
                            ui.label(tr("reset-every-keyboard-shortcut-to-its-default"));
                        }
                    }
                    crate::widgets::dialog_footer(ui, |ui| {
                        let cancel = ui.button(tr("cancel"));
                        let confirm = ui.button(tr("refresh"));
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(
                                egui::Id::unique("shortcut-reset-test-buttons"),
                                (confirm.rect, cancel.rect),
                            )
                        });
                        if confirm.clicked() {
                            decision = Some(true);
                        }
                        if cancel.clicked() {
                            decision = Some(false);
                        }
                    });
                });
            if let Some(confirm) = decision {
                ui.ctx()
                    .data_mut(|d| d.remove::<Option<Option<Action>>>(shortcut_reset_confirm_id()));
                if confirm {
                    let result = if let Some(action) = target {
                        shortcuts::reset_action(&mut self.config.shortcuts, action)
                            .map_err(|e| (action, e))
                    } else {
                        self.config.shortcuts.clear();
                        Ok(())
                    };
                    match result {
                        Ok(()) => {
                            ui.ctx().data_mut(|d| {
                                d.remove::<(Action, String)>(shortcut_reset_error_id());
                                d.remove::<ShortcutCapture>(shortcut_capture_id());
                            });
                            self.save();
                        }
                        Err(error) => {
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(shortcut_reset_error_id(), error);
                            });
                        }
                    }
                }
            }
        }
    }

    fn slideshow_panel_body(&mut self, ui: &mut egui::Ui) {
        let font = egui::TextStyle::Button.resolve(ui.style());
        ui.style_mut()
            .text_styles
            .insert(egui::TextStyle::Body, font.clone());
        ui.style_mut()
            .text_styles
            .insert(egui::TextStyle::Monospace, font);
        if !self.progress_dialog_open {
            self.progress_dialog_open = true;
            self.refresh_source_progress();
        }
        let playback_card = egui::Frame::new()
            .fill(panel_card_fill(ui.ctx()))
            .stroke(egui::Stroke::new(
                1.0,
                ui.visuals().widgets.noninteractive.bg_stroke.color,
            ))
            .corner_radius(8)
            .inner_margin(crate::ui_design::card_padding(ui))
            .show(ui, |ui| {
                ui.set_width(ui.available_width().max(1.0));
                #[cfg(test)]
                ui.ctx().data_mut(|d| {
                    d.insert_temp(egui::Id::unique("slideshow-playback-inner"), ui.max_rect())
                });

                ui.heading(tr("playback"));
                if settings_checkbox(
                    ui,
                    &mut self.config.slideshow_repeat,
                    tr("repeat-slideshow"),
                )
                .changed()
                {
                    self.update_repeat_policy();
                }
                ui.add_space(ui.spacing().item_spacing.y);
                let old = self.config.slideshow_mode;
                if settings_segments(
                    ui,
                    &mut self.config.slideshow_mode,
                    &[
                        (SlideshowMode::Manual, tr("manual")),
                        (SlideshowMode::Automatic, tr("automatic")),
                    ],
                ) {
                    if old != self.config.slideshow_mode
                        && self.config.slideshow_mode == SlideshowMode::Manual
                    {
                        self.playing = false;
                        self.slideshow_at = Instant::now();
                    }
                    self.save();
                }
                ui.add_space(ui.spacing().item_spacing.y);
                ui.add_enabled_ui(
                    self.config.slideshow_mode == SlideshowMode::Automatic,
                    |ui| {
                        self.interval_control(ui);
                    },
                );
            });
        #[cfg(test)]
        ui.ctx().data_mut(|d| {
            d.insert_temp(
                egui::Id::unique("slideshow-playback-card"),
                playback_card.response.rect,
            )
        });
        #[cfg(not(test))]
        let _ = playback_card;
        ui.add_space((crate::ui_design::section_gap(ui) - ui.spacing().item_spacing.y).max(0.0));
        let live_progress = self
            .view
            .as_ref()
            .filter(|view| self.collection_active && view.catalog)
            .map_or(&[][..], |view| view.source_progress.as_slice());
        let rows: Vec<_> = self
            .config
            .slideshow_sources
            .iter()
            .map(|source| {
                // A background index lookup can finish after the next photo
                // is shown. Prefer the progress belonging to that photo.
                live_progress
                    .iter()
                    .chain(&self.source_progress)
                    .find(|row| same_folder(&source.root, &row.root))
                    .cloned()
            })
            .collect();
        let (mut position, mut count, mut remaining, mut unknown) = (0u64, 0u64, 0u64, 0usize);
        for (source, row) in self.config.slideshow_sources.iter().zip(&rows) {
            if !source.enabled || source.weight == 0 || !self.allowed(&source.root) {
                continue;
            }
            if let Some(row) = row
                && let Some(total) = row.total
            {
                position = position.saturating_add(row.position);
                count = count.saturating_add(total);
                remaining = remaining.saturating_add(row.remaining().unwrap_or(0));
            } else {
                unknown += 1;
            }
        }
        if count > 0 {
            position = position.max(1);
        }
        let summary = slideshow_position("slideshow-position", position, count, remaining);
        #[cfg(test)]
        ui.ctx().data_mut(|data| {
            data.insert_temp(egui::Id::unique("test-slideshow-summary"), summary.clone());
        });
        ui.label(RichText::new(summary).color(crate::theme::accent_text(ui.ctx())));
        if unknown > 0 {
            ui.label(
                RichText::new(trn("slideshow-source-counts-unavailable", unknown as u64))
                    .color(ui.visuals().weak_text_color()),
            );
        }
        if let Some(p) = &self.path
            && let Some(parent) = p.parent()
        {
            ui.label(trf(
                "active-folder-2",
                &[("a", (display_path(parent)).to_string())],
            ));
        }
        ui.add_space(crate::ui_design::group_gap(ui));
        ui.separator();
        ui.add_space(ui.spacing().item_spacing.y);
        let add_folder = ui.button(tr("add-folder"));
        panel_focus_item(ui, &add_folder, false);
        if add_folder.clicked() {
            self.pick(true, true);
        }
        let allowed: Vec<bool> = self
            .config
            .slideshow_sources
            .iter()
            .map(|s| self.allowed(&s.root))
            .collect();
        let total: u64 = self
            .config
            .slideshow_sources
            .iter()
            .zip(&allowed)
            .filter(|(s, allowed)| **allowed && s.enabled)
            .map(|(s, _)| s.weight as u64)
            .sum();
        if !allowed.iter().any(|a| *a) {
            ui.label(tr("add-a-folder-for-the-slideshow"));
        }
        let mut changed = false;
        let mut remove = None;
        let mut orders = Vec::new();
        let mut rescan = None;
        let mut reset = None;
        let active_root = self
            .view
            .as_ref()
            .filter(|_| self.collection_active)
            .map(|view| view.root.clone());
        for (i, source) in self.config.slideshow_sources.iter_mut().enumerate() {
            if !allowed[i] {
                continue;
            }
            panel_focus_region(ui.ctx(), i + 1);
            let current = active_root
                .as_ref()
                .is_some_and(|root| same_folder(root, &source.root));
            let ready = rows[i]
                .as_ref()
                .is_some_and(|row| row.total.is_some_and(|n| n > 0));
            let stripe_color = if !source.enabled {
                egui::Color32::from_rgb(199, 85, 85)
            } else if !ready {
                egui::Color32::from_rgb(106, 128, 117)
            } else {
                egui::Color32::from_rgb(65, 176, 118)
            };
            let border = if current {
                GOLD
            } else {
                ui.visuals().widgets.noninteractive.bg_stroke.color
            };
            let card = egui::Frame::new()
                .fill(panel_card_fill(ui.ctx()))
                .stroke(egui::Stroke::new(1.0, border))
                .corner_radius(8)
                .inner_margin(crate::ui_design::card_padding(ui))
                .show(ui, |ui| {
                    ui.set_width((ui.available_width() - 1.0).max(1.0));
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(
                            egui::Id::unique(("slideshow-source-inner", i)),
                            ui.max_rect(),
                        )
                    });

                    ui.horizontal(|ui| {
                        let header_height = source_header_height(ui);
                        ui.spacing_mut().interact_size.y = header_height;
                        let enabled = ui
                            .scope(|ui| {
                                let contrast = ui.visuals().text_color();
                                ui.visuals_mut().widgets.inactive.bg_stroke =
                                    egui::Stroke::new(1.5, contrast);
                                ui.visuals_mut().selection.bg_fill = crate::theme::accent(ui.ctx());
                                crate::widgets::checkbox_sized(
                                    ui,
                                    &mut source.enabled,
                                    "",
                                    [26.0, header_height],
                                )
                            })
                            .inner
                            .on_hover_text(tr("enable-or-disable-source"));
                        panel_focus_item(ui, &enabled, false);
                        changed |= enabled.changed();
                        let full_path = display_path(&source.root);
                        let title_width =
                            (ui.available_width() - 32.0 - ui.spacing().item_spacing.x).max(1.0);
                        source_title(ui, &full_path, title_width, header_height);
                        let menu_response = ui.add(
                            egui::Button::new("")
                                .min_size(egui::vec2(32.0, header_height))
                                .wrap_mode(egui::TextWrapMode::Extend),
                        );
                        #[cfg(test)]
                        ui.ctx().data_mut(|data| {
                            data.insert_temp(
                                egui::Id::unique(("test-source-menu", i)),
                                menu_response.id,
                            )
                        });
                        crate::menu_navigation::popup(&menu_response, None, |ui, menu| {
                            if source.order == SlideshowOrder::Random
                                && menu.item(ui.button(tr("reshuffle"))).clicked()
                            {
                                orders.push((source.clone(), true));
                                ui.close();
                            }
                            if menu
                                .item(ui.button(tr("from-the-beginning")))
                                .on_hover_text(tr("resets-this-folder-s-saved-position-and-keeps"))
                                .clicked()
                            {
                                reset = Some(source.root.clone());
                                ui.close();
                            }
                            if menu
                                .item(ui.button(tr("rescan-folder")))
                                .on_hover_text(tr(
                                    "pause-the-current-slideshow-and-open-this-folder",
                                ))
                                .clicked()
                            {
                                rescan = Some(source.root.clone());
                                ui.close();
                            }
                            if menu.item(ui.button(tr("remove"))).clicked() {
                                remove = Some(i);
                                ui.close();
                            }
                        });
                        panel_focus_item(ui, &menu_response, false);
                        for offset in [-5.0, 0.0, 5.0] {
                            ui.painter().circle_filled(
                                menu_response.rect.center() + egui::vec2(0.0, offset),
                                1.5,
                                ui.visuals().text_color(),
                            );
                        }
                    });
                    let shuffling = self
                        .pending_shuffles
                        .iter()
                        .any(|(root, _)| same_folder(root, &source.root));
                    let preparing = self
                        .pending_source_indexes
                        .iter()
                        .any(|pending| same_folder(&pending.root, &source.root));
                    let status = if shuffling {
                        tr("shuffling").to_owned()
                    } else if preparing {
                        tr("preparing-index").to_owned()
                    } else {
                        match rows[i].as_ref() {
                            Some(row) if row.total.is_some() => slideshow_position(
                                "slideshow-index-position",
                                row.display_position(),
                                row.total.unwrap(),
                                row.remaining().unwrap_or(0),
                            ),
                            Some(_) => tr("the-index-is-not-ready-or-is-unavailable").into(),
                            None => tr("counting-photos").into(),
                        }
                    };
                    ui.add(egui::Label::new(status).truncate());
                    let fraction = rows[i]
                        .as_ref()
                        .and_then(|row| {
                            row.total.map(|count| {
                                if count == 0 {
                                    0.0
                                } else {
                                    row.position as f32 / count as f32
                                }
                            })
                        })
                        .unwrap_or(0.0);
                    ui.add(
                        egui::ProgressBar::new(fraction)
                            .desired_width(ui.available_width())
                            .desired_height(5.0),
                    );
                    let scale = (egui::TextStyle::Button.resolve(ui.style()).size / 14.0).max(1.0);
                    let row_height = (32.0 * scale).max(32.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.allocate_ui_with_layout(
                            egui::vec2(170.0 * scale, row_height),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.label(tr("weight"));
                                let weight = ui
                                    .add(egui::DragValue::new(&mut source.weight).range(0..=1000));
                                panel_focus_item(ui, &weight, true);
                                changed |= weight.changed();
                                let percent = if source.enabled && total > 0 {
                                    100.0 * source.weight as f64 / total as f64
                                } else {
                                    0.0
                                };
                                ui.label(format!(
                                    "{} %",
                                    crate::number_format::decimal(percent, 1)
                                ));
                            },
                        );
                        ui.allocate_ui_with_layout(
                            egui::vec2(270.0 * scale, row_height),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                let previous = (source.order, source.descending);
                                ui.spacing_mut().interact_size.y = 32.0;
                                ui.label(tr("sort-by-3"));
                                let order = crate::menu_navigation::combo(
                                    ui,
                                    ("source_order", i),
                                    egui::ComboBox::from_id_salt(("source_order", i))
                                        .selected_text(source.order.label()),
                                    |ui, menu| {
                                        for order in SlideshowOrder::ALL {
                                            menu.item(ui.selectable_value(
                                                &mut source.order,
                                                order,
                                                order.label(),
                                            ));
                                        }
                                    },
                                );
                                panel_focus_item(ui, &order.response, false);
                                let can_descend = !matches!(
                                    source.order,
                                    SlideshowOrder::Stored
                                        | SlideshowOrder::Random
                                        | SlideshowOrder::Favorites
                                );
                                if previous.0 != source.order && !can_descend {
                                    source.descending = false;
                                }
                                let direction = ui
                                    .add_enabled_ui(can_descend, |ui| {
                                        source_direction_button(ui, source.descending)
                                    })
                                    .inner;
                                panel_focus_item(ui, &direction, false);
                                if direction.clicked() {
                                    source.descending = !source.descending;
                                }
                                if previous != (source.order, source.descending) {
                                    orders.push((source.clone(), false));
                                }
                            },
                        );
                    });
                });
            // Follow the rounded left edge without painting outside the card.
            let rect = card.response.rect;
            #[cfg(test)]
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::unique(("slideshow-source-card", i)), rect));
            let x = rect.left();
            let y = rect.top();
            let bottom = rect.bottom();
            ui.painter().add(egui::Shape::convex_polygon(
                vec![
                    egui::pos2(x + 8.0, y),
                    egui::pos2(x + 5.0, y + 1.0),
                    egui::pos2(x + 2.0, y + 3.0),
                    egui::pos2(x, y + 8.0),
                    egui::pos2(x, bottom - 8.0),
                    egui::pos2(x + 2.0, bottom - 3.0),
                    egui::pos2(x + 5.0, bottom - 1.0),
                    egui::pos2(x + 8.0, bottom),
                    egui::pos2(x + 8.0, y),
                ],
                stripe_color,
                egui::Stroke::NONE,
            ));
            ui.add_space((crate::ui_design::group_gap(ui) - ui.spacing().item_spacing.y).max(0.0));
        }
        if let Some(i) = remove {
            let root = self.config.slideshow_sources.remove(i).root;
            self.config
                .slideshow_roots
                .retain(|p| !same_folder(p, &root));
            changed = true;
        }
        if changed || !orders.is_empty() {
            self.save();
        }
        if changed {
            self.update_mix();
        }
        let refresh_gallery = changed || !orders.is_empty();
        for (source, reshuffle) in orders {
            self.source_order(source, reshuffle);
        }
        if refresh_gallery
            && self.gallery.expanded
            && self.ui_collection == crate::gallery::Context::Slideshow
        {
            self.gallery_reset(crate::gallery::Context::Slideshow);
        }
        if let Some(root) = reset {
            self.reset_source_position(root);
        }
        if let Some(root) = rescan {
            self.open_catalog(root, true);
            self.dialog = Dialog::None;
        }
        if total == 0 {
            ui.label(tr("enable-at-least-one-folder-and-set-a"));
        }
        panel_focus_region(ui.ctx(), 0);
        let include_exif = crate::widgets::checkbox(
            ui,
            &mut self.include_exif,
            tr("new-scan-read-the-exif-date-taken-slower"),
        );
        panel_focus_item(ui, &include_exif, false);
        if self.library.slideshow_scan_running() {
            let cancel_scan = ui.button(tr("cancel-the-current-scan"));
            #[cfg(test)]
            ui.ctx().data_mut(|data| {
                data.insert_temp(
                    egui::Id::unique("test-slideshow-cancel-scan"),
                    cancel_scan.rect,
                );
            });
            panel_focus_item(ui, &cancel_scan, false);
            if cancel_scan.clicked() {
                self.library.cancel_slideshow_scan();
                ui.ctx().request_repaint();
            }
        }
    }
}

fn slideshow_position(id: &'static str, position: u64, total: u64, remaining: u64) -> String {
    trf(
        id,
        &[
            ("position", crate::number_format::integer(position)),
            ("total", crate::number_format::integer(total)),
            ("remaining", trn("remaining-photos", remaining)),
        ],
    )
}

fn navigation_button(ui: &mut egui::Ui, selected: bool, title: &str) -> egui::Response {
    let text_color = if selected {
        crate::theme::on_accent(ui.ctx())
    } else {
        ui.visuals().text_color()
    };
    let galley = ui.painter().layout(
        title.to_owned(),
        egui::TextStyle::Button.resolve(ui.style()),
        text_color,
        (ui.available_width() - 24.0).max(1.0),
    );
    let response = ui.add_sized(
        [ui.available_width(), (galley.size().y + 12.0).max(34.0)],
        egui::Button::selectable(selected, ""),
    );
    panel_focus_item(ui, &response, false);
    ui.painter().galley(
        egui::pos2(
            response.rect.left() + 12.0,
            response.rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        text_color,
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, title)
    });
    response
}

pub(super) fn panel_surface(ctx: &egui::Context) -> egui::Color32 {
    let color = crate::theme::surface(ctx);
    egui::Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 225)
}

fn panel_card_fill(ctx: &egui::Context) -> egui::Color32 {
    let color = crate::theme::card(ctx);
    egui::Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 220)
}

// Allocate exactly one header row and paint independently of parent alignment.
fn source_header_height(ui: &egui::Ui) -> f32 {
    (egui::TextStyle::Button.resolve(ui.style()).size + 6.0).max(26.0)
}

fn source_title(ui: &mut egui::Ui, full_path: &str, width: f32, height: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let font = egui::TextStyle::Button.resolve(ui.style());
    let name = middle_ellipsize_path(ui, full_path, width, &font);
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &name,
        0.0,
        egui::TextFormat {
            font_id: egui::TextStyle::Button.resolve(ui.style()),
            color: ui.visuals().text_color(),
            ..Default::default()
        },
    );
    job.wrap.max_width = rect.width();
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    let position = egui::pos2(rect.left(), rect.center().y - galley.mesh_bounds.center().y);
    ui.painter()
        .with_clip_rect(rect)
        .galley(position, galley, ui.visuals().text_color());
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, ui.is_enabled(), full_path));
    response.on_hover_text(full_path)
}

fn panel_footer(ui: &mut egui::Ui, status: &str, settings: bool, playing: bool) -> bool {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let height = (ui
        .painter()
        .layout_no_wrap(tr("done").to_owned(), font, ui.visuals().text_color())
        .size()
        .y
        + 2.0 * ui.spacing().button_padding.y
        + 4.0)
        .max(36.0);
    let mut clicked = false;
    let mut button_rect = egui::Rect::NOTHING;
    let mut status_rect = None;
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), height),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            ui.set_min_height(height);
            let response = if settings {
                ui.button(tr("close"))
            } else {
                slideshow_play_button(ui, playing)
            };
            panel_focus_item(ui, &response, false);
            clicked = response.clicked();
            button_rect = response.rect;
            let message = if !status.is_empty() {
                status
            } else if settings {
                tr("changes-are-saved-automatically")
            } else {
                ""
            };
            if !message.is_empty() {
                ui.add_space(ui.spacing().item_spacing.y);
                let width = ui.available_width().max(0.0);
                let text_height = ui.text_style_height(&egui::TextStyle::Body);
                let rect = egui::Rect::from_min_size(
                    egui::pos2(
                        ui.available_rect_before_wrap().left(),
                        button_rect.center().y - text_height / 2.0,
                    ),
                    egui::vec2(width, text_height),
                );
                let mut status_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(rect)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                let response =
                    status_ui.add(egui::Label::new(RichText::new(message).weak()).truncate());
                status_rect = Some(response.rect);
            }
        },
    );
    #[cfg(test)]
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            egui::Id::unique("panel-footer-test-rects"),
            (status_rect, button_rect),
        )
    });
    #[cfg(not(test))]
    let _ = (status_rect, button_rect);
    clicked
}

fn slideshow_play_button(ui: &mut egui::Ui, playing: bool) -> egui::Response {
    let label = tr(if playing { "pause" } else { "start-slideshow" });
    let color = crate::theme::on_accent(ui.ctx());
    let icon = egui::Atom::paint(egui::vec2(11.0, 14.0), move |ui, args| {
        let painter = ui.painter();
        if playing {
            for x in [args.rect.left(), args.rect.right() - 3.0] {
                painter.rect_filled(
                    egui::Rect::from_center_size(
                        egui::pos2(x + 1.5, args.rect.center().y),
                        egui::vec2(3.0, 12.0),
                    ),
                    1.0,
                    color,
                );
            }
        } else {
            painter.add(egui::Shape::convex_polygon(
                vec![
                    args.rect.left_top(),
                    args.rect.right_center(),
                    args.rect.left_bottom(),
                ],
                color,
                egui::Stroke::NONE,
            ));
        }
    });
    let button = egui::Button::new((icon, RichText::new(label).strong().color(color)))
        .gap(ui.spacing().item_spacing.x)
        .min_size(egui::vec2(128.0, 36.0))
        .fill(crate::theme::accent(ui.ctx()));
    let response = ui.add(button);
    if playing {
        response
    } else {
        response.on_hover_text(tr("play-selected-sources"))
    }
}

fn source_direction_button(ui: &mut egui::Ui, descending: bool) -> egui::Response {
    crate::widgets::sort_direction_button(ui, descending, 32.0)
}

#[cfg(test)]
mod panel_geometry_tests {
    use super::*;

    fn assert_horizontal_button_gaps(rects: &[egui::Rect], minimum: f32) {
        for pair in rects.windows(2) {
            let gap = pair[1].left() - pair[0].right();
            assert!(
                gap >= minimum - 0.1,
                "button gap {gap}, rectangles {pair:?}"
            );
        }
    }

    #[test]
    fn rename_panel_focuses_name_and_keeps_invalid_input_local() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("photo.jpg");
        std::fs::write(&path, b"original").unwrap();
        let identity = crate::crop::source_identity(&path).unwrap();
        let ctx = egui::Context::default();
        let config = Settings::default();
        let policy = Arc::new(RwLock::new(privacy::snapshot(&config.privacy, true)));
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
        app.photo = Some(Arc::new(media::Photo {
            pixels: Arc::new(egui::ColorImage::filled([1, 1], Color32::WHITE)),
            reduced_preview: false,
            original: [1, 1],
            source_original: [1, 1],
            source_orientation: 1,
            crop_supported: true,
            rotate_supported: true,
            source_identity: identity.clone(),
            applied_crop: None,
            sidecar_warning: None,
            sidecar_present: false,
            editor_edit: None,
            metadata: Default::default(),
            elapsed_ms: 0.0,
        }));
        app.path = Some(path.clone());
        app.displayed_path = Some(path.clone());
        app.open_rename_for_target(path.clone(), identity, MoveOrigin::Detail);
        assert_eq!(app.rename, "photo.jpg");
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let frame = |app: &mut Viewer, events| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events,
                    ..Default::default()
                },
                |ui| app.rename_panel(ui.ctx()),
            );
            out.textures_delta.clear();
        };
        frame(&mut app, vec![]);
        frame(&mut app, vec![]);
        assert_eq!(
            ctx.memory(|m| m.focused()),
            Some(egui::Id::unique("rename-panel").with("input"))
        );
        app.rename = "bad/name.jpg".into();
        frame(
            &mut app,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let session = app.rename_session.as_ref().unwrap();
        let error = ctx.data(|d| {
            d.get_temp::<String>(egui::Id::unique("rename-panel").with(("error", session.id)))
        });
        assert!(error.is_some());
        assert!(app.dialog == Dialog::Rename);
        assert_eq!(std::fs::read(path).unwrap(), b"original");
    }

    #[test]
    fn settings_privacy_action_buttons_keep_normal_spacing() {
        for dpi in [1.0, 2.0] {
            for font in [14.0, 24.0] {
                let temp = tempfile::tempdir().unwrap();
                let ctx = egui::Context::default();
                ctx.set_pixels_per_point(dpi);
                ctx.global_style_mut(|style| {
                    style
                        .text_styles
                        .insert(egui::TextStyle::Body, egui::FontId::proportional(font));
                });
                let config = Settings::default();
                let policy = Arc::new(RwLock::new(privacy::snapshot(&config.privacy, true)));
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
                app.config.privacy.pin_hash = Some("fixture".into());
                app.unlocked = true;
                app.change_pin = true;
                app.dialog = Dialog::Settings;
                ctx.data_mut(|d| d.insert_temp(egui::Id::unique("settings-category"), 3usize));
                let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 900.0));
                for _ in 0..2 {
                    let mut out = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(bounds),
                            ..Default::default()
                        },
                        |ui| {
                            app.side_panel(ui.ctx());
                        },
                    );
                    out.textures_delta.clear();
                }
                let rects = ctx.data(|d| {
                    [
                        d.get_temp::<egui::Rect>(egui::Id::unique("privacy-pin-submit-rect"))
                            .unwrap(),
                        d.get_temp::<egui::Rect>(egui::Id::unique("privacy-pin-cancel-rect"))
                            .unwrap(),
                    ]
                });
                assert_horizontal_button_gaps(&rects, 8.0);
                let (path, picker) = ctx.data(|d| {
                    d.get_temp::<(egui::Rect, egui::Rect)>(egui::Id::unique(
                        "test-private-picker-row",
                    ))
                    .unwrap()
                });
                assert!(
                    (path.center().y - picker.center().y).abs() <= 1.0,
                    "path={path:?} picker={picker:?}"
                );
                assert_horizontal_button_gaps(&[path, picker], 8.0);
            }
        }
    }

    #[test]
    fn photo_transition_controls_remain_enabled_when_ui_animations_are_off() {
        let temp = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let config = Settings {
            reduce_motion: true,
            ..Settings::default()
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
        let mut output = ctx.run_ui(Default::default(), |ui| app.settings_panel_body(ui, 1));
        output.textures_delta.clear();
        let (checkbox, combo_enabled, slider_enabled, checked) = ctx
            .data(|data| {
                data.get_temp::<(egui::Rect, bool, bool, bool)>(egui::Id::unique(
                    "motion-controls-test",
                ))
            })
            .unwrap();
        assert!(combo_enabled && slider_enabled);
        assert!(app.config.reduce_motion);
        assert!(!checked);
        for pressed in [true, false] {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events: vec![
                        egui::Event::PointerMoved(checkbox.center()),
                        egui::Event::PointerButton {
                            pos: checkbox.center(),
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| app.settings_panel_body(ui, 1),
            );
            output.textures_delta.clear();
        }
        assert!(
            !app.config.reduce_motion,
            "positive checkbox enables UI animations"
        );
        app.settings_writer.flush();
        let stored: Settings =
            serde_json::from_slice(&std::fs::read(temp.path().join("settings.json")).unwrap())
                .unwrap();
        assert!(!stored.reduce_motion);
    }

    #[test]
    fn slideshow_panel_prefers_live_position_over_an_older_index_read() {
        let temp = tempfile::tempdir().unwrap();
        let roots: Vec<_> = (0..2).map(|i| temp.path().join(i.to_string())).collect();
        let ctx = egui::Context::default();
        let config = Settings {
            slideshow_sources: roots
                .iter()
                .map(|root| SlideshowSource {
                    root: root.clone(),
                    ..Default::default()
                })
                .collect(),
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
        let row = |index: usize, total, position| {
            crate::slideshow::SourceProgress::new(roots[index].clone(), Some(total), Some(position))
        };
        app.collection_active = true;
        app.progress_dialog_open = true;
        app.source_progress = vec![row(0, 1000, 0), row(1, 2000, 2)];
        app.view = Some(crate::library::View {
            root: roots[0].clone(),
            total: 1000,
            collection_total: Some(3000),
            position: 399,
            path: None,
            next: vec![],
            catalog: true,
            mixed: true,
            backward_end: false,
            forward_end: false,
            playback_warning: None,
            source_progress: vec![row(0, 1000, 399), row(1, 2000, 199)],
        });
        let render = |app: &mut Viewer| {
            let mut output = ctx.run_ui(Default::default(), |ui| app.slideshow_panel_body(ui));
            output.textures_delta.clear();
            ctx.data(|d| d.get_temp::<String>(egui::Id::unique("test-slideshow-summary")))
                .unwrap()
        };
        assert_eq!(
            render(&mut app),
            slideshow_position("slideshow-position", 600, 3000, 2400)
        );
        app.view.as_mut().unwrap().source_progress[1] = row(1, 2000, 200);
        assert_eq!(
            render(&mut app),
            slideshow_position("slideshow-position", 601, 3000, 2399)
        );
    }

    #[test]
    fn slideshow_cancel_is_shown_only_during_a_cancellable_catalog_scan() {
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
        let marker = egui::Id::unique("test-slideshow-cancel-scan");
        let frame = |app: &mut Viewer, events| {
            ctx.data_mut(|d| d.remove::<egui::Rect>(marker));
            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(850.0, 1000.0));
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events,
                    ..Default::default()
                },
                |ui| app.slideshow_panel_body(ui),
            );
            output.textures_delta.clear();
            ctx.data(|d| d.get_temp::<egui::Rect>(marker))
        };
        let active = app.library.scanning_slideshow.clone();
        let cancel = app.library.cancel.clone();
        assert!(frame(&mut app, vec![]).is_none());
        app.library
            .reading_folder_exif
            .store(true, Ordering::Release);
        assert!(
            frame(&mut app, vec![]).is_none(),
            "ordinary folder scans are unrelated"
        );

        active.store(true, Ordering::Release);
        assert!(frame(&mut app, vec![]).is_some());
        active.store(false, Ordering::Release);
        assert!(frame(&mut app, vec![]).is_none());

        active.store(true, Ordering::Release);
        let point = frame(&mut app, vec![]).unwrap().center();
        for pressed in [true, false] {
            frame(
                &mut app,
                vec![
                    egui::Event::PointerMoved(point),
                    egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert!(cancel.load(Ordering::Acquire));
        assert!(
            frame(&mut app, vec![]).is_none(),
            "cancel hides the button immediately"
        );
        active.store(false, Ordering::Release);
    }

    #[test]
    fn slideshow_source_menu_keyboard_navigation_does_not_activate_on_focus() {
        fn frame(app: &mut Viewer, ctx: &egui::Context, key: Option<egui::Key>) {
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
                        egui::vec2(1200.0, 1000.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    app.keyboard(ui.ctx());
                    app.side_panel(ui.ctx());
                },
            );
            output.textures_delta.clear();
        }
        let temp = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let config = Settings {
            slideshow_sources: vec![SlideshowSource {
                root: temp.path().join("source"),
                ..Default::default()
            }],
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
        app.dialog = Dialog::Slideshow;
        frame(&mut app, &ctx, None);
        frame(&mut app, &ctx, None);
        let anchor = ctx
            .data(|d| d.get_temp::<egui::Id>(egui::Id::unique(("test-source-menu", 0usize))))
            .unwrap();
        ctx.memory_mut(|m| m.request_focus(anchor));
        frame(&mut app, &ctx, None);
        frame(&mut app, &ctx, Some(egui::Key::Enter));
        frame(&mut app, &ctx, None);
        let first = ctx.memory(|m| m.focused()).unwrap();
        assert_ne!(first, anchor);
        frame(&mut app, &ctx, Some(egui::Key::ArrowDown));
        assert_ne!(ctx.memory(|m| m.focused()), Some(first));
        frame(&mut app, &ctx, Some(egui::Key::ArrowUp));
        assert_eq!(ctx.memory(|m| m.focused()), Some(first));
        assert_eq!(app.config.slideshow_sources.len(), 1);
        frame(&mut app, &ctx, Some(egui::Key::Escape));
        frame(&mut app, &ctx, None);
        assert_eq!(ctx.memory(|m| m.focused()), Some(anchor));
        assert!(app.dialog == Dialog::Slideshow);
        for key in [egui::Key::ArrowLeft, egui::Key::ArrowRight] {
            ctx.memory_mut(|m| m.request_focus(anchor));
            frame(&mut app, &ctx, None);
            frame(&mut app, &ctx, Some(egui::Key::Enter));
            frame(&mut app, &ctx, None);
            frame(&mut app, &ctx, Some(key));
            frame(&mut app, &ctx, None);
            assert!(!egui::Popup::is_any_open(&ctx));
            assert!(app.dialog == Dialog::Slideshow && !app.playing);
            assert_eq!(app.config.slideshow_sources.len(), 1);
        }
        ctx.memory_mut(|m| m.request_focus(anchor));
        frame(&mut app, &ctx, None);
        // Name order exposes Reset, Rescan, Remove. Only explicit confirmation removes.
        frame(&mut app, &ctx, Some(egui::Key::Space));
        frame(&mut app, &ctx, None);
        assert!(egui::Popup::is_any_open(&ctx) && !app.playing);
        frame(&mut app, &ctx, Some(egui::Key::ArrowDown));
        frame(&mut app, &ctx, Some(egui::Key::ArrowDown));
        assert_eq!(app.config.slideshow_sources.len(), 1);
        frame(&mut app, &ctx, Some(egui::Key::Enter));
        assert!(app.config.slideshow_sources.is_empty());
        assert!(app.dialog == Dialog::Slideshow);
    }

    #[test]
    fn panel_regions_route_real_keys_and_preserve_editing_arrows() {
        for dialog in [Dialog::Settings, Dialog::Slideshow] {
            let temp = tempfile::tempdir().unwrap();
            let ctx = egui::Context::default();
            let sources = (0..2)
                .map(|index| SlideshowSource {
                    root: temp.path().join(format!("source-{index}")),
                    ..Default::default()
                })
                .collect();
            let config = Settings {
                fullscreen: false,
                slideshow_sources: sources,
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
            app.dialog = dialog;
            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 900.0));
            let mut run = |event: Option<egui::Event>| {
                let mut handled = false;
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        events: event.into_iter().collect(),
                        ..Default::default()
                    },
                    |ui| {
                        handled |= route_panel_keys(ui.ctx(), app.dialog);
                        app.side_panel(ui.ctx());
                        ui.ctx().data_mut(|data| {
                            data.insert_temp(
                                egui::Id::unique("test-panel-tab-no-action"),
                                (app.dialog == dialog, app.playing),
                            )
                        });
                    },
                );
                output.textures_delta.clear();
                app.settings_writer.flush();
                handled
            };
            run(None);
            // The first Area pass measures its contents; collect focusable
            // responses after egui has committed the panel layout.
            run(None);
            let all: PanelFocusGroups = ctx.data(|data| data.get_temp(panel_focus_id()).unwrap());
            let groups: Vec<_> = all
                .groups
                .into_iter()
                .filter(|group| !group.is_empty())
                .collect();
            assert_eq!(groups.len(), if dialog == Dialog::Settings { 3 } else { 5 });
            ctx.memory_mut(|memory| memory.request_focus(groups[0][0].id));
            run(None);
            let key = |key, shift| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers {
                    shift,
                    ..Default::default()
                },
            };
            assert!(run(Some(key(egui::Key::F6, false))));
            assert_eq!(ctx.memory(|memory| memory.focused()), Some(groups[1][0].id));
            assert!(run(Some(key(egui::Key::F6, true))));
            assert_eq!(ctx.memory(|memory| memory.focused()), Some(groups[0][0].id));
            let pane_first = if dialog == Dialog::Settings {
                vec![groups[0][0].id, groups[1][0].id, groups[2][0].id]
            } else {
                vec![
                    groups[0][0].id,
                    groups[1][0].id,
                    groups[groups.len() - 2][0].id,
                ]
            };
            for step in 1..=pane_first.len() {
                assert!(run(Some(key(egui::Key::F6, false))));
                assert_eq!(
                    ctx.memory(|memory| memory.focused()),
                    Some(pane_first[step % pane_first.len()])
                );
            }
            let (still_open, playing): (bool, bool) = ctx.data(|data| {
                data.get_temp(egui::Id::unique("test-panel-tab-no-action"))
                    .unwrap()
            });
            assert!(still_open && !playing, "F6 must not activate Close or Play");
            if dialog == Dialog::Settings {
                let form = &groups[1];
                let segment_group = form
                    .iter()
                    .find_map(|item| item.tab_group)
                    .expect("segmented control");
                let last_segment = form
                    .iter()
                    .rposition(|item| item.tab_group == Some(segment_group))
                    .unwrap();
                let next_item = form
                    .iter()
                    .skip(last_segment + 1)
                    .find(|item| item.tab_group != Some(segment_group))
                    .expect("control after segment");
                let next_control = next_item
                    .tab_group
                    .and_then(|group| {
                        form.iter()
                            .find(|item| item.tab_group == Some(group) && item.tab_preferred)
                    })
                    .unwrap_or(next_item)
                    .id;
                let segment = form
                    .iter()
                    .find(|item| item.tab_group == Some(segment_group) && item.tab_preferred)
                    .unwrap()
                    .id;
                ctx.memory_mut(|memory| memory.request_focus(segment));
                run(None);
                assert!(run(Some(key(egui::Key::Tab, false))));
                assert_eq!(
                    ctx.memory(|memory| memory.focused()),
                    Some(next_control),
                    "segment={segment:?} group={segment_group:?} entries={:?}",
                    form.iter()
                        .map(|x| (x.id, x.tab_group, x.tab_preferred))
                        .collect::<Vec<_>>()
                );
                assert!(run(Some(key(egui::Key::Tab, true))));
                assert_eq!(ctx.memory(|memory| memory.focused()), Some(segment));
                ctx.memory_mut(|memory| memory.request_focus(groups[2][0].id));
                run(None);
                assert!(run(Some(key(egui::Key::F6, true))));
                assert_eq!(ctx.memory(|memory| memory.focused()), Some(segment));
                ctx.memory_mut(|memory| memory.request_focus(groups[1][0].id));
                run(None);
                assert!(run(Some(key(egui::Key::ArrowLeft, false))));
                assert_eq!(ctx.memory(|memory| memory.focused()), Some(groups[0][0].id));
                let slider = groups[1]
                    .iter()
                    .find(|item| item.edits_arrows)
                    .expect("settings slider")
                    .id;
                ctx.memory_mut(|memory| memory.request_focus(slider));
                run(None);
                assert!(
                    !run(Some(key(egui::Key::ArrowRight, false))),
                    "slider retains its arrow"
                );
                assert!(run(Some(key(egui::Key::ArrowDown, false))));
                assert_ne!(ctx.memory(|memory| memory.focused()), Some(slider));
                ctx.memory_mut(|memory| memory.request_focus(groups[0][2].id));
                run(None);
                run(Some(key(egui::Key::Enter, false)));
                assert_eq!(
                    ctx.data(|data| data.get_temp::<usize>(egui::Id::unique("settings-category"))),
                    Some(1)
                );
                ctx.memory_mut(|memory| memory.request_focus(groups[0][4].id));
                run(None);
                run(Some(key(egui::Key::Space, false)));
                assert_eq!(
                    ctx.data(|data| data.get_temp::<usize>(egui::Id::unique("settings-category"))),
                    Some(2)
                );
                run(None);
                let files: PanelFocusGroups =
                    ctx.data(|data| data.get_temp(panel_focus_id()).unwrap());
                let checkbox = ctx.data(|data| {
                    data.get_temp::<egui::Id>(egui::Id::unique("delete-permanently-checkbox"))
                        .expect("deletion checkbox response")
                });
                assert!(files.groups[1].iter().any(|item| item.id == checkbox));
                ctx.memory_mut(|memory| memory.request_focus(checkbox));
                run(None);
                run(Some(key(egui::Key::Space, false)));
                let saved: Settings = serde_json::from_slice(
                    &std::fs::read(temp.path().join("settings.json")).unwrap(),
                )
                .unwrap();
                assert!(
                    saved.delete_permanently,
                    "space should activate the focused checkbox"
                );
                ctx.data_mut(|data| {
                    data.insert_temp(egui::Id::unique("settings-category"), 3usize)
                });
                run(None);
                let privacy: PanelFocusGroups =
                    ctx.data(|data| data.get_temp(panel_focus_id()).unwrap());
                let pin = privacy.groups[1][0].id;
                ctx.memory_mut(|memory| memory.request_focus(pin));
                run(None);
                assert!(ctx.text_edit_focused());
                assert!(
                    !run(Some(key(egui::Key::ArrowLeft, false))),
                    "PIN editor retains caret arrow"
                );
                assert!(run(Some(key(egui::Key::ArrowDown, false))));
                assert_eq!(
                    ctx.memory(|memory| memory.focused()),
                    Some(privacy.groups[1][1].id)
                );
                assert!(run(Some(key(egui::Key::Tab, false))));
                assert_eq!(
                    ctx.memory(|memory| memory.focused()),
                    Some(privacy.groups[1][2].id)
                );
                assert!(run(Some(key(egui::Key::Tab, true))));
                assert_eq!(
                    ctx.memory(|memory| memory.focused()),
                    Some(privacy.groups[1][1].id)
                );
                assert!(run(Some(key(egui::Key::F6, false))));
                assert_eq!(
                    ctx.memory(|memory| memory.focused()),
                    Some(privacy.groups[2][0].id)
                );
                assert!(run(Some(key(egui::Key::F6, true))));
                assert_eq!(
                    ctx.memory(|memory| memory.focused()),
                    Some(privacy.groups[1][1].id)
                );
            }
        }
    }

    #[test]
    fn panel_geometry_stays_fixed_when_category_or_source_count_changes() {
        let ctx = egui::Context::default();
        let temp = tempfile::tempdir().unwrap();
        let config = Settings {
            fullscreen: false,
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
        app.progress_dialog_open = true;
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 900.0));
        let frame = |app: &mut Viewer| {
            let mut rect = egui::Rect::NOTHING;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                |ui| {
                    let pass = ui.ctx().cumulative_pass_nr();
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(
                            egui::Id::unique("settings-metadata-rect"),
                            (
                                pass,
                                egui::Rect::from_min_max(
                                    egui::pos2(900.0, 76.0),
                                    egui::pos2(1260.0, 150.0),
                                ),
                            ),
                        );
                        d.insert_temp(
                            egui::Id::unique("settings-filmstrip-rect"),
                            (
                                pass,
                                egui::Rect::from_min_max(egui::pos2(0.0, 780.0), bounds.max),
                            ),
                        );
                    });
                    rect = app.side_panel(ui.ctx());
                },
            );
            output.textures_delta.clear();
            rect
        };
        app.dialog = Dialog::Settings;
        let expected = frame(&mut app);
        for category in 0..8 {
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique("settings-category"), category));
            assert_eq!(frame(&mut app), expected, "category {category}");
        }
        app.dialog = Dialog::Slideshow;
        app.config.slideshow_sources = vec![SlideshowSource {
            root: temp.path().join("one"),
            ..Default::default()
        }];
        let expected = frame(&mut app);
        app.config.slideshow_sources = (0..8)
            .map(|i| SlideshowSource {
                root: temp.path().join(format!("source-{i}")),
                ..Default::default()
            })
            .collect();
        assert_eq!(frame(&mut app), expected);
    }

    #[test]
    fn empty_slideshow_in_small_window_scrolls_to_sources() {
        let temp = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let settings = Settings {
            font_size: 24.0,
            fullscreen: true,
            reduce_motion: true,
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
        crate::theme::ThemeState::default().update(&ctx, &app.config, true);
        app.dialog = Dialog::Slideshow;
        let mut render = |events| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(760.0, 520.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    app.side_panel(ui.ctx());
                },
            );
            out.textures_delta.clear();
        };
        for _ in 0..4 {
            render(vec![]);
        }
        let (body, content): (egui::Rect, f32) = ctx.data(|d| {
            d.get_temp(egui::Id::unique("test-side-panel-body"))
                .unwrap()
        });
        assert!(content > body.height());
        let before: f32 = ctx.data(|d| {
            d.get_temp(egui::Id::unique("test-side-panel-scroll-offset"))
                .unwrap()
        });
        render(vec![
            egui::Event::PointerMoved(body.center()),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -250.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        for _ in 0..6 {
            render(vec![]);
        }
        let after: f32 = ctx.data(|d| {
            d.get_temp(egui::Id::unique("test-side-panel-scroll-offset"))
                .unwrap()
        });
        assert!(
            after > before + 1.0,
            "wheel must move empty slideshow content: {before} -> {after}"
        );
    }

    #[test]
    fn actual_panel_expands_before_scrolling_at_short_heights() {
        for dialog in [Dialog::Settings, Dialog::Slideshow] {
            for fullscreen in [false, true] {
                for font_size in [14.0, 24.0] {
                    let temp = tempfile::tempdir().unwrap();
                    let ctx = egui::Context::default();
                    let sources = (0..3)
                        .map(|n| {
                            let root = temp.path().join(format!("source-{n}"));
                            std::fs::create_dir(&root).unwrap();
                            SlideshowSource {
                                root,
                                ..Default::default()
                            }
                        })
                        .collect();
                    let settings = Settings {
                        fullscreen,
                        font_size,
                        slideshow_sources: sources,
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
                    app.dialog = dialog;
                    for height in [480.0, 4000.0] {
                        let bounds =
                            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, height));
                        let metadata = egui::Rect::from_min_max(
                            egui::pos2(900.0, 76.0),
                            egui::pos2(1260.0, 150.0),
                        );
                        let strip =
                            egui::Rect::from_min_max(egui::pos2(0.0, height - 120.0), bounds.max);
                        let mut rect = egui::Rect::NOTHING;
                        for _ in 0..3 {
                            let mut output = ctx.run_ui(
                                egui::RawInput {
                                    screen_rect: Some(bounds),
                                    ..Default::default()
                                },
                                |ui| {
                                    let pass = ui.ctx().cumulative_pass_nr();
                                    ui.ctx().data_mut(|data| {
                                        data.insert_temp(
                                            egui::Id::unique("settings-metadata-rect"),
                                            (pass, metadata),
                                        );
                                        data.insert_temp(
                                            egui::Id::unique("settings-filmstrip-rect"),
                                            (pass, strip),
                                        );
                                    });
                                    rect = app.side_panel(ui.ctx());
                                },
                            );
                            output.textures_delta.clear();
                        }
                        let (body, content): (egui::Rect, f32) = ctx.data(|data| {
                            data.get_temp(egui::Id::unique("test-side-panel-body"))
                                .unwrap()
                        });
                        if height == 480.0 {
                            assert!(
                                (rect.top()
                                    - if fullscreen {
                                        0.0
                                    } else {
                                        app.window_header_height(&ctx)
                                    })
                                .abs()
                                    < 1.0,
                                "{rect:?}"
                            );
                            assert!((rect.bottom() - height).abs() < 1.0, "{rect:?}");
                            assert!(
                                content > body.height(),
                                "short panel must still scroll: {content} / {body:?}"
                            );
                        } else {
                            assert!(
                                (rect.top() - 162.0).abs() < 1.0
                                    && (rect.bottom() - (height - 132.0)).abs() < 1.0,
                                "{rect:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn shortcut_groups_cover_actions_once_and_search_labels_or_bindings() {
        let actions: Vec<_> = SHORTCUT_GROUPS
            .iter()
            .flat_map(|(_, group)| group.iter().copied())
            .collect();
        assert_eq!(actions.len(), Action::ALL.len());
        for action in Action::ALL {
            assert_eq!(actions.iter().filter(|a| **a == action).count(), 1);
        }
        let shortcuts = shortcuts::bindings(&shortcuts::Overrides::new(), &Action::Fullscreen);
        assert!(shortcut_matches(
            Action::Fullscreen,
            &shortcuts,
            "obrazovka"
        ));
        assert!(shortcut_matches(Action::Fullscreen, &shortcuts, "f11"));
        assert!(!shortcut_matches(
            Action::Fullscreen,
            &shortcuts,
            "nenalezeno"
        ));
    }

    #[test]
    fn window_settings_fit_metadata_strip_and_expand_only_when_needed() {
        let bounds = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1280.0, 820.0));
        let metadata = egui::Rect::from_min_max(egui::pos2(900.0, 76.0), egui::pos2(1260.0, 150.0));
        let strip = egui::Rect::from_min_max(egui::pos2(0.0, 700.0), egui::pos2(1280.0, 820.0));
        assert_eq!(
            panel_vertical_band(bounds, true, false, Some(metadata), Some(strip), 0.0, 48.0),
            (162.0, 688.0)
        );
        assert_eq!(
            panel_vertical_band(bounds, true, false, None, None, 0.0, 48.0),
            (72.0, 812.0)
        );
        assert_eq!(
            panel_vertical_band(bounds, false, false, Some(metadata), Some(strip), 0.0, 48.0),
            (162.0, 688.0)
        );
        assert_eq!(
            panel_vertical_band(bounds, true, true, Some(metadata), Some(strip), 0.0, 48.0),
            (162.0, 688.0)
        );
        assert_eq!(
            panel_vertical_band(
                bounds,
                true,
                false,
                Some(metadata),
                Some(strip),
                527.1,
                48.0
            ),
            (48.0, 820.0)
        );
        assert_eq!(
            panel_vertical_band(bounds, true, true, Some(metadata), Some(strip), 527.1, 48.0),
            (0.0, 820.0)
        );
        let short_strip =
            egui::Rect::from_min_max(egui::pos2(0.0, 350.0), egui::pos2(1280.0, 820.0));
        assert_eq!(
            settings_vertical_band(bounds, Some(metadata), Some(short_strip), 320.0),
            (90.0, 410.0)
        );
        let small = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 250.0));
        assert_eq!(
            settings_vertical_band(small, Some(metadata), Some(short_strip), 500.0),
            (72.0, 242.0)
        );
    }
    #[test]
    fn custom_color_popup_can_be_reopened() {
        let ctx = egui::Context::default();
        let temp = tempfile::tempdir().unwrap();
        let config = Settings {
            palette_source: crate::settings::PaletteSource::Custom,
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
        app.dialog = Dialog::Settings;
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 820.0));
        let mut frame = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events,
                    ..Default::default()
                },
                |ui| {
                    app.side_panel(ui.ctx());
                },
            );
            output.textures_delta.clear();
            app.settings_writer.flush();
        };
        frame(vec![]);
        frame(vec![]);
        let swatch = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("test-color-swatch")))
            .unwrap()
            .center();
        let click = |pos| {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        frame(click(swatch));
        assert!(egui::Popup::is_any_open(&ctx), "first open");
        frame(vec![]);
        let popup_id: egui::Id =
            ctx.data(|d| d.get_temp(egui::Id::unique("test-color-popup-id")).unwrap());
        let popup = ctx.memory(|m| m.area_rect(popup_id)).expect("picker area");
        frame(click(popup.left_top() + egui::vec2(70.0, 110.0)));
        let first: Settings =
            serde_json::from_slice(&std::fs::read(temp.path().join("settings.json")).unwrap())
                .unwrap();
        frame(vec![]);
        frame(click(egui::pos2(400.0, 400.0)));
        assert!(!egui::Popup::is_any_open(&ctx), "outside click closes");
        frame(vec![]);
        frame(click(swatch));
        assert!(egui::Popup::is_any_open(&ctx), "second open");
        frame(vec![]);
        let popup = ctx.memory(|m| m.area_rect(popup_id)).expect("picker area");
        frame(click(popup.left_top() + egui::vec2(190.0, 160.0)));
        drop(frame);
        assert_ne!(
            app.config.base_color,
            [40, 170, 180],
            "picker changes the color"
        );
        let saved: Settings =
            serde_json::from_slice(&std::fs::read(temp.path().join("settings.json")).unwrap())
                .unwrap();
        assert_eq!(saved.base_color, app.config.base_color);
        assert_ne!(
            saved.base_color, first.base_color,
            "second interaction changes the color"
        );
    }

    #[test]
    fn actual_settings_panel_uses_current_pass_anchors() {
        let ctx = egui::Context::default();
        let temp = tempfile::tempdir().unwrap();
        let config = Settings {
            fullscreen: false,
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
        app.dialog = Dialog::Settings;
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 4000.0));
        let metadata = egui::Rect::from_min_max(egui::pos2(900.0, 76.0), egui::pos2(1260.0, 150.0));
        let strip = egui::Rect::from_min_max(egui::pos2(0.0, 3800.0), egui::pos2(1280.0, 4000.0));
        let mut panel = egui::Rect::NOTHING;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(bounds),
                ..Default::default()
            },
            |ui| {
                let ctx = ui.ctx();
                let pass = ctx.cumulative_pass_nr();
                ctx.data_mut(|d| {
                    d.insert_temp(egui::Id::unique("settings-metadata-rect"), (pass, metadata));
                    d.insert_temp(egui::Id::unique("settings-filmstrip-rect"), (pass, strip));
                });
                panel = app.side_panel(ctx);
            },
        );
        output.textures_delta.clear();
        assert!(
            (panel.top() - 162.0).abs() < 1.0 && (panel.bottom() - 3788.0).abs() < 1.0,
            "{panel:?}"
        );
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(bounds),
                ..Default::default()
            },
            |ui| {
                panel = app.side_panel(ui.ctx());
            },
        );
        output.textures_delta.clear();
        assert!(
            (panel.top() - 162.0).abs() < 1.0 && (panel.bottom() - 3992.0).abs() < 1.0,
            "metadata reservation should persist, while stale strip is ignored: {panel:?}"
        );
    }

    #[test]
    fn side_panels_keep_metadata_reservation_through_transition_and_reset_on_resize() {
        for panel in [Dialog::Settings, Dialog::Slideshow] {
            for initially_visible in [false, true] {
                let ctx = egui::Context::default();
                let temp = tempfile::tempdir().unwrap();
                let config = Settings {
                    fullscreen: false,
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
                app.dialog = panel;
                let bounds =
                    egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 4000.0));
                let metadata =
                    egui::Rect::from_min_max(egui::pos2(900.0, 76.0), egui::pos2(1260.0, 150.0));
                let strip =
                    egui::Rect::from_min_max(egui::pos2(0.0, 3800.0), egui::pos2(1280.0, 4000.0));
                let mut bands = Vec::new();
                for visible in [initially_visible, !initially_visible] {
                    let mut band = None;
                    let mut output = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(bounds),
                            ..Default::default()
                        },
                        |ui| {
                            let ctx = ui.ctx();
                            let pass = ctx.cumulative_pass_nr();
                            ctx.data_mut(|data| {
                                if visible {
                                    data.insert_temp(
                                        egui::Id::unique("settings-metadata-rect"),
                                        (pass, metadata),
                                    );
                                }
                                data.insert_temp(
                                    egui::Id::unique("settings-filmstrip-rect"),
                                    (pass, strip),
                                );
                            });
                            let rect = app.side_panel(ctx);
                            band = Some((rect.top(), rect.bottom()));
                        },
                    );
                    output.textures_delta.clear();
                    bands.push(band.unwrap());
                }
                assert_eq!(bands[0], bands[1]);
                let resized = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0));
                let mut panel_rect = egui::Rect::NOTHING;
                let mut anchor_rect = egui::Rect::NOTHING;
                let new_metadata =
                    egui::Rect::from_min_max(egui::pos2(600.0, 76.0), egui::pos2(880.0, 200.0));
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(resized),
                        ..Default::default()
                    },
                    |ui| {
                        let ctx = ui.ctx();
                        let pass = ctx.cumulative_pass_nr();
                        ctx.data_mut(|data| {
                            data.insert_temp(
                                egui::Id::unique("settings-metadata-rect"),
                                (pass, new_metadata),
                            )
                        });
                        panel_rect = app.side_panel(ctx);
                        let anchor = ctx.data(|data| {
                            data.get_temp::<PanelMetadataAnchor>(egui::Id::unique(
                                "side-panel-metadata-reservation",
                            ))
                            .unwrap()
                        });
                        anchor_rect = anchor.rect;
                    },
                );
                output.textures_delta.clear();
                assert!(panel_rect.top() >= 0.0 && panel_rect.bottom() <= resized.bottom());
                assert_eq!(anchor_rect, new_metadata);
            }
        }
    }

    #[test]
    fn stale_panel_anchors_are_ignored() {
        let ctx = egui::Context::default();
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(30.0, 30.0));
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let ctx = ui.ctx();
            let pass = ctx.cumulative_pass_nr();
            ctx.data_mut(|d| {
                d.insert_temp(
                    egui::Id::unique("test-anchor"),
                    (pass.wrapping_sub(1), rect),
                )
            });
            assert!(current_panel_anchor(ctx, "test-anchor").is_none());
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique("test-anchor"), (pass, rect)));
            assert_eq!(current_panel_anchor(ctx, "test-anchor"), Some(rect));
        });
        output.textures_delta.clear();
    }

    #[test]
    fn footer_status_does_not_overlap_button_at_large_fonts() {
        for font_size in [14.0, 18.0, 24.0] {
            for settings in [false, true] {
                let ctx = egui::Context::default();
                ctx.all_styles_mut(|style| {
                    style.spacing.button_padding = egui::vec2(12.0, 8.0);
                    for font in style.text_styles.values_mut() {
                        font.size = font_size;
                    }
                });
                let mut output = ctx.run_ui(egui::RawInput::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.allocate_ui_with_layout(
                            egui::vec2(400.0, 100.0),
                            egui::Layout::bottom_up(egui::Align::Min),
                            |ui| {
                                panel_footer(ui, "Připraveno", settings, false);
                            },
                        );
                    });
                });
                output.textures_delta.clear();
                let (status, button) = ctx
                    .data(|d| {
                        d.get_temp::<(Option<egui::Rect>, egui::Rect)>(egui::Id::unique(
                            "panel-footer-test-rects",
                        ))
                    })
                    .unwrap();
                let status = status.unwrap();
                assert!(
                    status.right() <= button.left()
                        && (status.left() - 8.0).abs() < 1.0
                        && (status.center().y - button.center().y).abs() < 1.0,
                    "font {font_size}, settings {settings}: {button:?} {status:?}"
                );
            }
        }
    }

    #[test]
    fn settings_cards_and_slider_fit_narrow_widths_with_contrasting_tracks() {
        for font_size in [14.0, 18.0, 24.0] {
            for width in [260.0, 400.0] {
                for mode in [
                    crate::settings::ThemeMode::Light,
                    crate::settings::ThemeMode::Dark,
                ] {
                    let ctx = egui::Context::default();
                    let settings = Settings {
                        theme_mode: mode,
                        font_size,
                        ..Default::default()
                    };
                    crate::theme::ThemeState::default().update(&ctx, &settings, false);
                    ctx.all_styles_mut(|style| {
                        style.spacing.button_padding = egui::vec2(12.0, 8.0);
                        for font in style.text_styles.values_mut() {
                            font.size = font_size;
                        }
                    });
                    let mut observed = None;
                    let mut output = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(width + 16.0, 600.0),
                            )),
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| {
                                ui.set_width(width);
                                ui.set_max_width(width);
                                let left = ui.min_rect().left();
                                Viewer::settings_card(ui, |ui| {
                                    let available = ui.available_width();
                                    let track = control_track_color(ui);
                                    let card = crate::theme::card(ui.ctx());
                                    ui.scope(|ui| {
                                        control_style(ui);
                                        assert_ne!(ui.visuals().widgets.inactive.bg_fill, card);
                                        let mut disabled = false;
                                        ui.checkbox(&mut disabled, "Volba");
                                    });
                                    for (label, mut value, range, unit) in [("Písmo", 14.0, 11.0..=24.0, "px"), ("Přechod", 1000.0, 100.0..=1000.0, "ms"), ("Zoom", 250.0, 65.0..=250.0, "%")] {
                                        let field = numeric_field_width(ui, ui.available_width(), &range, unit, 0);
                                        let text = format!("{value:.0} {unit}");
                                        let measured = ui.painter().layout_no_wrap(text, egui::TextStyle::Monospace.resolve(ui.style()), ui.visuals().text_color()).size().x;
                                        assert!(field >= measured + 2.0 * ui.spacing().button_padding.x, "font {font_size}, width {width}, {label}: {field} < {measured}");
                                        settings_slider(ui, label, &mut value, range, unit, 0);
                                        let (rail, number) = ui.ctx().data(|d| d.get_temp::<(egui::Rect, egui::Rect)>(egui::Id::unique("settings-slider-test-rects"))).unwrap();
                                        assert!((rail.center().y - number.center().y).abs() <= 1.0, "font {font_size}, width {width}, {label}: {rail:?} {number:?}");
                                    }
                                    observed = Some((
                                        available,
                                        track,
                                        card,
                                        ui.min_rect().right() - left,
                                    ));
                                });
                            });
                        },
                    );
                    output.textures_delta.clear();
                    let (available, track, card, right) = observed.unwrap();
                    assert!(
                        (available
                            - (width
                                - 2.0 * f32::from(ctx.global_style().spacing.window_margin.left)
                                - 2.0))
                            .abs()
                            < 1.0,
                        "font {font_size}, width {width}: {available}"
                    );
                    assert_ne!(track, card, "track must differ from card");
                    assert!(
                        right <= width + 1.0,
                        "font {font_size}, width {width}: {right}"
                    );
                }
            }
        }
    }

    #[test]
    fn shortcut_reset_confirmation_and_capture_geometry() {
        let ctx = egui::Context::default();
        let temp = tempfile::tempdir().unwrap();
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
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(520.0, 1600.0));
        let run = |app: &mut Viewer, events: Vec<egui::Event>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events,
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| app.shortcut_settings(ui));
                },
            );
            output.textures_delta.clear();
        };
        visual_shortcut_capture(&ctx, false);
        run(&mut app, vec![]);
        let before = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("shortcut-capture-test-rect")))
            .unwrap();
        visual_shortcut_capture(&ctx, true);
        run(&mut app, vec![]);
        let after = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("shortcut-capture-test-rect")))
            .unwrap();
        assert!(
            (before.left() - after.left()).abs() < 0.1
                && (before.width() - after.width()).abs() < 0.1
                && (before.height() - after.height()).abs() < 0.1,
            "{before:?} {after:?}"
        );
        for target in [Some(Action::Close), None] {
            for confirm in [false, true] {
                app.config.shortcuts.insert(Action::Close, vec![]);
                app.config.shortcuts.insert(Action::Gallery, vec![]);
                visual_shortcut_capture(&ctx, false);
                request_shortcut_reset(&ctx, target);
                assert!(!capture_shortcut_input(&ctx, &app.config));
                run(&mut app, vec![]);
                run(&mut app, vec![]);
                let buttons = ctx
                    .data(|d| {
                        d.get_temp::<(egui::Rect, egui::Rect)>(egui::Id::unique(
                            "shortcut-reset-test-buttons",
                        ))
                    })
                    .unwrap();
                let pos = if confirm {
                    buttons.0.center()
                } else {
                    buttons.1.center()
                };
                for pressed in [true, false] {
                    run(
                        &mut app,
                        vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                    );
                }
                assert_eq!(app.config.shortcuts.contains_key(&Action::Close), !confirm);
                assert_eq!(
                    app.config.shortcuts.contains_key(&Action::Gallery),
                    !(confirm && target.is_none())
                );
            }
        }
    }

    #[test]
    fn valid_shortcut_capture_allows_ui_tab_but_blocks_global_dispatch() {
        let ctx = egui::Context::default();
        let settings = Settings::default();
        ctx.data_mut(|d| {
            d.insert_temp(
                shortcut_capture_id(),
                ShortcutCapture {
                    action: Action::Gallery,
                    old: None,
                    candidate: None,
                    error: None,
                    armed: true,
                },
            )
        });
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::CTRL,
        };
        let mut output = ctx.run_ui(
            egui::RawInput {
                events: vec![key(egui::Key::F6)],
                ..Default::default()
            },
            |ui| assert!(capture_shortcut_input(ui.ctx(), &settings)),
        );
        output.textures_delta.clear();
        assert!(
            !ctx.data(|d| d.get_temp::<ShortcutCapture>(shortcut_capture_id()))
                .unwrap()
                .armed
        );
        let mut output = ctx.run_ui(
            egui::RawInput {
                events: vec![key(egui::Key::Tab)],
                ..Default::default()
            },
            |ui| {
                assert!(capture_shortcut_input(ui.ctx(), &settings));
                assert!(ui.ctx().input(|i| i.events.iter().any(|e| matches!(
                    e,
                    egui::Event::Key {
                        key: egui::Key::Tab,
                        ..
                    }
                ))));
            },
        );
        output.textures_delta.clear();
    }

    #[test]
    fn shortcut_capture_blocks_dispatch_and_rejects_conflicts() {
        let ctx = egui::Context::default();
        let settings = Settings::default();
        let capture = ShortcutCapture {
            action: Action::Gallery,
            old: None,
            candidate: None,
            error: None,
            armed: true,
        };
        ctx.data_mut(|d| d.insert_temp(shortcut_capture_id(), capture));
        let event = egui::Event::Key {
            key: egui::Key::F11,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let mut output = ctx.run_ui(
            egui::RawInput {
                events: vec![event],
                ..Default::default()
            },
            |ui| {
                assert!(capture_shortcut_input(ui.ctx(), &settings));
                assert!(ui.ctx().input(|input| input.events.is_empty()));
            },
        );
        output.textures_delta.clear();
        let captured = ctx
            .data(|d| d.get_temp::<ShortcutCapture>(shortcut_capture_id()))
            .unwrap();
        assert!(captured.candidate.is_some());
        assert!(
            captured.error.is_some(),
            "F11 already belongs to fullscreen"
        );
        assert!(settings.shortcuts.is_empty());
        let old = shortcuts::bindings(&settings.shortcuts, &Action::Fullscreen)[0].clone();
        let edit = ShortcutCapture {
            action: Action::Fullscreen,
            old: Some(old.clone()),
            candidate: None,
            error: None,
            armed: true,
        };
        assert!(capture_validation(&settings, &edit, &old).is_ok());
    }

    #[test]
    fn large_text_source_header_reserves_font_height() {
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| {
            style
                .text_styles
                .get_mut(&egui::TextStyle::Button)
                .unwrap()
                .size = 24.0
        });
        let mut measured = None;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let height = source_header_height(ui);
                let response = source_title(ui, "C:/example/Long source", 120.0, height);
                measured = Some((height, response.rect.height()));
            });
        });
        output.textures_delta.clear();
        assert_eq!(measured, Some((30.0, 30.0)));
    }

    #[test]
    fn source_path_preserves_drive_and_leaf_when_shortened() {
        let ctx = egui::Context::default();
        let mut result = None;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let font = egui::TextStyle::Button.resolve(ui.style());
                result = Some(middle_ellipsize_path(
                    ui,
                    r"C:\very long intermediate directory\Photos",
                    120.0,
                    &font,
                ));
            });
        });
        output.textures_delta.clear();
        let text = result.unwrap();
        assert!(text.starts_with(r"C:\"));
        assert!(text.contains('…'));
        assert!(text.ends_with(r"\Photos"));
    }

    #[test]
    fn source_header_remains_one_row_for_long_names() {
        let ctx = egui::Context::default();
        let mut rects = None;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let mut enabled = true;
                    ui.spacing_mut().icon_width = 24.0;
                    ui.spacing_mut().icon_width_inner = 18.0;
                    let check = crate::widgets::checkbox_sized(ui, &mut enabled, "", [26.0, 26.0]);
                    let title = source_title(
                        ui,
                        &format!("C:/example/{}", "Long folder name ".repeat(30)),
                        120.0,
                        26.0,
                    );
                    let menu = egui::containers::menu::MenuButton::from_button(
                        egui::Button::new("")
                            .min_size(egui::vec2(32.0, 26.0))
                            .wrap_mode(egui::TextWrapMode::Extend),
                    )
                    .ui(ui, |_| {})
                    .0;
                    rects = Some((check.rect, title.rect, menu.rect));
                });
            });
        });
        output.textures_delta.clear();
        let (check, title, menu) = rects.unwrap();
        assert_eq!(title.size(), egui::vec2(120.0, 26.0));
        assert!(check.right() <= title.left() && title.right() <= menu.left());
        assert!(menu.height() <= 32.0, "menu unexpectedly wrapped: {menu:?}");
        assert!((title.center().y - menu.center().y).abs() <= 3.0);
        assert!((title.center().y - check.center().y).abs() <= 1.0);
    }
}
