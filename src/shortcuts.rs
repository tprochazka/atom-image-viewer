//! Serializable shortcut definitions shared by the viewer and settings editor.
use crate::localization::{format as trf, text as tr};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Action {
    Close,
    Fullscreen,
    OpenImage,
    OpenFolder,
    Lock,
    FolderPanel,
    Overlay,
    Gallery,
    Settings,
    Help,
    SlideshowSettings,
    PhotoInfo,
    TogglePlayback,
    PlaybackFaster,
    PlaybackSlower,
    Previous,
    Next,
    First,
    Last,
    Fit,
    ActualSize,
    CycleImageScale,
    ZoomIn,
    ZoomOut,
    PanLeft,
    PanRight,
    PanUp,
    PanDown,
    Favorite,
    Rename,
    Move,
    Delete,
    UndoDelete,
    Copy,
    RotateClockwise,
    RotateCounterclockwise,
    Crop,
    GalleryUp,
    GalleryDown,
    GalleryNames,
    GalleryRecursive,
    Activate,
    FolderSearch,
    ParentFolder,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Binding {
    pub key: String,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}
pub type Overrides = BTreeMap<Action, Vec<Binding>>;
impl Action {
    pub const ALL: [Action; 44] = [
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
        Action::SlideshowSettings,
        Action::PhotoInfo,
        Action::TogglePlayback,
        Action::PlaybackFaster,
        Action::PlaybackSlower,
        Action::Previous,
        Action::Next,
        Action::First,
        Action::Last,
        Action::Fit,
        Action::ActualSize,
        Action::CycleImageScale,
        Action::ZoomIn,
        Action::ZoomOut,
        Action::PanLeft,
        Action::PanRight,
        Action::PanUp,
        Action::PanDown,
        Action::Favorite,
        Action::Rename,
        Action::Move,
        Action::Delete,
        Action::UndoDelete,
        Action::Copy,
        Action::RotateClockwise,
        Action::RotateCounterclockwise,
        Action::Crop,
        Action::GalleryUp,
        Action::GalleryDown,
        Action::GalleryNames,
        Action::GalleryRecursive,
        Action::Activate,
        Action::FolderSearch,
        Action::ParentFolder,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Close => tr("close"),
            Self::Fullscreen => tr("full-screen"),
            Self::OpenImage => tr("open-image"),
            Self::OpenFolder => tr("open-folder"),
            Self::Lock => tr("lock"),
            Self::FolderPanel => tr("folder-sidebar"),
            Self::Overlay => tr("toggle-controls"),
            Self::Gallery => tr("gallery"),
            Self::Settings => tr("settings"),
            Self::Help => tr("keyboard-shortcuts"),
            Self::SlideshowSettings => tr("slideshow-settings"),
            Self::PhotoInfo => tr("photo-information"),
            Self::TogglePlayback => tr("start-pause-slideshow"),
            Self::PlaybackFaster => tr("speed-up-playback"),
            Self::PlaybackSlower => tr("slow-down-playback"),
            Self::Previous => tr("previous"),
            Self::Next => tr("next"),
            Self::First => tr("first"),
            Self::Last => tr("last"),
            Self::Fit => tr("fit"),
            Self::ActualSize => tr("actual-size"),
            Self::CycleImageScale => tr("cycle-fit-mode"),
            Self::ZoomIn => tr("zoom-in"),
            Self::ZoomOut => tr("zoom-out"),
            Self::PanLeft => tr("pan-image-left"),
            Self::PanRight => tr("pan-image-right"),
            Self::PanUp => tr("pan-image-up"),
            Self::PanDown => tr("pan-image-down"),
            Self::Favorite => tr("favorites"),
            Self::Rename => tr("rename"),
            Self::Move => tr("move"),
            Self::Delete => tr("delete"),
            Self::UndoDelete => tr("undo-deletion"),
            Self::Copy => tr("copy"),
            Self::RotateClockwise => tr("rotate-clockwise"),
            Self::RotateCounterclockwise => tr("rotate-counterclockwise"),
            Self::Crop => tr("crop"),
            Self::GalleryUp => tr("gallery-up"),
            Self::GalleryDown => tr("gallery-down"),
            Self::GalleryNames => tr("show-filenames"),
            Self::GalleryRecursive => tr("include-subfolders"),
            Self::Activate => tr("confirm"),
            Self::FolderSearch => tr("find-folder"),
            Self::ParentFolder => tr("parent-folder"),
        }
    }
    pub fn default_bindings(self) -> Vec<Binding> {
        match self {
            Self::Close => vec![Binding {
                key: "Escape".into(),
                ctrl: false,
                shift: false,
                alt: false,
            }],
            Self::Fullscreen => vec![
                Binding {
                    key: "F11".into(),
                    ..Default::default()
                },
                Binding {
                    key: "Enter".into(),
                    alt: true,
                    ..Default::default()
                },
            ],
            Self::OpenImage => vec![Binding {
                key: "O".into(),
                ctrl: true,
                shift: false,
                alt: false,
            }],
            Self::OpenFolder => vec![Binding {
                key: "O".into(),
                ctrl: true,
                shift: true,
                alt: false,
            }],
            Self::Lock => vec![Binding {
                key: "L".into(),
                ctrl: true,
                shift: false,
                alt: false,
            }],
            Self::FolderPanel => vec![
                Binding {
                    key: "B".into(),
                    ctrl: true,
                    shift: false,
                    alt: false,
                },
                Binding {
                    key: "F4".into(),
                    ctrl: false,
                    shift: false,
                    alt: false,
                },
            ],
            Self::Overlay => vec![Binding {
                key: "H".into(),
                ctrl: false,
                shift: false,
                alt: false,
            }],
            Self::Gallery => vec![Binding {
                key: "G".into(),
                ctrl: false,
                shift: false,
                alt: false,
            }],
            Self::Settings => vec![Binding {
                key: "Comma".into(),
                ctrl: true,
                shift: false,
                alt: false,
            }],
            Self::Help => vec![Binding {
                key: "F1".into(),
                ctrl: false,
                shift: false,
                alt: false,
            }],
            Self::SlideshowSettings => vec![Binding {
                key: "S".into(),
                ctrl: false,
                shift: false,
                alt: false,
            }],
            Self::PhotoInfo => vec![Binding {
                key: "I".into(),
                ctrl: false,
                shift: false,
                alt: false,
            }],
            Self::TogglePlayback => vec![Binding {
                key: "Space".into(),
                ctrl: false,
                shift: false,
                alt: false,
            }],
            Self::PlaybackFaster | Self::PlaybackSlower => vec![Binding {
                key: if self == Self::PlaybackFaster {
                    "Plus"
                } else {
                    "Minus"
                }
                .into(),
                ctrl: true,
                ..Binding::default()
            }],
            Self::Previous => vec![
                Binding {
                    key: "Left".into(),
                    ctrl: false,
                    shift: false,
                    alt: false,
                },
                Binding {
                    key: "PageUp".into(),
                    ctrl: false,
                    shift: false,
                    alt: false,
                },
            ],
            Self::Next => vec![
                Binding {
                    key: "Right".into(),
                    ctrl: false,
                    shift: false,
                    alt: false,
                },
                Binding {
                    key: "PageDown".into(),
                    ctrl: false,
                    shift: false,
                    alt: false,
                },
            ],
            Self::First => vec![Binding {
                key: "Home".into(),
                ctrl: false,
                shift: false,
                alt: false,
            }],
            Self::Last => vec![Binding {
                key: "End".into(),
                ctrl: false,
                shift: false,
                alt: false,
            }],
            Self::CycleImageScale => vec![
                Binding {
                    key: "NumMultiply".into(),
                    ..Binding::default()
                },
                Binding {
                    key: "V".into(),
                    ..Binding::default()
                },
            ],
            Self::Fit => vec![Binding {
                key: "0".into(),
                ..Binding::default()
            }],
            Self::ActualSize => vec![Binding {
                key: "1".into(),
                ctrl: false,
                shift: false,
                alt: false,
            }],
            Self::ZoomIn => vec![Binding {
                key: "Plus".into(),
                ctrl: false,
                shift: false,
                alt: false,
            }],
            Self::ZoomOut => vec![Binding {
                key: "Minus".into(),
                ctrl: false,
                shift: false,
                alt: false,
            }],
            Self::PanLeft | Self::PanRight | Self::PanUp | Self::PanDown => {
                let key = match self {
                    Self::PanLeft => "Left",
                    Self::PanRight => "Right",
                    Self::PanUp => "Up",
                    Self::PanDown => "Down",
                    _ => unreachable!(),
                };
                vec![
                    Binding {
                        key: key.into(),
                        ctrl: true,
                        ..Binding::default()
                    },
                    Binding {
                        key: key.into(),
                        shift: true,
                        ..Binding::default()
                    },
                ]
            }
            Self::Favorite => vec![Binding {
                key: "F".into(),
                ctrl: false,
                shift: false,
                alt: false,
            }],
            Self::Rename => vec![Binding {
                key: "F2".into(),
                ctrl: false,
                shift: false,
                alt: false,
            }],
            Self::Move => vec![Binding {
                key: "M".into(),
                ctrl: false,
                shift: false,
                alt: false,
            }],
            Self::Delete => vec![Binding {
                key: "Delete".into(),
                ctrl: false,
                shift: false,
                alt: false,
            }],
            Self::UndoDelete => vec![Binding {
                key: "Z".into(),
                ctrl: true,
                shift: false,
                alt: false,
            }],
            Self::Copy => vec![Binding {
                key: "C".into(),
                ctrl: true,
                shift: false,
                alt: false,
            }],
            Self::RotateClockwise => vec![Binding {
                key: "R".into(),
                ctrl: false,
                shift: false,
                alt: false,
            }],
            Self::RotateCounterclockwise => vec![Binding {
                key: "R".into(),
                ctrl: false,
                shift: true,
                alt: false,
            }],
            Self::Crop => vec![Binding {
                key: "C".into(),
                ctrl: false,
                shift: false,
                alt: false,
            }],
            Self::GalleryUp => vec![Binding {
                key: "Up".into(),
                ctrl: false,
                shift: false,
                alt: false,
            }],
            Self::GalleryDown => vec![Binding {
                key: "Down".into(),
                ctrl: false,
                shift: false,
                alt: false,
            }],
            Self::GalleryNames => vec![Binding {
                key: "N".into(),
                ..Default::default()
            }],
            Self::GalleryRecursive => vec![Binding {
                key: "P".into(),
                ..Default::default()
            }],
            Self::Activate => vec![Binding {
                key: "Enter".into(),
                ctrl: false,
                shift: false,
                alt: false,
            }],
            Self::FolderSearch => vec![Binding {
                key: "Slash".into(),
                ctrl: false,
                shift: false,
                alt: false,
            }],
            Self::ParentFolder => vec![Binding {
                key: "Backspace".into(),
                ..Default::default()
            }],
        }
    }
}
pub fn default_bindings(action: Action) -> Vec<Binding> {
    action.default_bindings()
}
pub fn bindings(map: &Overrides, action: &Action) -> Vec<Binding> {
    if let Some(assigned) = map.get(action) {
        return assigned.clone();
    }
    let mut defaults = action.default_bindings();
    if matches!(
        action,
        Action::Fullscreen
            | Action::PanLeft
            | Action::PanRight
            | Action::PanUp
            | Action::PanDown
            | Action::CycleImageScale
            | Action::PlaybackFaster
            | Action::PlaybackSlower
            | Action::GalleryNames
            | Action::GalleryRecursive
    ) {
        defaults.retain(|candidate| {
            let candidate = normalized(candidate);
            !map.iter()
                .filter(|(other, _)| *other != action)
                .flat_map(|(_, values)| values)
                .filter_map(normalized)
                .any(|other| Some(other) == candidate)
        });
    }
    defaults
}
/// Restoring one action must not steal a default key reassigned to another.
pub fn reset_action(map: &mut Overrides, action: Action) -> Result<(), String> {
    let mut proposed = map.clone();
    proposed.insert(action, Vec::new());
    for binding in action.default_bindings() {
        validate_assignment(&proposed, action, &binding)?;
        proposed.get_mut(&action).unwrap().push(binding);
    }
    map.remove(&action);
    Ok(())
}
impl Binding {
    pub fn display(&self) -> String {
        let key = match self.key.as_str() {
            "Escape" => "Esc",
            "NumMultiply" => "Num *",
            "Comma" => ",",
            "Plus" => "+",
            "Minus" => "−",
            "Slash" => "/",
            "Left" => tr("left"),
            "Right" => tr("right"),
            "Up" => tr("up"),
            "Down" => tr("down"),
            "Space" => tr("space"),
            other => other,
        };
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push(if cfg!(target_os = "macos") {
                "Cmd"
            } else {
                "Ctrl"
            });
        }
        if self.shift {
            parts.push("Shift");
        }
        if self.alt {
            parts.push(if cfg!(target_os = "macos") {
                "Option"
            } else {
                "Alt"
            });
        }
        parts.push(key);
        parts.join("+")
    }
    #[cfg(feature = "gui")]
    pub fn from_event(event: &eframe::egui::Event) -> Option<Self> {
        from_event(event)
    }
}
#[cfg(feature = "gui")]
fn canonical_key(name: &str) -> Option<String> {
    use eframe::egui::Key;
    if name == "NumMultiply" {
        return Some(name.to_owned());
    }
    let key = Key::from_name(name)?;
    if matches!(
        key,
        Key::ShiftLeft
            | Key::ShiftRight
            | Key::ControlLeft
            | Key::ControlRight
            | Key::AltLeft
            | Key::AltRight
            | Key::SuperLeft
            | Key::SuperRight
    ) {
        return None;
    }
    Some(key.name().to_owned())
}
#[cfg(not(feature = "gui"))]
fn canonical_key(name: &str) -> Option<String> {
    let known = [
        "NumMultiply",
        "Escape",
        "Tab",
        "Backspace",
        "Enter",
        "Insert",
        "Delete",
        "Home",
        "End",
        "PageUp",
        "PageDown",
        "Space",
        "Comma",
        "Plus",
        "Minus",
        "Slash",
        "Left",
        "Right",
        "Up",
        "Down",
        "Period",
        "Equals",
        "Semicolon",
        "Backslash",
        "Quote",
    ];
    (known.contains(&name)
        || (name.len() == 1 && name.as_bytes()[0].is_ascii_uppercase())
        || (name.len() == 1 && name.as_bytes()[0].is_ascii_digit())
        || name
            .strip_prefix('F')
            .and_then(|n| n.parse::<u8>().ok())
            .is_some_and(|n| (1..=35).contains(&n)))
    .then(|| name.to_owned())
}
fn normalized(binding: &Binding) -> Option<Binding> {
    let key = canonical_key(&binding.key)?;
    Some(Binding {
        shift: if key == "Plus" || key == "Minus" {
            false
        } else {
            binding.shift
        },
        key,
        ctrl: binding.ctrl,
        alt: binding.alt,
    })
}
/// Whether a user override explicitly assigns this unmodified key to any action.
pub fn explicitly_claims(map: &Overrides, key: &str) -> bool {
    let candidate = normalized(&Binding {
        key: key.to_owned(),
        ..Default::default()
    });
    candidate.is_some_and(|candidate| {
        map.values()
            .flatten()
            .filter_map(normalized)
            .any(|binding| binding == candidate)
    })
}
pub fn validate_assignment(
    map: &Overrides,
    action: Action,
    candidate: &Binding,
) -> Result<(), String> {
    let binding =
        normalized(candidate).ok_or_else(|| tr("invalid-or-unsupported-key").to_owned())?;
    if binding.key == "F4" && binding.alt {
        return Err(tr("alt-f4-is-reserved-by-the-system").into());
    }
    if !binding.ctrl && !binding.alt && matches!(binding.key.as_str(), "F6" | "Tab") {
        return Err(tr("tab-and-f6-with-or-without-shift-are").into());
    }
    for other in Action::ALL {
        if bindings(map, &other)
            .iter()
            .filter_map(normalized)
            .any(|existing| existing == binding)
        {
            return Err(if other == action {
                trf(
                    "this-shortcut-is-already-assigned",
                    &[("a", (other.label()).to_string())],
                )
            } else {
                trf("shortcut-in-use-by", &[("a", (other.label()).to_string())])
            });
        }
    }
    Ok(())
}
#[cfg(feature = "gui")]
pub fn from_event(event: &eframe::egui::Event) -> Option<Binding> {
    use eframe::egui::{Event, Key};
    // egui-winit sends a semantic event for the platform copy shortcut.
    if matches!(event, Event::Copy) {
        return Some(Binding {
            key: Key::C.name().to_owned(),
            ctrl: true,
            ..Binding::default()
        });
    }
    let Event::Key {
        key,
        pressed: true,
        modifiers,
        ..
    } = event
    else {
        return None;
    };
    // The stored Ctrl field represents the primary shortcut modifier on each platform.
    if (modifiers.mac_cmd && (!cfg!(target_os = "macos") || modifiers.ctrl))
        || matches!(
            key,
            Key::ShiftLeft
                | Key::ShiftRight
                | Key::ControlLeft
                | Key::ControlRight
                | Key::AltLeft
                | Key::AltRight
                | Key::SuperLeft
                | Key::SuperRight
        )
    {
        return None;
    }
    normalized(&Binding {
        key: key.name().to_owned(),
        ctrl: modifiers.ctrl || modifiers.command,
        shift: modifiers.shift,
        alt: modifiers.alt,
    })
}

#[cfg(feature = "gui")]
pub(crate) fn binding_matches_event(binding: &Binding, event: &eframe::egui::Event) -> bool {
    normalized(binding)
        .zip(from_event(event))
        .is_some_and(|(a, b)| a == b)
}
/// Native keys absent from egui's key enum, forwarded once per UI frame.
#[cfg(feature = "gui")]
#[derive(Clone, Debug)]
pub(crate) struct NativeShortcut {
    pub binding: Binding,
    pub repeat: bool,
}

#[cfg(feature = "gui")]
fn native_id() -> eframe::egui::Id {
    eframe::egui::Id::unique("native-shortcut-events")
}

#[cfg(feature = "gui")]
pub(crate) fn publish_native(ctx: &eframe::egui::Context, events: Vec<NativeShortcut>) {
    ctx.data_mut(|data| data.insert_temp(native_id(), events));
}

#[cfg(feature = "gui")]
pub(crate) fn native_pending(ctx: &eframe::egui::Context) -> bool {
    ctx.data_mut(|data| {
        !data
            .get_temp_mut_or_default::<Vec<NativeShortcut>>(native_id())
            .is_empty()
    })
}

#[cfg(feature = "gui")]
pub(crate) fn take_native_matching(
    ctx: &eframe::egui::Context,
    bindings: &[Binding],
) -> Option<Binding> {
    let available: Vec<_> = bindings.iter().filter_map(normalized).collect();
    ctx.data_mut(|data| {
        let events = data.get_temp_mut_or_default::<Vec<NativeShortcut>>(native_id());
        let index = events.iter().position(|event| {
            normalized(&event.binding).is_some_and(|binding| available.contains(&binding))
        })?;
        Some(events.remove(index).binding)
    })
}

#[cfg(feature = "gui")]
pub(crate) fn take_native_capture(ctx: &eframe::egui::Context) -> Option<Binding> {
    ctx.data_mut(|data| {
        let events = data.get_temp_mut_or_default::<Vec<NativeShortcut>>(native_id());
        events.retain(|event| !event.repeat);
        (!events.is_empty()).then(|| events.remove(0).binding)
    })
}

#[cfg(feature = "gui")]
pub fn publish(ctx: &eframe::egui::Context, overrides: &Overrides) {
    ctx.data_mut(|data| {
        data.insert_temp(
            eframe::egui::Id::unique("shortcut-overrides"),
            overrides.clone(),
        )
    });
}
#[cfg(feature = "gui")]
pub fn current(ctx: &eframe::egui::Context) -> Overrides {
    ctx.data_mut(|data| data.get_temp::<Overrides>(eframe::egui::Id::unique("shortcut-overrides")))
        .unwrap_or_default()
}
#[cfg(feature = "gui")]
pub fn consume(
    ctx: &eframe::egui::Context,
    map: &Overrides,
    action: Action,
    allow_repeat: bool,
) -> bool {
    consume_bindings(ctx, &bindings(map, &action), allow_repeat)
}

/// Consume a contextual subset of bindings through both native and egui input.
#[cfg(feature = "gui")]
pub(crate) fn consume_bindings(
    ctx: &eframe::egui::Context,
    bindings: &[Binding],
    allow_repeat: bool,
) -> bool {
    let mut available: Vec<_> = bindings.iter().filter_map(normalized).collect();
    let is_copy =
        |binding: &Binding| binding.key == "C" && binding.ctrl && !binding.shift && !binding.alt;
    if available.iter().any(is_copy)
        && ctx
            .with_plugin::<eframe::egui::text_selection::LabelSelectionState, _>(|selection| {
                selection.has_selection()
            })
            .unwrap_or(false)
    {
        // A selected label owns Ctrl+C just like a focused text input.
        available.retain(|binding| !is_copy(binding));
    }
    let native = ctx.data_mut(|data| {
        let events = data.get_temp_mut_or_default::<Vec<NativeShortcut>>(native_id());
        let index = events.iter().position(|event| {
            (allow_repeat || !event.repeat)
                && normalized(&event.binding).is_some_and(|binding| available.contains(&binding))
        });
        if let Some(index) = index {
            events.remove(index);
            true
        } else {
            false
        }
    });
    if native {
        return true;
    }
    ctx.input_mut(|input| {
        let index = input.events.iter().position(|event| {
            if let eframe::egui::Event::Key { repeat: true, .. } = event
                && !allow_repeat
            {
                return false;
            }
            from_event(event).is_some_and(|binding| available.contains(&binding))
        });
        if let Some(index) = index {
            input.events.remove(index);
            true
        } else {
            false
        }
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "gui")]
    #[test]
    fn copy_shortcut_leaves_selected_label_text_to_egui() {
        use eframe::egui::{self, Event, Modifiers, PointerButton};

        let ctx = egui::Context::default();
        let label = std::cell::Cell::new(egui::Rect::NOTHING);
        let mut photo_copies = 0;
        let mut frame = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400.0, 200.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    if consume(ui.ctx(), &Overrides::new(), Action::Copy, false) {
                        photo_copies += 1;
                    }
                    egui::CentralPanel::default().show(ui, |ui| {
                        label.set(ui.add(egui::Label::new("Selected").selectable(true)).rect);
                    });
                },
            );
            output.textures_delta.clear();
            output
        };
        let _ = frame(vec![]);
        let center = label.get().center();
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let _ = frame(vec![Event::PointerMoved(center)]);
        for _ in 0..2 {
            let _ = frame(vec![button(center, true)]);
            let _ = frame(vec![button(center, false)]);
        }
        let copied = frame(vec![Event::Copy]);
        assert!(
            copied.platform_output.commands.iter().any(|command| {
                matches!(command, egui::OutputCommand::CopyText(text) if text == "Selected")
            }),
            "{:?}",
            copied.platform_output.commands
        );
        ctx.with_plugin::<egui::text_selection::LabelSelectionState, _>(|selection| {
            selection.clear_selection();
        });
        let _ = frame(vec![Event::Copy]);
        assert_eq!(photo_copies, 1);
    }

    #[test]
    fn pan_defaults_defer_to_legacy_custom_assignments() {
        let ctrl_left = Binding {
            key: "Left".into(),
            ctrl: true,
            ..Binding::default()
        };
        let mut map = Overrides::new();
        assert!(bindings(&map, &Action::PanLeft).contains(&ctrl_left));
        assert!(validate_assignment(&map, Action::Favorite, &ctrl_left).is_err());
        map.insert(Action::Favorite, vec![ctrl_left.clone()]);
        assert!(!bindings(&map, &Action::PanLeft).contains(&ctrl_left));
        assert_eq!(bindings(&map, &Action::PanLeft).len(), 1);
        assert_eq!(bindings(&map, &Action::Favorite), vec![ctrl_left]);
    }

    #[test]
    fn playback_speed_defaults_yield_to_legacy_custom_bindings() {
        let mut map = Overrides::new();
        let binding = Binding {
            key: "Plus".into(),
            ctrl: true,
            ..Binding::default()
        };
        assert_eq!(
            bindings(&map, &Action::PlaybackFaster),
            vec![binding.clone()]
        );
        map.insert(Action::Favorite, vec![binding.clone()]);
        assert!(bindings(&map, &Action::PlaybackFaster).is_empty());
        map.insert(Action::PlaybackFaster, vec![binding.clone()]);
        assert_eq!(bindings(&map, &Action::PlaybackFaster), vec![binding]);
    }

    #[test]
    fn scale_cycle_defaults_respect_older_and_explicit_overrides() {
        let num = Binding {
            key: "NumMultiply".into(),
            ..Default::default()
        };
        let v = Binding {
            key: "V".into(),
            ..Default::default()
        };
        let zero = Binding {
            key: "0".into(),
            ..Default::default()
        };
        let one = Binding {
            key: "1".into(),
            ..Default::default()
        };
        let mut map = Overrides::new();
        assert_eq!(
            bindings(&map, &Action::CycleImageScale),
            vec![num.clone(), v.clone()]
        );
        assert_eq!(bindings(&map, &Action::Fit), vec![zero]);
        assert_eq!(bindings(&map, &Action::ActualSize), vec![one]);
        map.insert(Action::Fit, vec![num.clone()]);
        assert_eq!(bindings(&map, &Action::Fit), vec![num.clone()]);
        assert_eq!(bindings(&map, &Action::CycleImageScale), vec![v.clone()]);
        map.insert(Action::Help, vec![v]);
        assert!(bindings(&map, &Action::CycleImageScale).is_empty());
        map.clear();
        map.insert(Action::CycleImageScale, vec![]);
        assert!(bindings(&map, &Action::CycleImageScale).is_empty());
    }

    #[test]
    fn num_multiply_is_editable_and_conflicts_with_cycle() {
        let key = Binding {
            key: "NumMultiply".into(),
            ..Binding::default()
        };
        assert_eq!(key.display(), "Num *");
        assert!(Action::CycleImageScale.default_bindings().contains(&key));
        assert!(validate_assignment(&Overrides::new(), Action::Help, &key).is_err());
        let mut overrides = Overrides::new();
        overrides.insert(Action::CycleImageScale, vec![]);
        assert!(validate_assignment(&overrides, Action::Help, &key).is_ok());
        assert_eq!(
            serde_json::from_str::<Binding>(&serde_json::to_string(&key).unwrap()).unwrap(),
            key
        );
    }

    #[cfg(feature = "gui")]
    #[test]
    fn native_shortcut_consumption_respects_modifiers_repeat_and_overrides() {
        let ctx = eframe::egui::Context::default();
        let key = Binding {
            key: "NumMultiply".into(),
            ..Binding::default()
        };
        let repeated = NativeShortcut {
            binding: key.clone(),
            repeat: true,
        };
        publish_native(&ctx, vec![repeated.clone()]);
        assert_eq!(take_native_capture(&ctx), None);
        publish_native(&ctx, vec![repeated]);
        assert!(!consume(
            &ctx,
            &Overrides::new(),
            Action::CycleImageScale,
            false
        ));
        assert!(consume(
            &ctx,
            &Overrides::new(),
            Action::CycleImageScale,
            true
        ));
        let modified = Binding {
            ctrl: true,
            ..key.clone()
        };
        let mut overrides = Overrides::new();
        overrides.insert(Action::CycleImageScale, vec![modified.clone()]);
        publish_native(
            &ctx,
            vec![NativeShortcut {
                binding: key,
                repeat: false,
            }],
        );
        assert!(!consume(&ctx, &overrides, Action::CycleImageScale, false));
        publish_native(
            &ctx,
            vec![NativeShortcut {
                binding: modified.clone(),
                repeat: false,
            }],
        );
        assert_eq!(take_native_capture(&ctx), Some(modified));
        assert!(!consume(&ctx, &overrides, Action::CycleImageScale, false));
    }

    #[cfg(feature = "gui")]
    #[test]
    fn fullscreen_shortcuts_respect_modifiers_and_existing_overrides() {
        use eframe::egui::{self, Event, Key, Modifiers};
        let alt_enter = Binding {
            key: "Enter".into(),
            alt: true,
            ..Default::default()
        };
        let mut overrides = Overrides::new();
        let run = |key, modifiers, overrides: &Overrides| {
            let ctx = egui::Context::default();
            let mut consumed = false;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events: vec![Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers,
                    }],
                    ..Default::default()
                },
                |_| consumed = consume(&ctx, overrides, Action::Fullscreen, false),
            );
            output.textures_delta.clear();
            consumed
        };
        let alt = Modifiers {
            alt: true,
            ..Modifiers::NONE
        };
        assert!(run(Key::F11, Modifiers::NONE, &overrides));
        assert!(run(Key::Enter, alt, &overrides));
        assert!(!run(Key::Enter, Modifiers::NONE, &overrides));
        assert!(!run(
            Key::Enter,
            Modifiers { ctrl: true, ..alt },
            &overrides
        ));
        overrides.insert(Action::Help, vec![alt_enter.clone()]);
        assert!(!run(Key::Enter, alt, &overrides));
        assert!(run(Key::F11, Modifiers::NONE, &overrides));
        overrides.insert(Action::Fullscreen, vec![]);
        assert!(!run(Key::F11, Modifiers::NONE, &overrides));
        overrides.insert(Action::Fullscreen, vec![alt_enter]);
        assert!(run(Key::Enter, alt, &overrides));
    }

    #[test]
    fn restoring_defaults_cannot_steal_a_reassigned_key() {
        let mut map = Overrides::new();
        map.insert(Action::Crop, vec![]);
        map.insert(Action::FolderPanel, Action::Crop.default_bindings());
        let before = map.clone();
        assert!(reset_action(&mut map, Action::Crop).is_err());
        assert_eq!(map, before);
        map.remove(&Action::FolderPanel);
        reset_action(&mut map, Action::Crop).unwrap();
        assert!(!map.contains_key(&Action::Crop));
    }
    #[test]
    fn defaults_are_unique_and_include_all_alternatives() {
        let mut seen = Vec::new();
        for action in Action::ALL {
            for binding in action.default_bindings() {
                let binding = normalized(&binding).unwrap();
                assert!(
                    !seen.contains(&binding),
                    "duplicate default: {action:?} {binding:?}"
                );
                seen.push(binding);
            }
        }
        assert_eq!(Action::FolderPanel.default_bindings().len(), 2);
        assert_eq!(Action::Previous.default_bindings().len(), 2);
        assert_eq!(Action::Next.default_bindings().len(), 2);
        let backspace = Binding {
            key: "Backspace".into(),
            ..Default::default()
        };
        assert_eq!(
            Action::ParentFolder.default_bindings(),
            vec![backspace.clone()]
        );
        assert!(validate_assignment(&Overrides::new(), Action::Help, &backspace).is_err());
        let mut overrides = Overrides::new();
        overrides.insert(Action::ParentFolder, vec![]);
        assert!(validate_assignment(&overrides, Action::Help, &backspace).is_ok());
        let json = serde_json::to_string(&overrides).unwrap();
        let restored: Overrides = serde_json::from_str(&json).unwrap();
        assert!(bindings(&restored, &Action::ParentFolder).is_empty());
    }
    #[test]
    fn conflicts_disabled_overrides_and_settings_migration_round_trip() {
        let mut settings: crate::settings::Settings = serde_json::from_str("{}").unwrap();
        assert!(settings.shortcuts.is_empty());
        let f4 = Action::FolderPanel.default_bindings()[1].clone();
        assert!(
            validate_assignment(&settings.shortcuts, Action::Help, &f4)
                .unwrap_err()
                .contains("Panel složek")
        );
        assert!(validate_assignment(&settings.shortcuts, Action::FolderPanel, &f4).is_err());
        let alt_f4 = Binding {
            alt: true,
            ..f4.clone()
        };
        assert!(validate_assignment(&settings.shortcuts, Action::Help, &alt_f4).is_err());
        assert!(
            validate_assignment(
                &settings.shortcuts,
                Action::Help,
                &Binding {
                    key: "badkey".into(),
                    ..Binding::default()
                }
            )
            .is_err()
        );
        settings.shortcuts.insert(Action::FolderPanel, vec![]);
        assert!(bindings(&settings.shortcuts, &Action::FolderPanel).is_empty());
        assert!(validate_assignment(&settings.shortcuts, Action::Help, &f4).is_ok());
        settings.shortcuts.insert(
            Action::Help,
            vec![
                f4.clone(),
                Binding {
                    key: "F9".into(),
                    ..Binding::default()
                },
            ],
        );
        let restored: crate::settings::Settings =
            serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert_eq!(restored.shortcuts, settings.shortcuts);
        assert!(bindings(&restored.shortcuts, &Action::FolderPanel).is_empty());
        assert_eq!(bindings(&restored.shortcuts, &Action::Help).len(), 2);
    }
    #[cfg(feature = "gui")]
    #[test]
    fn event_normalizes_modifiers_and_consumes_exact_matches_only() {
        use eframe::egui::{self, Event, Key, Modifiers};
        let event = |key, modifiers, repeat| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers,
        };
        let plus = event(
            Key::Plus,
            Modifiers {
                shift: true,
                ..Modifiers::NONE
            },
            false,
        );
        assert_eq!(
            from_event(&plus),
            from_event(&event(Key::Plus, Modifiers::NONE, false))
        );
        assert_eq!(
            from_event(&event(
                Key::Minus,
                Modifiers {
                    shift: true,
                    ..Modifiers::NONE
                },
                false
            )),
            from_event(&event(Key::Minus, Modifiers::NONE, false))
        );
        assert_eq!(
            from_event(&event(
                Key::O,
                Modifiers {
                    command: true,
                    ..Modifiers::NONE
                },
                false
            ))
            .unwrap(),
            Action::OpenImage.default_bindings()[0]
        );
        assert!(from_event(&event(Key::SuperLeft, Modifiers::NONE, false)).is_none());
        let mac_command = Modifiers {
            mac_cmd: true,
            command: true,
            ..Modifiers::NONE
        };
        let open = Action::OpenImage.default_bindings().remove(0);
        assert_eq!(
            from_event(&event(Key::O, mac_command, false)),
            cfg!(target_os = "macos").then_some(open)
        );
        assert!(
            from_event(&event(
                Key::O,
                Modifiers {
                    ctrl: true,
                    ..mac_command
                },
                false
            ))
            .is_none()
        );
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(
            egui::RawInput {
                events: vec![
                    event(
                        Key::O,
                        Modifiers {
                            ctrl: true,
                            shift: true,
                            command: true,
                            ..Modifiers::NONE
                        },
                        false,
                    ),
                    event(
                        Key::O,
                        Modifiers {
                            ctrl: true,
                            command: true,
                            ..Modifiers::NONE
                        },
                        true,
                    ),
                    Event::Text("/".into()),
                ],
                ..Default::default()
            },
            |ui| {
                assert!(!consume(
                    ui.ctx(),
                    &Overrides::new(),
                    Action::OpenImage,
                    false
                ));
                assert!(consume(
                    ui.ctx(),
                    &Overrides::new(),
                    Action::OpenFolder,
                    false
                ));
                assert!(consume(
                    ui.ctx(),
                    &Overrides::new(),
                    Action::OpenImage,
                    true
                ));
                assert!(ui.input(|i| {
                    i.events
                        .iter()
                        .any(|event| matches!(event, Event::Text(s) if s == "/"))
                }));
            },
        );
        output.textures_delta.clear();
    }
}
