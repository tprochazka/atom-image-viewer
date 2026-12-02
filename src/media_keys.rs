//! Foreground-only media input for the viewer window.

use eframe::egui;
#[cfg(windows)]
use std::sync::mpsc::{self, Receiver};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MediaCommand {
    Next,
    Previous,
    TogglePlayback,
    Play,
    Pause,
}

#[cfg(target_os = "macos")]
mod macos;

#[cfg(any(target_os = "macos", test))]
fn macos_media_press(subtype: i16, data: u32) -> Option<MediaCommand> {
    // IOKit auxiliary keys encode their kind in the high word. The low
    // word holds the key-down/up event type and a repeat bit.
    const AUXILIARY_CONTROL_BUTTONS: i16 = 8;
    const KEY_DOWN: u32 = 0x0a;
    if subtype != AUXILIARY_CONTROL_BUTTONS || (data >> 8) & 0xff != KEY_DOWN || data & 1 != 0 {
        return None;
    }
    match data >> 16 {
        16 => Some(MediaCommand::TogglePlayback),
        17 | 19 => Some(MediaCommand::Next),
        18 | 20 => Some(MediaCommand::Previous),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct NativeHorizontalWheel {
    pub delta: i16,
    pub ctrl: bool,
    pub shift: bool,
}

#[cfg(any(windows, test))]
fn parse_native_shortcut(
    key: usize,
    lparam: isize,
    ctrl: bool,
    shift: bool,
    alt: bool,
) -> Option<crate::shortcuts::NativeShortcut> {
    (key == 0x6a).then(|| crate::shortcuts::NativeShortcut {
        binding: crate::shortcuts::Binding {
            key: "NumMultiply".into(),
            ctrl,
            shift,
            alt,
        },
        repeat: lparam as usize & (1 << 30) != 0,
    })
}

// GET_APPCOMMAND_LPARAM masks out the device and key state bits.
#[cfg(any(windows, test))]
fn parse_command(lparam: isize) -> Option<MediaCommand> {
    match ((lparam as usize >> 16) & 0x0fff) as u16 {
        1 => Some(MediaCommand::Previous),
        2 => Some(MediaCommand::Next),
        11 => Some(MediaCommand::Next),
        12 => Some(MediaCommand::Previous),
        14 => Some(MediaCommand::TogglePlayback),
        46 => Some(MediaCommand::Play),
        47 => Some(MediaCommand::Pause),
        _ => None,
    }
}

// winit handles WM_KEYDOWN without forwarding it to DefWindowProc, which is
// normally responsible for translating these keys into WM_APPCOMMAND.
#[cfg(any(windows, test))]
fn parse_media_key(key: usize, lparam: isize) -> Option<MediaCommand> {
    // Bit 30 marks a repeated press while held; one media press is one action.
    if lparam as usize & (1 << 30) != 0 {
        return None;
    }
    match key {
        0xb0 => Some(MediaCommand::Next),
        0xb1 => Some(MediaCommand::Previous),
        0xb3 => Some(MediaCommand::TogglePlayback),
        _ => None,
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{
        cell::Cell,
        marker::PhantomData,
        rc::Rc,
        sync::mpsc::Sender,
        time::{Duration, Instant},
    };
    use windows::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        UI::{
            Input::KeyboardAndMouse::{
                GetFocus, GetKeyState, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_CONTROL,
                VK_MENU, VK_SHIFT,
            },
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::{
                GetForegroundWindow, WM_ACTIVATE, WM_APPCOMMAND, WM_HOTKEY, WM_KEYDOWN,
                WM_KILLFOCUS, WM_MOUSEHWHEEL, WM_MOUSEWHEEL, WM_NCDESTROY, WM_SETFOCUS,
                WM_SYSKEYDOWN,
            },
        },
    };

    const HOTKEYS: [(i32, usize, MediaCommand); 3] = [
        (0x5190, 0xb0, MediaCommand::Next),
        (0x5191, 0xb1, MediaCommand::Previous),
        (0x5192, 0xb3, MediaCommand::TogglePlayback),
    ];

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum Source {
        KeyDown,
        AppCommand,
        HotKey,
    }

    fn duplicate(
        last: Option<(MediaCommand, Source, Instant)>,
        command: MediaCommand,
        source: Source,
        now: Instant,
    ) -> bool {
        last.is_some_and(|(previous, previous_source, at)| {
            (previous == command
                || matches!(
                    (previous, command),
                    (
                        MediaCommand::Play | MediaCommand::Pause | MediaCommand::TogglePlayback,
                        MediaCommand::Play | MediaCommand::Pause | MediaCommand::TogglePlayback
                    )
                ))
                && previous_source != source
                && now.saturating_duration_since(at) <= Duration::from_millis(80)
        })
    }

    struct State {
        sender: Sender<MediaCommand>,
        wheel_sender: Sender<NativeHorizontalWheel>,
        shortcut_sender: Sender<crate::shortcuts::NativeShortcut>,
        context: egui::Context,
        attached: Cell<bool>,
        registration_attempted: Cell<bool>,
        registered: Cell<[bool; 3]>,
        last_command: Cell<Option<(MediaCommand, Source, Instant)>>,
        #[cfg(test)]
        messages: Cell<usize>,
    }

    /// Must be installed and dropped on the window's owning UI thread.
    pub struct MediaKeys {
        hwnd: HWND,
        state: Option<Box<State>>,
        receiver: Receiver<MediaCommand>,
        wheel_receiver: Receiver<NativeHorizontalWheel>,
        shortcut_receiver: Receiver<crate::shortcuts::NativeShortcut>,
        _ui_thread: PhantomData<Rc<()>>,
    }

    impl MediaKeys {
        pub fn install(hwnd: isize, context: egui::Context) -> Self {
            let (sender, receiver) = mpsc::channel();
            let (wheel_sender, wheel_receiver) = mpsc::channel();
            let (shortcut_sender, shortcut_receiver) = mpsc::channel();
            let state = Box::new(State {
                sender,
                wheel_sender,
                shortcut_sender,
                context,
                attached: Cell::new(false),
                registration_attempted: Cell::new(false),
                registered: Cell::new([false; 3]),
                last_command: Cell::new(None),
                #[cfg(test)]
                messages: Cell::new(0),
            });
            let hwnd = HWND(hwnd as *mut _);
            let id = (&*state as *const State) as usize;
            // The box stays at the same address until the subclass is removed.
            let attached = unsafe { SetWindowSubclass(hwnd, Some(subclass), id, id).as_bool() };
            state.attached.set(attached);
            crate::input_trace::record(format_args!(
                "media subclass install attached={attached} thread={:?}",
                std::thread::current().id()
            ));
            Self {
                hwnd,
                state: Some(state),
                receiver,
                wheel_receiver,
                shortcut_receiver,
                _ui_thread: PhantomData,
            }
        }

        pub fn is_attached(&self) -> bool {
            self.state
                .as_ref()
                .is_some_and(|state| state.attached.get())
        }

        pub fn update_activation(&self) -> bool {
            let foreground =
                !self.hwnd.0.is_null() && unsafe { GetForegroundWindow() } == self.hwnd;
            if let Some(state) = &self.state {
                if foreground && state.attached.get() && unsafe { GetFocus() } == self.hwnd {
                    state.register(self.hwnd);
                } else {
                    state.unregister(self.hwnd);
                }
            }
            foreground
        }

        pub fn poll(&self) -> Option<MediaCommand> {
            self.receiver.try_recv().ok()
        }

        pub(crate) fn poll_wheel(&self) -> Option<NativeHorizontalWheel> {
            self.wheel_receiver.try_recv().ok()
        }

        pub(crate) fn take_native_shortcuts(&self) -> Vec<crate::shortcuts::NativeShortcut> {
            self.shortcut_receiver.try_iter().collect()
        }
    }

    impl State {
        fn register(&self, hwnd: HWND) {
            if self.registration_attempted.replace(true) || self.registered.get().iter().any(|v| *v)
            {
                return;
            }
            let mut registered = [false; 3];
            for (index, (id, key, _)) in HOTKEYS.iter().enumerate() {
                let result = unsafe { RegisterHotKey(Some(hwnd), *id, MOD_NOREPEAT, *key as u32) };
                registered[index] = result.is_ok();
                crate::input_trace::record(format_args!(
                    "media hotkey register id={id} result={result:?}"
                ));
            }
            self.registered.set(registered);
        }

        fn unregister(&self, hwnd: HWND) {
            let mut registered = self.registered.get();
            for (index, (id, _, _)) in HOTKEYS.iter().enumerate() {
                if registered[index] {
                    let result = unsafe { UnregisterHotKey(Some(hwnd), *id) };
                    crate::input_trace::record(format_args!(
                        "media hotkey unregister id={id} result={result:?}"
                    ));
                    if result.is_ok() {
                        registered[index] = false;
                    }
                }
            }
            self.registered.set(registered);
            self.registration_attempted.set(false);
            self.last_command.set(None);
        }
    }

    impl Drop for MediaKeys {
        fn drop(&mut self) {
            if let Some(state) = self.state.take() {
                state.unregister(self.hwnd);
                if !state.attached.get() {
                    return;
                }
                let id = (&*state as *const State) as usize;
                if !unsafe { RemoveWindowSubclass(self.hwnd, Some(subclass), id).as_bool() } {
                    // Never free callback data while Windows may still reference it.
                    // WM_NCDESTROY normally removes the hook before this guard drops.
                    let _ = Box::leak(state);
                }
            }
        }
    }

    unsafe extern "system" fn subclass(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        id: usize,
        data: usize,
    ) -> LRESULT {
        // The owning MediaKeys keeps this allocation alive until it removes the hook.
        let state = unsafe { &*(data as *const State) };
        #[cfg(test)]
        state.messages.set(state.messages.get() + 1);
        if (message == WM_KEYDOWN || message == WM_SYSKEYDOWN)
            && unsafe { GetForegroundWindow() } == hwnd
            && let Some(event) = parse_native_shortcut(
                wparam.0,
                lparam.0,
                unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0,
                unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0,
                unsafe { GetKeyState(VK_MENU.0 as i32) } < 0,
            )
        {
            let _ = state.shortcut_sender.send(event);
            state.context.request_repaint();
        }
        if message == WM_MOUSEHWHEEL || message == WM_MOUSEWHEEL {
            crate::input_trace::record(format_args!(
                "native wheel axis={} delta={} foreground={}",
                if message == WM_MOUSEHWHEEL {
                    "horizontal"
                } else {
                    "vertical"
                },
                (wparam.0 >> 16) as u16 as i16,
                unsafe { GetForegroundWindow() } == hwnd,
            ));
        }
        if message == WM_MOUSEHWHEEL {
            let _ = state.wheel_sender.send(NativeHorizontalWheel {
                delta: (wparam.0 >> 16) as u16 as i16,
                shift: wparam.0 & 0x0004 != 0,
                ctrl: wparam.0 & 0x0008 != 0,
            });
            state.context.request_repaint();
        }
        if message == WM_KILLFOCUS || (message == WM_ACTIVATE && wparam.0 & 0xffff == 0) {
            state.unregister(hwnd);
        }
        if message == WM_SETFOCUS && unsafe { GetForegroundWindow() } == hwnd {
            state.register(hwnd);
        }
        if message == WM_NCDESTROY {
            state.unregister(hwnd);
            unsafe {
                let _ = RemoveWindowSubclass(hwnd, Some(subclass), id);
            }
            state.attached.set(false);
        } else {
            let recognized = match message {
                WM_APPCOMMAND => {
                    parse_command(lparam.0).map(|command| (command, Source::AppCommand))
                }
                WM_KEYDOWN => {
                    parse_media_key(wparam.0, lparam.0).map(|command| (command, Source::KeyDown))
                }
                WM_HOTKEY => HOTKEYS
                    .iter()
                    .enumerate()
                    .find_map(|(i, (hotkey_id, _, command))| {
                        (wparam.0 == *hotkey_id as usize && state.registered.get()[i])
                            .then_some((*command, Source::HotKey))
                    }),
                _ => None,
            };
            if let Some((command, source)) = recognized {
                let foreground = unsafe { GetForegroundWindow() } == hwnd;
                let now = Instant::now();
                let suppressed = duplicate(state.last_command.get(), command, source, now);
                crate::input_trace::record(format_args!(
                    "media message source={source:?} command={command:?} foreground={foreground} duplicate={suppressed}"
                ));
                if foreground {
                    if !suppressed {
                        state.last_command.set(Some((command, source, now)));
                        let _ = state.sender.send(command);
                        state.context.request_repaint();
                    }
                    return LRESULT(1);
                }
            }
        }
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn invalid_window_reports_failed_attachment() {
            let keys = MediaKeys::install(0, egui::Context::default());
            assert!(!keys.is_attached());
            assert!(!keys.update_activation());
        }

        #[test]
        #[ignore = "creates a hidden native window; no activation or input injection"]
        fn hidden_native_window_attaches_and_removes_hook_without_hotkeys() {
            use windows::{
                Win32::UI::WindowsAndMessaging::{
                    CreateWindowExW, DestroyWindow, SendMessageW, WM_NULL, WS_POPUP,
                },
                core::w,
            };
            struct Window(HWND);
            impl Drop for Window {
                fn drop(&mut self) {
                    let _ = unsafe { DestroyWindow(self.0) };
                }
            }
            let window = Window(
                unsafe {
                    CreateWindowExW(
                        Default::default(),
                        w!("STATIC"),
                        w!("ATomImageViewer input probe"),
                        WS_POPUP,
                        0,
                        0,
                        1,
                        1,
                        None,
                        None,
                        None,
                        None,
                    )
                }
                .unwrap(),
            );
            let keys = MediaKeys::install(window.0.0 as isize, egui::Context::default());
            assert!(keys.is_attached());
            let state = keys.state.as_ref().unwrap();
            let id = (&**state as *const State) as usize;
            let before = state.messages.get();
            let _ = unsafe { SendMessageW(window.0, WM_NULL, None, None) };
            assert_eq!(state.messages.get(), before + 1);
            assert!(!keys.update_activation());
            assert_eq!(state.registered.get(), [false; 3]);
            drop(keys);
            assert!(!unsafe { RemoveWindowSubclass(window.0, Some(subclass), id) }.as_bool());
        }

        #[test]
        fn only_deduplicates_nearby_matching_cross_source_events() {
            let now = Instant::now();
            let previous = Some((MediaCommand::Next, Source::AppCommand, now));
            assert!(duplicate(
                previous,
                MediaCommand::Next,
                Source::HotKey,
                now + Duration::from_millis(80)
            ));
            assert!(!duplicate(
                previous,
                MediaCommand::Next,
                Source::HotKey,
                now + Duration::from_millis(81)
            ));
            assert!(!duplicate(
                previous,
                MediaCommand::Next,
                Source::AppCommand,
                now
            ));
            assert!(!duplicate(
                previous,
                MediaCommand::Previous,
                Source::HotKey,
                now
            ));
            assert!(duplicate(
                previous,
                MediaCommand::Next,
                Source::KeyDown,
                now
            ));
            for command in [MediaCommand::Play, MediaCommand::Pause] {
                assert!(duplicate(
                    Some((command, Source::AppCommand, now)),
                    MediaCommand::TogglePlayback,
                    Source::HotKey,
                    now
                ));
                assert!(!duplicate(
                    Some((command, Source::AppCommand, now)),
                    command,
                    Source::AppCommand,
                    now
                ));
            }
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    fn media_press(event: &egui::Event) -> Option<MediaCommand> {
        use egui::{Event, Key, Modifiers};
        match event {
            Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
                ..
            } => match key {
                Key::MediaTrackNext => Some(MediaCommand::Next),
                Key::MediaTrackPrevious => Some(MediaCommand::Previous),
                Key::MediaPlayPause => Some(MediaCommand::TogglePlayback),
                _ => None,
            },
            _ => None,
        }
    }

    pub struct MediaKeys {
        context: egui::Context,
        #[cfg(target_os = "macos")]
        monitor: Option<macos::Monitor>,
    }
    impl MediaKeys {
        pub fn install(_hwnd: isize, context: egui::Context) -> Self {
            #[cfg(target_os = "macos")]
            let monitor = {
                let context = context.clone();
                macos::Monitor::install(move || context.request_repaint())
            };
            Self {
                context,
                #[cfg(target_os = "macos")]
                monitor,
            }
        }
        pub fn is_attached(&self) -> bool {
            false
        }
        pub fn update_activation(&self) -> bool {
            self.context.input(|input| input.focused)
        }
        pub fn poll(&self) -> Option<MediaCommand> {
            let menu_open = egui::Popup::is_any_open(&self.context);
            #[cfg(target_os = "linux")]
            if let Some(key) = egui_winit::poll_linux_playback_key(
                &self.context,
                egui::ViewportId::ROOT,
                !menu_open && self.update_activation(),
            ) {
                return Some(match key {
                    egui_winit::LinuxPlaybackKey::Play => MediaCommand::Play,
                    egui_winit::LinuxPlaybackKey::Pause => MediaCommand::Pause,
                    egui_winit::LinuxPlaybackKey::Toggle => MediaCommand::TogglePlayback,
                });
            }
            #[cfg(target_os = "macos")]
            if let Some(monitor) = &self.monitor {
                if menu_open || !self.update_activation() {
                    monitor.clear();
                } else if let Some(command) = monitor.poll() {
                    return Some(command);
                }
            }
            if menu_open {
                return None;
            }
            self.context.input_mut(|input| {
                let (index, command) =
                    input.events.iter().enumerate().find_map(|(index, event)| {
                        media_press(event).map(|command| (index, command))
                    })?;
                input.events.remove(index);
                Some(command)
            })
        }
        pub(crate) fn poll_wheel(&self) -> Option<NativeHorizontalWheel> {
            None
        }
        pub(crate) fn take_native_shortcuts(&self) -> Vec<crate::shortcuts::NativeShortcut> {
            egui_winit::take_numpad_multiply_presses(&self.context, egui::ViewportId::ROOT)
                .into_iter()
                .map(|(modifiers, repeat)| crate::shortcuts::NativeShortcut {
                    binding: crate::shortcuts::Binding {
                        key: "NumMultiply".into(),
                        ctrl: modifiers.ctrl || modifiers.command,
                        shift: modifiers.shift,
                        alt: modifiers.alt,
                    },
                    repeat,
                })
                .collect()
        }
    }
}

pub use platform::MediaKeys;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_auxiliary_keys_require_a_supported_nonrepeated_press() {
        for (kind, command) in [
            (16, MediaCommand::TogglePlayback),
            (17, MediaCommand::Next),
            (18, MediaCommand::Previous),
            (19, MediaCommand::Next),
            (20, MediaCommand::Previous),
        ] {
            let down = (kind << 16) | 0x0a00;
            assert_eq!(macos_media_press(8, down), Some(command));
            assert_eq!(macos_media_press(8, down | 1), None);
            assert_eq!(macos_media_press(8, down | 0x0100), None);
            assert_eq!(macos_media_press(0, down), None);
        }
        assert_eq!(macos_media_press(8, 0x0a00), None); // Volume up.
    }

    #[cfg(not(windows))]
    #[test]
    fn polls_foreground_media_presses_once_and_in_order() {
        use egui::{Event, Key, Modifiers, RawInput};

        let ctx = egui::Context::default();
        let keys = MediaKeys::install(0, ctx.clone());
        let press = |key, repeat, modifiers| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers,
        };
        ctx.run_ui(
            RawInput {
                focused: true,
                events: vec![
                    press(Key::MediaTrackNext, false, Modifiers::NONE),
                    press(Key::MediaPlayPause, false, Modifiers::NONE),
                ],
                ..Default::default()
            },
            |_| {
                assert_eq!(keys.poll(), Some(MediaCommand::Next));
                assert_eq!(keys.poll(), Some(MediaCommand::TogglePlayback));
            },
        )
        .textures_delta
        .clear();
        let release = Event::Key {
            key: Key::MediaTrackNext,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        ctx.run_ui(
            RawInput {
                focused: true,
                events: vec![
                    press(Key::MediaTrackNext, true, Modifiers::NONE),
                    release,
                    press(Key::MediaTrackPrevious, false, Modifiers::SHIFT),
                    Event::Key {
                        key: Key::MediaTrackPrevious,
                        physical_key: None,
                        pressed: false,
                        repeat: false,
                        modifiers: Modifiers::SHIFT,
                    },
                    press(Key::MediaTrackPrevious, false, Modifiers::NONE),
                    press(Key::MediaTrackNext, false, Modifiers::NONE),
                ],
                ..Default::default()
            },
            |_| {
                assert!(keys.update_activation());
                assert_eq!(keys.poll(), Some(MediaCommand::Previous));
                assert_eq!(keys.poll(), Some(MediaCommand::Next));
                assert_eq!(keys.poll(), None);
            },
        )
        .textures_delta
        .clear();
    }

    #[test]
    fn parses_native_multiply_with_modifiers_and_repeat() {
        assert!(parse_native_shortcut(0x27, 0, false, false, false).is_none());
        let event = parse_native_shortcut(0x6a, 1 << 30, true, false, true).unwrap();
        assert_eq!(event.binding.key, "NumMultiply");
        assert!(event.binding.ctrl);
        assert!(!event.binding.shift);
        assert!(event.binding.alt);
        assert!(event.repeat);
        assert!(
            !parse_native_shortcut(0x6a, 0, false, true, false)
                .unwrap()
                .repeat
        );
    }

    #[test]
    fn parses_media_commands_and_ignores_other_commands() {
        assert_eq!(parse_command(1 << 16), Some(MediaCommand::Previous));
        assert_eq!(parse_command(2 << 16), Some(MediaCommand::Next));
        assert_eq!(parse_command(11 << 16), Some(MediaCommand::Next));
        assert_eq!(parse_command(12 << 16), Some(MediaCommand::Previous));
        assert_eq!(
            parse_command((0x8000 | 14) << 16),
            Some(MediaCommand::TogglePlayback)
        );
        assert_eq!(parse_command(46 << 16), Some(MediaCommand::Play));
        assert_eq!(parse_command(47 << 16), Some(MediaCommand::Pause));
        assert_eq!(parse_command(13 << 16), None);
    }

    #[test]
    fn parses_media_virtual_keys_and_ignores_other_keys() {
        assert_eq!(parse_media_key(0xb0, 0), Some(MediaCommand::Next));
        assert_eq!(parse_media_key(0xb1, 0), Some(MediaCommand::Previous));
        assert_eq!(parse_media_key(0xb3, 0), Some(MediaCommand::TogglePlayback));
        assert_eq!(parse_media_key(0xb0, 1 << 30), None);
        assert_eq!(parse_media_key(0xb3, 1 << 30), None);
        assert_eq!(parse_media_key(0xb2, 0), None);
        assert_eq!(parse_media_key(0x27, 0), None);
    }
}
