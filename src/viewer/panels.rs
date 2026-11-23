use super::*;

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
                .or(waiting.then_some("Před dalším pokusem chvíli vyčkejte."))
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

fn panel_focus_item(ui: &egui::Ui, response: &egui::Response, edits_arrows: bool) {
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
        Dialog::Settings | Dialog::Slideshow | Dialog::PhotoInfo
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
        Dialog::Settings | Dialog::Slideshow | Dialog::PhotoInfo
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
        "Aplikace",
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
        "Prezentace a navigace",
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
        "Zobrazení",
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
        "Fotografie a soubory",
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
            .suffix(format!(" {unit}")),
    );
    panel_focus_item(&child, &slider, true);
    panel_focus_item(&child, &number, true);
    number.widget_info(|| {
        let mut info = egui::WidgetInfo::drag_value(child.is_enabled(), *value);
        info.label = Some(format!("{label} — hodnota"));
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
fn settings_segments<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    value: &mut T,
    options: &[(T, &str)],
) -> bool {
    let mut changed = false;
    let font = egui::TextStyle::Button.resolve(ui.style());
    let width = options
        .iter()
        .map(|(_, label)| {
            ui.painter()
                .layout_no_wrap((*label).to_owned(), font.clone(), ui.visuals().text_color())
                .size()
                .x
        })
        .fold(0.0_f32, f32::max)
        + ui.spacing().button_padding.x * 2.0;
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

impl Viewer {
    pub(super) fn dialogs(&mut self, ctx: &egui::Context) {
        if self.dialog == Dialog::None {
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
        if self.dialog == Dialog::About {
            self.about_panel(ctx);
            return;
        }
        if self.dialog == Dialog::Rename {
            self.rename_panel(ctx);
            return;
        }
        let id = egui::Id::unique("viewer-auxiliary-dialog");
        let title = match self.dialog {
            Dialog::Unlock | Dialog::UnlockSettings => "Soukromý režim",
            Dialog::Help => "Ovládání",
            Dialog::Browse => "Otevřít",
            _ => return,
        };
        if let HelloUnlock::Pending(token) = self.hello_unlock
            && token != self.operation_generation
        {
            self.hello_unlock = HelloUnlock::PinFallback;
        }
        if self.dialog.is_unlock() && self.can_use_hello() {
            if self.hello_unlock == HelloUnlock::Ready && !self.privacy_session.restoring() {
                if self.hello_owner_visible() {
                    self.start_hello_unlock();
                } else {
                    ctx.request_repaint_after(std::time::Duration::from_millis(16));
                }
            }
            if self.hello_unlock != HelloUnlock::PinFallback || self.privacy_session.restoring() {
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
        let mut hello = false;
        let mut open_settings = false;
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
            .area(crate::widgets::centered_floating_area(ctx, id, egui::vec2(width, 360.0)).order(egui::Order::Foreground))
            .frame(crate::widgets::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width((width - 40.0).max(1.0));
                close = crate::widgets::dialog_header(ui, id, title).clicked();
                ui.add_space(8.0);
                match self.dialog {
                    Dialog::Unlock | Dialog::UnlockSettings if self.privacy_session.restoring() => {
                        ui.spinner();
                        ui.label("Ověřování uloženého odemčení…");
                        ui.ctx().request_repaint_after(Duration::from_millis(100));
                    }
                    Dialog::Unlock | Dialog::UnlockSettings => {
                        if self.config.privacy.pin_hash.is_none() {
                            ui.label("Soukromý režim ještě není nastavený.");
                            crate::widgets::dialog_footer(ui, |ui| {
                                if ui.button("Zrušit").clicked() { close = true; }
                                if ui.button("Nastavit").clicked() { open_settings = true; }
                            });
                        } else {
                            ui.label("PIN");
                            let input = ui.add(crate::widgets::text_input(egui::TextEdit::singleline(&mut self.pin)
                                .id(id.with("pin"))
                                .password(true).desired_width(ui.available_width()).hint_text("PIN")));
                            if unlock_first { input.request_focus(); }
                            if input.changed() { ctx.data_mut(|d| d.remove::<String>(egui::Id::unique("unlock-dialog-error"))); }
                            let error = ctx.data(|d| d.get_temp::<String>(egui::Id::unique("unlock-dialog-error")));
                            unlock_error_space(ui, &input, error, Instant::now() < self.retry_at);
                            if (input.has_focus() || input.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !self.busy && Instant::now() >= self.retry_at { unlock = true; }
                            crate::widgets::dialog_footer(ui, |ui| {
                                if ui.button("Zrušit").clicked() { close = true; }
                                if ui.add_enabled(!self.busy && Instant::now() >= self.retry_at, egui::Button::new("Odemknout")).clicked() { unlock = true; }
                                if self.can_use_hello() && ui.add_enabled(!self.busy, egui::Button::new("Windows Hello")).clicked() { hello = true; }
                                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                    ui.add(egui::Label::new(egui::RichText::new(if self.config.privacy.session_minutes > 0 { "Časově omezené odemčení." } else { "Jen pro tuto relaci." }).color(ui.visuals().weak_text_color())).wrap());
                                });
                            });
                        }
                    }
                    Dialog::Help => {
                        egui::ScrollArea::vertical().max_height((ctx.content_rect().height() - 200.0).max(80.0)).show(ui, |ui| {
                            ui.label(RichText::new("F6 / Shift+F6 · další / předchozí oblast okna").color(ui.visuals().weak_text_color()));
                            ui.label(RichText::new("Tab / Shift+Tab · další / předchozí ovládací prvek").color(ui.visuals().weak_text_color()));
                            ui.add_space(crate::ui_design::group_gap(ui));
                            egui::Grid::new("shortcuts").striped(true).show(ui, |ui| {
                                for action in Action::ALL {
                                    let names = shortcuts::bindings(&self.config.shortcuts, &action).iter().map(Binding::display).collect::<Vec<_>>().join(" / ");
                                    ui.label(RichText::new(if names.is_empty() { "—" } else { &names }).color(crate::theme::accent_text(ui.ctx())));
                                    ui.label(action.label());
                                    ui.end_row();
                                }
                            });
                            ui.label("Myš: levé / pravé tlačítko přechází na předchozí / další fotografii; kolečko a tažení ovládají zoom a posun. Mediální tlačítka přechází na předchozí / další fotografii.");
                            ui.label("ATomImageViewer · ATomSoft · bez záruky");
                            if cfg!(feature = "qa-distribution") {
                                ui.label("Testovací vydání · licence v nabídce O aplikaci.");
                            } else {
                                ui.hyperlink_to("GPL-3.0-or-later", "https://www.gnu.org/licenses/gpl-3.0.html");
                                ui.label("Zdrojové soubory a sestavení: SOURCE.zip vedle aplikace.");
                            }
                        });
                        crate::widgets::dialog_footer(ui, |ui| { if ui.button("Zavřít").clicked() { close = true; } });
                    }
                    Dialog::Browse => {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Nadřazená složka").clicked() && let Some(p) = self.browse_path.as_ref().and_then(|p| p.parent()).map(|p| p.to_owned()) { self.browse_to(p); }
                            let response = ui.add(crate::widgets::text_input(egui::TextEdit::singleline(&mut self.browse_input).desired_width(320.0).hint_text("Cesta ke složce nebo obrázku")));
                            if ui.button("Přejít").clicked() || (response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                                let path = self.browse_path.as_ref().filter(|p| display_path(p) == self.browse_input.trim()).cloned().unwrap_or_else(|| PathBuf::from(self.browse_input.trim()));
                                self.browse_input = self.browse_path.as_ref().map(|p| display_path(p)).unwrap_or_default();
                                self.browse_to(path);
                            }
                        });
                        if self.browse_loading { ui.spinner(); }
                        let mut chosen = None;
                        egui::ScrollArea::vertical().max_height((ctx.content_rect().height() - 250.0).clamp(40.0, 320.0)).show(ui, |ui| {
                            for entry in &self.browse_entries {
                                if ui.selectable_label(false, if entry.directory { format!("Složka: {}", entry.name) } else { entry.name.clone() }).clicked() { chosen = Some(entry.path.clone()); }
                            }
                        });
                        if let Some(path) = chosen { self.browse_to(path); }
                        crate::widgets::dialog_footer(ui, |ui| {
                            if ui.button("Zavřít").clicked() { close = true; }
                            if self.browse_folder && ui.add_enabled(!self.browse_loading && self.browse_path.is_some(), egui::Button::new("Použít tuto složku")).clicked() { open_folder = self.browse_path.clone(); }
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
        if hello {
            ctx.data_mut(|d| d.remove::<String>(egui::Id::unique("unlock-dialog-error")));
            self.start_hello_unlock();
        }
        if open_settings {
            self.dialog = Dialog::Settings;
        } else if let Some(path) = open_folder {
            let catalog = self.browse_catalog;
            self.browse_clear();
            self.dialog = Dialog::None;
            if catalog {
                self.open_catalog(path, false);
            } else {
                self.open(path);
            }
        } else if close {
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
                close = crate::widgets::dialog_header(ui, id, "Přejmenovat fotografii").clicked();
                ui.add_space(8.0);
                ui.label("Název souboru");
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
                        ui.label("Přejmenovávám…");
                    }
                }
                if !pending
                    && (input.has_focus() || input.lost_focus())
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    submit = true;
                }
                crate::widgets::dialog_footer(ui, |ui| {
                    if ui.button("Zrušit").clicked() {
                        close = true;
                    }
                    if ui
                        .add_enabled(
                            self.rename_session_current(),
                            egui::Button::new("Přejmenovat"),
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
    pub(super) fn side_panel(&mut self, ctx: &egui::Context) -> egui::Rect {
        let bounds = ctx.content_rect();
        let modal_unlock = self.dialog == Dialog::UnlockSettings;
        let settings = self.dialog == Dialog::Settings || modal_unlock;
        let info = self.dialog == Dialog::PhotoInfo;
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
        let width =
            (if settings { 700.0_f32 } else { 650.0_f32 }).min((bounds.width() - 16.0).max(1.0));
        let font_size = crate::theme::font_size(ctx, 14.0);
        let metadata = Some(stable_panel_metadata_anchor(
            ctx,
            bounds,
            self.config.fullscreen,
            settings,
            current_panel_anchor(ctx, "settings-metadata-rect"),
        ));
        let strip = current_panel_anchor(ctx, "settings-filmstrip-rect");
        // Geometry depends on the window and typography, never the selected
        // category or the amount of content in its scroll area.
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
        let mut close = false;
        let panel_id = egui::Id::unique("viewer-side-panel");
        let panel_rect = egui::Rect::from_min_size(
            egui::pos2(bounds.right() - width - 8.0, top),
            egui::vec2(width, height),
        );
        let panel = crate::widgets::floating_area(ctx, panel_id, panel_rect)
            .order(egui::Order::Foreground)
            .enabled(!modal_unlock)
            .constrain(false)
            .show(ctx, |ui| {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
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
                        "Nastavení"
                    } else if info {
                        "Informace o fotografii"
                    } else {
                        "Prezentace"
                    },
                );
                panel_focus_item(&header, &response, false);
                if info {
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
                if !info && panel_footer(&mut footer, &self.status, settings, playing) {
                    if settings {
                        close = true;
                    } else if playing {
                        self.user_set_playing(false);
                    } else {
                        self.gallery.expanded = false;
                        self.start_selected_slideshow();
                    }
                }
                footer.separator();
                let top =
                    (header.min_rect().bottom() + ui.spacing().item_spacing.y).min(inner.bottom());
                let bottom = (footer.min_rect().top() - ui.spacing().item_spacing.y).max(top);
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
                                                        (0, "Vzhled"),
                                                        (5, "Prohlížení"),
                                                        (1, "Animace"),
                                                        (6, "Výkon"),
                                                        (2, "Soubory"),
                                                        (3, "Soukromí"),
                                                        (4, "Zkratky"),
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
                    + footer.min_rect().height()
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
            } else {
                self.dialog = Dialog::None;
            }
            self.reset_privacy_form();
            ctx.data_mut(|d| d.remove::<ShortcutCapture>(shortcut_capture_id()));
            self.save();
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
                Self::settings_card_heading(ui, "Barvy rozhraní");
                ui.label("Režim vzhledu");
                let mut changed = settings_segments(
                    ui,
                    &mut self.config.theme_mode,
                    &[
                        (crate::settings::ThemeMode::System, "Systém"),
                        (crate::settings::ThemeMode::Dark, "Tmavý"),
                        (crate::settings::ThemeMode::Light, "Světlý"),
                    ],
                );
                ui.add_space(8.0);
                ui.label("Barva rozhraní");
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
                                    (crate::settings::PaletteSource::Original, "Výchozí"),
                                    (crate::settings::PaletteSource::System, "Systémová"),
                                    (crate::settings::PaletteSource::Custom, "Vlastní"),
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
                                    .on_hover_text("Vlastní barva");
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
                Self::settings_card_heading(ui, "Text a měřítko");
                let mut font = self.config.font_size as f64;
                if settings_slider(ui, "Velikost písma", &mut font, 11.0..=24.0, "px", 0) {
                    self.config.font_size = font as f32;
                    self.save();
                }
                ui.label("Mění velikost textu.");
                ui.add_space(8.0);
                let mut filename_font = self.config.grid_filename_font_size as f64;
                if settings_slider(
                    ui,
                    "Velikost názvů pod náhledy",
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
                ui.label("Samostatná velikost názvů pod náhledy; ostatní texty nemění.");
                ui.add_space(8.0);
                let mut zoom = self.config.ui_zoom as f64 * 100.0;
                if settings_slider(
                    ui,
                    "Měřítko celého rozhraní",
                    &mut zoom,
                    65.0..=250.0,
                    "%",
                    0,
                ) {
                    self.config.ui_zoom = (zoom / 100.0) as f32;
                    self.save();
                }
                ui.label("Mění velikost celého rozhraní a doplňuje systémové DPI Windows.");
            });
        }
        if category == 5 {
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, "Opakování prohlížení");
                if settings_checkbox(
                    ui,
                    &mut self.config.folder_repeat,
                    "Po poslední fotografii pokračovat od začátku",
                )
                .changed()
                {
                    self.update_repeat_policy();
                }
                settings_checkbox_description(
                    ui,
                    "Po dosažení konce se prohlížení vrátí na začátek. Platí také pro oblíbené fotografie.",
                );
            });
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, "Fotografie a panely");
                ui.label("Výchozí zobrazení po spuštění");
                let mut initial = self.config.initial_scale_mode();
                if settings_segments(
                    ui,
                    &mut initial,
                    &[
                        (crate::settings::InitialScaleMode::ActualSize, "1:1"),
                        (crate::settings::InitialScaleMode::Canvas, "Celé plátno"),
                        (
                            crate::settings::InitialScaleMode::BetweenPanels,
                            "Mezi panely",
                        ),
                    ],
                ) {
                    self.config.initial_scale_mode = Some(initial);
                    self.save();
                }
                settings_checkbox_description(
                    ui,
                    "Výchozí režim se použije po spuštění. Mezi panely zohlední právě zobrazené ovládání; ruční přiblížení a posun mohou využít celou plochu.",
                );
                let mut changed =
                    settings_checkbox(ui, &mut self.config.glass_panels, "Průhledné panely")
                        .changed();
                settings_checkbox_description(
                    ui,
                    "Zapne průhlednost ovládání a rozostření pod panely Nastavení, Informace a Prezentace.",
                );
                changed |= settings_checkbox(
                    ui,
                    &mut self.config.auto_reveal_panels,
                    "Zobrazovat panely najetím myši k okrajům",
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
                        "Pro přepínání trvalého zobrazení panelů není přiřazena klávesová zkratka. Při této volbě se horní nebo dolní panel objeví po najetí k příslušnému okraji.",
                    );
                } else {
                    settings_checkbox_description(
                        ui,
                        format!(
                            "{keys} přepíná trvalé zobrazení obou panelů. Při této volbě se horní nebo dolní panel objeví po najetí k příslušnému okraji."
                        ),
                    );
                }
                if !self.config.auto_reveal_panels {
                    changed |= settings_checkbox(
                        ui,
                        &mut self.config.show_controls_button,
                        "Zobrazovat tlačítko Ovládání",
                    )
                    .changed();
                }
                changed |= settings_checkbox(
                    ui,
                    &mut self.config.bottom_action_labels,
                    "Popisky tlačítek spodního panelu",
                )
                .changed();
                if changed {
                    self.save();
                }
            });
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, "Náhledy");
                if settings_checkbox(
                    ui,
                    &mut self.config.thumbnail_fill,
                    "Vyplnit náhledy ořezem",
                )
                .changed()
                {
                    self.save();
                }
                settings_checkbox_description(
                    ui,
                    "Platí pro mřížku i pás náhledů. Ořez mění pouze zobrazení, původní fotografie zůstávají beze změny.",
                );
            });
        }
        if category == 6 {
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, "Grafické vykreslování");
                let old_renderer = self.config.renderer;
                ui.label("Grafické rozhraní");
                let renderer = crate::menu_navigation::combo(
                    ui,
                    "renderer-preference",
                    egui::ComboBox::from_id_salt("renderer-preference")
                        .width(ui.available_width())
                        .selected_text(old_renderer.label()),
                    |ui, menu| {
                        for value in [
                            crate::settings::RendererPreference::Auto,
                            crate::settings::RendererPreference::OpenGL,
                            crate::settings::RendererPreference::DirectX12,
                        ] {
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
                ui.label("Změna se projeví po restartování aplikace.");
                ui.label(format!("Aktivní vykreslování: {}", self.renderer_info));
            });
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, "Náhledy v paměti");
                let mut changed = settings_segments(
                    ui,
                    &mut self.config.thumbnail_cache_auto,
                    &[(true, "Automaticky"), (false, "Vlastní limit")],
                );
                if !self.config.thumbnail_cache_auto {
                    let mut limit = self.config.thumbnail_cache_mib.clamp(32, 2048) as f64;
                    if settings_slider(ui, "Horní limit", &mut limit, 32.0..=2048.0, "MiB", 0) {
                        self.config.thumbnail_cache_mib = limit.round() as u32;
                        changed = true;
                    }
                }
                if changed {
                    self.save();
                }
                ui.label("Automaticky obvykle 96–512 MiB podle dostupné RAM a grafické paměti. Vlastní limit je strop; při nedostatku paměti se může snížit. Paměť se plní až při prohlížení.");
                let (count, used, limit, snapshot) = self.gallery.cache_stats();
                ui.label(format!(
                    "Použito {:.1} / {:.0} MiB · {}",
                    used as f64 / 1048576.0,
                    limit as f64 / 1048576.0,
                    match count {
                        1 => "1 náhled".to_owned(),
                        2..=4 => format!("{} náhledy", crate::number_format::integer(count as u64)),
                        _ => format!("{} náhledů", crate::number_format::integer(count as u64)),
                    }
                ));
                if let Some(sample) = snapshot {
                    if sample.sampled_at.elapsed() <= Duration::from_secs(10) {
                        ui.label(format!(
                            "Volná RAM: {:.1} z {:.1} GiB",
                            sample.available_ram as f64 / 1073741824.0,
                            sample.total_ram as f64 / 1073741824.0
                        ));
                        if sample.gpu.is_none() {
                            ui.label("Rozpočet GPU není dostupný; používá se opatrnější strop nejvýše 256 MiB.");
                        }
                    } else {
                        ui.label("Údaje o dostupné paměti se aktualizují…");
                    }
                }
            });
        }
        if category == 1 {
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, "Animace");
                let mut photo_settings_changed = settings_checkbox(
                    ui,
                    &mut self.config.animate_opening,
                    "Při otevření zesvětlit a jemně přiblížit fotografii",
                )
                .changed();
                let mut ui_animations = !self.config.reduce_motion;
                let ui_motion = settings_checkbox(ui, &mut ui_animations, "Animace rozhraní");
                let ui_motion_changed = ui_motion.changed();
                if ui_motion_changed {
                    self.config.reduce_motion = !ui_animations;
                    self.feedback = None;
                    self.delete_capture = None;
                    self.restore_feedback_path = None;
                }
                ui.label("Přechod mezi fotografiemi");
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
                if settings_slider(ui, "Délka přechodu", &mut duration, 100.0..=1000.0, "ms", 0) {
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
                Self::settings_card_heading(ui, "Výchozí aplikace ve Windows");
                ui.label("Zaregistrujte podporované formáty; výchozí aplikaci vyberete v nastavení Windows.");
                let defaults = ui.button("Nastavit jako výchozí prohlížeč obrázků…");
                panel_focus_item(ui, &defaults, false);
                #[cfg(not(test))]
                if defaults.clicked() {
                    self.status = match crate::windows::register()
                        .and_then(|()| crate::windows::open_default_apps())
                    {
                        Ok(()) => "Vyberte výchozí aplikaci v Nastavení Windows.".into(),
                        Err(e) => e.to_string(),
                    };
                }
            });
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, "Mazání fotografií");
                let delete_checkbox = settings_checkbox(
                    ui,
                    &mut self.config.delete_permanently,
                    "Mazat trvale (bez koše)",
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
                ui.add(egui::Label::new("Smazání odstraní fotku bez dotazu. Po dobu 10 sekund ji lze vrátit tlačítkem Zpět; pak se přesune do koše, nebo smaže trvale podle této volby. Pokud koš není dostupný, trvalé smazání čeká 30 sekund.").wrap());
            });
        }
        if category == 2 {
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, "Technická podpora");
                let enabled_changed = settings_checkbox(
                    ui,
                    &mut self.config.support_logging,
                    "Ukládat diagnostický protokol",
                )
                .changed();
                settings_checkbox_description(
                    ui,
                    "Ukládá chyby a časování do denních souborů (UTC). Při aktivním protokolu zůstávají poslední tři dny. Soubory zůstávají v počítači a podpoře je můžete poslat ručně.",
                );
                let names_changed = settings_checkbox(
                    ui,
                    &mut self.config.support_log_photo_names,
                    "Přidávat do protokolu názvy fotografií",
                )
                .changed();
                settings_checkbox_description(
                    ui,
                    "Při zapnutém protokolu přidá názvy s příponou. Vynechává celé cesty a názvy z chráněných složek.",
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
                        "Do složky protokolů nelze zapisovat.",
                    );
                }
                #[cfg(windows)]
                {
                    ui.add_space(
                        (crate::ui_design::group_gap(ui) - ui.spacing().item_spacing.y).max(0.0),
                    );
                    let open = ui.button("Otevřít složku protokolů");
                    panel_focus_item(ui, &open, false);
                    if open.clicked() {
                        let path = crate::support_log::directory();
                        self.status = std::fs::create_dir_all(&path)
                            .and_then(|()| {
                                std::process::Command::new("explorer.exe").arg(path).spawn()
                            })
                            .err()
                            .map(|error| format!("Složku protokolů nelze otevřít: {error}"))
                            .unwrap_or_default();
                    }
                }
            });
        }
        if category == 4 {
            self.shortcut_settings(ui);
        }
        if category == 3 {
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, "Soukromý režim");
                if self.config.privacy.pin_hash.is_none() || self.change_pin && self.unlocked {
                    let changing = self.config.privacy.pin_hash.is_some();
                    ui.label(if changing {
                        "Zadejte nový PIN (alespoň 4 číslice)."
                    } else {
                        "Nejprve nastavte záložní PIN (alespoň 4 číslice)."
                    });
                    ui.label("Nový PIN");
                    let pin = ui.add(crate::widgets::text_input(
                        egui::TextEdit::singleline(&mut self.pin)
                            .desired_width(ui.available_width())
                            .password(true)
                            .hint_text("Nový PIN"),
                    ));
                    panel_focus_item(ui, &pin, true);
                    if pin.changed() {
                        self.pin_error = None;
                        self.pin_confirm_error = None;
                    }
                    privacy_field_error(ui, &pin, &self.pin_error);
                    ui.label("PIN znovu");
                    let confirmation = ui.add(crate::widgets::text_input(
                        egui::TextEdit::singleline(&mut self.pin_confirm)
                            .desired_width(ui.available_width())
                            .password(true)
                            .hint_text("PIN znovu"),
                    ));
                    panel_focus_item(ui, &confirmation, true);
                    if confirmation.changed() {
                        self.pin_confirm_error = None;
                    }
                    privacy_field_error(ui, &confirmation, &self.pin_confirm_error);
                    ui.horizontal(|ui| {
                        let submit = ui.button(if changing {
                            "Uložit nový PIN"
                        } else {
                            "Nastavit PIN"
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
                            let cancel = ui.button("Zrušit");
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
                    let change = ui.button("Změnit PIN…");
                    panel_focus_item(ui, &change, false);
                    if change.clicked() {
                        self.change_pin = true;
                        self.pin.clear();
                        self.pin_confirm.clear();
                    }
                    if settings_checkbox(
                        ui,
                        &mut self.config.privacy.use_windows_hello,
                        "Odemknout nejdřív přes Windows Hello",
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
                        "Zamknout nyní".to_owned()
                    } else {
                        format!("Zamknout nyní · {keys}")
                    };
                    let lock = ui.button(lock_label);
                    panel_focus_item(ui, &lock, false);
                    if lock.clicked() {
                        self.lock();
                    }
                } else {
                    ui.label("Soukromý režim je zamčený.");
                }
                ui.label("Ochrana platí uvnitř ATomImageViewer. Nešifruje soubory ani nenahrazuje oprávnění Windows.");
            });
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, "Zapamatování odemčení");
                ui.add_enabled_ui(
                    self.unlocked && self.config.privacy.pin_hash.is_some() && cfg!(windows),
                    |ui| {
                        let mut remember = self.config.privacy.session_minutes > 0;
                        if settings_checkbox(ui, &mut remember, "Zůstat odemčený i mezi spuštěními")
                            .changed()
                        {
                            self.config.privacy.session_minutes = if remember { 10 } else { 0 };
                            self.save();
                        }
                        if remember {
                            ui.add_space(ui.spacing().item_spacing.y);
                            ui.label("Doba od posledního ověření");
                            let previous = self.config.privacy.session_minutes;
                            let selected = crate::privacy_session::DURATIONS
                                .iter()
                                .find(|(m, _)| *m == previous)
                                .map_or("Vyberte dobu", |(_, label)| *label);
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
                ui.label(RichText::new("Čas běží od ověření PINem nebo Windows Hello a neprodlužuje se spuštěním aplikace. Po vypršení se soukromé složky zamknou i v otevřeném okně. Ruční zamčení zneplatní uložené odemčení.").weak());
                if !self.unlocked {
                    ui.label(RichText::new("Pro změnu nejprve odemkněte soukromý režim.").weak());
                }
                if let Some(error) = self.privacy_session.error() {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
            });
            Self::settings_card(ui, |ui| {
                Self::settings_card_heading(ui, "Chráněné složky");
                if self.config.privacy.pin_hash.is_none() {
                    ui.label("Pro přidání chráněných složek nejprve nastavte PIN.");
                } else if self.unlocked {
                    ui.label("Úplná cesta ke složce");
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
                                        .hint_text("Úplná cesta ke složce"),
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
                        egui::Button::new("Přidat chráněnou složku"),
                    );
                    panel_focus_item(ui, &add_private, false);
                    if add_private.clicked() {
                        self.validate_private_directory();
                    }
                    if pending {
                        ui.spinner();
                        ui.label("Ověřování složky…");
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
                            let response =
                                crate::widgets::remove_button(ui, "Odebrat z chráněných složek");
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
                        self.config.privacy.protected_folders.remove(i);
                        self.save();
                    }
                    self.sync_unlocked_privacy_policy();
                } else {
                    ui.label("Seznam chráněných složek je skrytý.");
                    let unlock = ui.button("Odemknout pro úpravy");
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
        Self::settings_card_heading(ui, "Klávesové zkratky");
        ui.label(RichText::new("Tab a F6 (také se Shiftem) slouží k navigaci rozhraní a nelze je přiřadit příkazům.").color(ui.visuals().weak_text_color()));
        ui.add_space(ui.spacing().item_spacing.y);
        ui.horizontal(|ui| {
            let search_width = (ui.available_width() - 42.0).max(20.0);
            let search = ui.add_sized(
                [search_width, 32.0],
                crate::widgets::text_input(
                    egui::TextEdit::singleline(&mut query).hint_text("Hledat akci nebo zkratku…"),
                ),
            );
            panel_focus_item(ui, &search, true);
            let reset = focus_icon_button(
                ui,
                Icon::Reset,
                "",
                "Obnovit všechny výchozí zkratky",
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
                RichText::new(*group)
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
                                        format!("Změnit zkratku {name} pro {}", action.label()),
                                    )
                                });
                                if response
                                    .on_hover_text("Změnit klávesovou zkratku")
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
                                    &format!("Odebrat zkratku {name} pro {}", action.label()),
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
                                                &format!(
                                                    "Obnovit výchozí zkratky: {}",
                                                    action.label()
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
                                                &format!("Přidat zkratku pro {}", action.label()),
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
                                        &format!("Obnovit výchozí zkratky: {}", action.label()),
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
                                        &format!("Přidat zkratku pro {}", action.label()),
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
                                format!("Výchozí zkratky nelze obnovit: {error}"),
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
                                        Some(binding) => {
                                            format!("Zachyceno: {}", binding.display())
                                        }
                                        None => "Stiskněte novou kombinaci…".to_owned(),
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
                                                egui::Button::new("Použít"),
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
                                                egui::Button::new("Zaznamenat znovu"),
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
                                        if ui.button("Zrušit").clicked() {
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
            ui.label("Žádná akce ani zkratka neodpovídá hledání.");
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
                    if crate::widgets::dialog_header(ui, id, "Obnovit výchozí zkratky?").clicked()
                    {
                        decision = Some(false);
                    }
                    match target {
                        Some(action) => {
                            ui.label(format!("Obnovit výchozí zkratky pro {}?", action.label()));
                        }
                        None => {
                            ui.label("Obnovit všechny klávesové zkratky na výchozí hodnoty?");
                        }
                    }
                    crate::widgets::dialog_footer(ui, |ui| {
                        let cancel = ui.button("Zrušit");
                        let confirm = ui.button("Obnovit");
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

                ui.heading("Přehrávání");
                if settings_checkbox(ui, &mut self.config.slideshow_repeat, "Opakovat prezentaci")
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
                        (SlideshowMode::Manual, "Ručně"),
                        (SlideshowMode::Automatic, "Automaticky"),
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
        let rows: Vec<_> = self
            .config
            .slideshow_sources
            .iter()
            .map(|s| {
                self.source_progress
                    .iter()
                    .find(|p| same_folder(&s.root, &p.root))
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
        ui.label(
            RichText::new(format!(
                "Pozice: {}/{} · Zbývá: {} fotek",
                crate::number_format::integer(position),
                crate::number_format::integer(count),
                crate::number_format::integer(remaining)
            ))
            .color(crate::theme::accent_text(ui.ctx())),
        );
        if unknown > 0 {
            ui.label(format!(
                "Nezjištěné zdroje: {}. Souhrn zahrnuje jen známé indexy.",
                crate::number_format::integer(unknown as u64)
            ));
        }
        if let Some(p) = &self.path
            && let Some(parent) = p.parent()
        {
            ui.label(format!("Aktivní složka: {}", display_path(parent)));
        }
        ui.add_space(crate::ui_design::group_gap(ui));
        ui.separator();
        ui.add_space(ui.spacing().item_spacing.y);
        let add_folder = ui.button("Přidat složku…");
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
            ui.label("Přidejte složku pro prezentaci.");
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
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique(("slideshow-source-inner", i)), ui.max_rect()));

                    ui.horizontal(|ui| {
                        let header_height = source_header_height(ui);
                        ui.spacing_mut().interact_size.y = header_height;
                        let enabled = ui.scope(|ui| {
                            let contrast = ui.visuals().text_color();
                            ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::new(1.5, contrast);
                            ui.visuals_mut().selection.bg_fill = crate::theme::accent(ui.ctx());
                            crate::widgets::checkbox_sized(ui, &mut source.enabled, "", [26.0, header_height])
                        }).inner.on_hover_text("Zapnout nebo vypnout zdroj");
                        panel_focus_item(ui, &enabled, false);
                        changed |= enabled.changed();
                        let full_path = display_path(&source.root);
                        let title_width = (ui.available_width() - 32.0 - ui.spacing().item_spacing.x).max(1.0);
                        source_title(ui, &full_path, title_width, header_height);
                        let menu_response = ui.add(egui::Button::new("").min_size(egui::vec2(32.0, header_height)).wrap_mode(egui::TextWrapMode::Extend));
                        #[cfg(test)]
                        ui.ctx().data_mut(|data| data.insert_temp(egui::Id::unique(("test-source-menu", i)), menu_response.id));
                        crate::menu_navigation::popup(&menu_response, None, |ui, menu| {
                            if source.order == SlideshowOrder::Random && menu.item(ui.button("Zamíchat")).clicked() {
                                orders.push((source.clone(), true));
                                ui.close();
                            }
                            if menu.item(ui.button("Od začátku")).on_hover_text("Vynuluje uloženou pozici této složky bez změny pořadí. Příští výběr začne první položkou; právě otevřený samostatný index zobrazí první fotku hned.").clicked() {
                                reset = Some(source.root.clone());
                                ui.close();
                            }
                            if menu.item(ui.button("Přeskenovat složku")).on_hover_text("Pozastaví současnou prezentaci a otevře tuto složku").clicked() {
                                rescan = Some(source.root.clone());
                                ui.close();
                            }
                            if menu.item(ui.button("Odebrat")).clicked() {
                                remove = Some(i);
                                ui.close();
                            }
                        });
                        panel_focus_item(ui, &menu_response, false);
                        for offset in [-5.0, 0.0, 5.0] {
                            ui.painter().circle_filled(menu_response.rect.center() + egui::vec2(0.0, offset), 1.5, ui.visuals().text_color());
                        }
                    });
                    let shuffling = self.pending_shuffles.iter().any(|(root, _)| same_folder(root, &source.root));
                    let preparing = self.pending_source_indexes.iter().any(|pending| same_folder(&pending.root, &source.root));
                    let status = if shuffling { "Probíhá míchání…".to_owned() } else if preparing {
                        "Připravuji index…".to_owned()
                    } else { match rows[i].as_ref() {
                        Some(row) if row.total.is_some() => format!("Pozice v indexu: {}/{} · Zbývá: {} fotek", crate::number_format::integer(row.display_position()), crate::number_format::integer(row.total.unwrap()), crate::number_format::integer(row.remaining().unwrap_or(0))),
                        Some(_) => "Index není připravený nebo dostupný".into(),
                        None => "Zjišťování počtu fotografií…".into(),
                    }};
                    ui.add(egui::Label::new(status).truncate());
                    let fraction = rows[i].as_ref().and_then(|row| row.total.map(|count| {
                        if count == 0 { 0.0 } else { row.position as f32 / count as f32 }
                    })).unwrap_or(0.0);
                    ui.add(egui::ProgressBar::new(fraction).desired_width(ui.available_width()).desired_height(5.0));
                    let scale = (egui::TextStyle::Button.resolve(ui.style()).size / 14.0).max(1.0);
                    let row_height = (32.0 * scale).max(32.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.allocate_ui_with_layout(egui::vec2(170.0 * scale, row_height), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.label("Váha:");
                        let weight = ui.add(egui::DragValue::new(&mut source.weight).range(0..=1000));
                        panel_focus_item(ui, &weight, true);
                        changed |= weight.changed();
                        let percent = if source.enabled && total > 0 { 100.0 * source.weight as f64 / total as f64 } else { 0.0 };
                        ui.label(format!("{percent:.1} %"));
                        });
                        ui.allocate_ui_with_layout(egui::vec2(270.0 * scale, row_height), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let previous = (source.order, source.descending);
                        ui.spacing_mut().interact_size.y=32.0;
                        ui.label("Řazení:");
                        let order = crate::menu_navigation::combo(ui, ("source_order", i), egui::ComboBox::from_id_salt(("source_order", i)).selected_text(source.order.label()), |ui, menu| {
                            for order in SlideshowOrder::ALL { menu.item(ui.selectable_value(&mut source.order, order, order.label())); }
                        });
                        panel_focus_item(ui, &order.response, false);
                        let can_descend = !matches!(source.order, SlideshowOrder::Stored | SlideshowOrder::Random | SlideshowOrder::Favorites);
                        if previous.0 != source.order && !can_descend { source.descending = false; }
                        let direction = ui.add_enabled_ui(can_descend, |ui| source_direction_button(ui, source.descending)).inner;
                        panel_focus_item(ui, &direction, false);
                        if direction.clicked() {
                            source.descending = !source.descending;
                        }
                        if previous != (source.order, source.descending) { orders.push((source.clone(), false)); }
                        });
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
            ui.label("Zaškrtněte alespoň jednu složku a nastavte jí nenulovou váhu.");
        }
        panel_focus_region(ui.ctx(), 0);
        let include_exif = crate::widgets::checkbox(
            ui,
            &mut self.include_exif,
            "Nový sken: číst EXIF data pořízení (pomalejší)",
        );
        panel_focus_item(ui, &include_exif, false);
        let cancel_scan = ui.button("Zrušit probíhající sken");
        panel_focus_item(ui, &cancel_scan, false);
        if cancel_scan.clicked() {
            self.library.cancel.store(true, Ordering::Relaxed);
        }
    }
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

fn middle_ellipsize_path(ui: &egui::Ui, path: &str, width: f32, font: &egui::FontId) -> String {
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
        .layout_no_wrap("Hotovo".to_owned(), font, ui.visuals().text_color())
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
                ui.button("Zavřít")
            } else {
                slideshow_play_button(ui, playing)
            };
            panel_focus_item(ui, &response, false);
            clicked = response.clicked();
            button_rect = response.rect;
            let message = if !status.is_empty() {
                status
            } else if settings {
                "Změny se ukládají automaticky."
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
    let label = if playing {
        "     Pozastavit"
    } else {
        "     Spustit prezentaci"
    };
    let response = ui
        .add_sized(
            [128.0, 36.0],
            egui::Button::new(
                RichText::new(label)
                    .strong()
                    .color(crate::theme::on_accent(ui.ctx())),
            )
            .fill(crate::theme::accent(ui.ctx())),
        )
        .on_hover_text("Přehrávat vybrané zdroje");
    let center = egui::pos2(response.rect.left() + 19.0, response.rect.center().y);
    let color = crate::theme::on_accent(ui.ctx());
    if playing {
        for x in [-3.0, 3.0] {
            ui.painter().rect_filled(
                egui::Rect::from_center_size(center + egui::vec2(x, 0.0), egui::vec2(3.0, 12.0)),
                1.0,
                color,
            );
        }
    } else {
        ui.painter().add(egui::Shape::convex_polygon(
            vec![
                center + egui::vec2(-4.0, -7.0),
                center + egui::vec2(7.0, 0.0),
                center + egui::vec2(-4.0, 7.0),
            ],
            color,
            egui::Stroke::NONE,
        ));
    }
    response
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
        for category in 0..7 {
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
