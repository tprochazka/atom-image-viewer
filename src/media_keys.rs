//! Foreground-only handling of Windows media keys for the viewer window.

use eframe::egui;
use std::sync::mpsc::{self, Receiver};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MediaCommand {
    Next,
    Previous,
    TogglePlayback,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct NativeHorizontalWheel {
    pub delta: i16,
    pub ctrl: bool,
    pub shift: bool,
}

// GET_APPCOMMAND_LPARAM masks out the device and key state bits.
fn parse_command(lparam: isize) -> Option<MediaCommand> {
    match ((lparam as usize >> 16) & 0x0fff) as u16 {
        11 => Some(MediaCommand::Next),
        12 => Some(MediaCommand::Previous),
        14 => Some(MediaCommand::TogglePlayback),
        _ => None,
    }
}

// winit handles WM_KEYDOWN without forwarding it to DefWindowProc, which is
// normally responsible for translating these keys into WM_APPCOMMAND.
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
    use std::{cell::Cell, marker::PhantomData, rc::Rc, sync::mpsc::Sender};
    use windows::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        UI::{
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::{
                GetForegroundWindow, WM_APPCOMMAND, WM_KEYDOWN, WM_MOUSEHWHEEL, WM_MOUSEWHEEL,
                WM_NCDESTROY,
            },
        },
    };

    struct State {
        sender: Sender<MediaCommand>,
        wheel_sender: Sender<NativeHorizontalWheel>,
        context: egui::Context,
        attached: Cell<bool>,
    }

    /// Must be installed and dropped on the window's owning UI thread.
    pub struct MediaKeys {
        hwnd: HWND,
        state: Option<Box<State>>,
        receiver: Receiver<MediaCommand>,
        wheel_receiver: Receiver<NativeHorizontalWheel>,
        _ui_thread: PhantomData<Rc<()>>,
    }

    impl MediaKeys {
        pub fn install(hwnd: isize, context: egui::Context) -> Self {
            let (sender, receiver) = mpsc::channel();
            let (wheel_sender, wheel_receiver) = mpsc::channel();
            let state = Box::new(State {
                sender,
                wheel_sender,
                context,
                attached: Cell::new(false),
            });
            let hwnd = HWND(hwnd as *mut _);
            let id = (&*state as *const State) as usize;
            // The box stays at the same address until the subclass is removed.
            let attached = unsafe { SetWindowSubclass(hwnd, Some(subclass), id, id).as_bool() };
            state.attached.set(attached);
            Self {
                hwnd,
                state: Some(state),
                receiver,
                wheel_receiver,
                _ui_thread: PhantomData,
            }
        }

        pub fn poll(&self) -> Option<MediaCommand> {
            self.receiver.try_recv().ok()
        }

        pub(crate) fn poll_wheel(&self) -> Option<NativeHorizontalWheel> {
            self.wheel_receiver.try_recv().ok()
        }
    }

    impl Drop for MediaKeys {
        fn drop(&mut self) {
            if let Some(state) = self.state.take()
                && state.attached.get()
            {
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
        if message == WM_NCDESTROY {
            unsafe {
                let _ = RemoveWindowSubclass(hwnd, Some(subclass), id);
            }
            state.attached.set(false);
        } else {
            let command = match message {
                WM_APPCOMMAND => parse_command(lparam.0),
                WM_KEYDOWN => parse_media_key(wparam.0, lparam.0),
                _ => None,
            };
            if let Some(command) = command
                && unsafe { GetForegroundWindow() } == hwnd
            {
                let _ = state.sender.send(command);
                state.context.request_repaint();
                // Consume the key so it cannot also generate an app command.
                return LRESULT(1);
            }
        }
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    pub struct MediaKeys {
        receiver: Receiver<MediaCommand>,
    }
    impl MediaKeys {
        pub fn install(_hwnd: isize, _context: egui::Context) -> Self {
            let (_, receiver) = mpsc::channel();
            Self { receiver }
        }
        pub fn poll(&self) -> Option<MediaCommand> {
            self.receiver.try_recv().ok()
        }
        pub(crate) fn poll_wheel(&self) -> Option<NativeHorizontalWheel> {
            None
        }
    }
}

pub use platform::MediaKeys;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_media_commands_and_ignores_other_commands() {
        assert_eq!(parse_command(11 << 16), Some(MediaCommand::Next));
        assert_eq!(parse_command(12 << 16), Some(MediaCommand::Previous));
        assert_eq!(
            parse_command((0x8000 | 14) << 16),
            Some(MediaCommand::TogglePlayback)
        );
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
