//! Keep the first native window presentation hidden until a black frame is ready.
use std::time::{Duration, Instant};

#[cfg(windows)]
mod native {
    use std::ffi::c_void;
    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: isize,
            attribute: u32,
            value: *const c_void,
            size: u32,
        ) -> i32;
        fn DwmFlush() -> i32;
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetWindowPos(
            hwnd: isize,
            after: isize,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
    }
    pub fn cloak(hwnd: isize, value: bool) -> bool {
        let value = i32::from(value);
        // DWMWA_CLOAK expects a BOOL. HRESULT < 0 indicates failure.
        unsafe { DwmSetWindowAttribute(hwnd, 13, (&value as *const i32).cast(), 4) >= 0 }
    }
    pub fn refresh(hwnd: isize) {
        // Refresh non-client geometry while still cloaked, then synchronize DWM.
        unsafe {
            SetWindowPos(
                hwnd,
                0,
                0,
                0,
                0,
                0,
                0x0020 | 0x0001 | 0x0002 | 0x0004 | 0x0010,
            );
            DwmFlush();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    BlackFrame,
    Wait,
    Poll,
    Fallback,
}

fn action(first_frame: Option<u64>, frame: u64, visible: bool, expired: bool) -> Action {
    if first_frame.is_none_or(|first| frame <= first) {
        return Action::BlackFrame;
    }
    if expired {
        return Action::Fallback;
    }
    if visible { Action::Poll } else { Action::Wait }
}

pub struct StartupWindow {
    hwnd: isize,
    first_frame: Option<u64>,
    deadline: Instant,
    cloaked: bool,
}
impl StartupWindow {
    pub fn new(hwnd: isize) -> Option<Self> {
        #[cfg(windows)]
        if hwnd != 0 && native::cloak(hwnd, true) {
            crate::startup_profile::mark("startup_cloak_acquired");
            return Some(Self {
                hwnd,
                first_frame: None,
                deadline: Instant::now() + Duration::from_secs(2),
                cloaked: true,
            });
        }
        let _ = hwnd;
        crate::startup_profile::mark("startup_cloak_unavailable");
        None
    }

    /// Returns true while this UI pass must paint only black, including the release pass.
    pub fn black_frame(
        &mut self,
        frame: u64,
        visible: bool,
        device: Option<&wgpu::Device>,
    ) -> bool {
        if !self.cloaked {
            return false;
        }
        let decision = action(
            self.first_frame,
            frame,
            visible,
            Instant::now() >= self.deadline,
        );
        match decision {
            Action::BlackFrame => {
                self.first_frame.get_or_insert(frame);
            }
            Action::Wait => {}
            Action::Poll => {
                if let Some(device) = device
                    && device
                        .poll(wgpu::PollType::Wait {
                            submission_index: None,
                            timeout: Some(Duration::from_millis(100)),
                        })
                        .is_ok()
                {
                    crate::startup_profile::mark("startup_black_gpu_complete");
                    self.release();
                }
            }
            Action::Fallback => {
                crate::startup_profile::mark("startup_cloak_timeout_fallback");
                self.release();
            }
        }
        true
    }
    fn release(&mut self) {
        #[cfg(windows)]
        if self.cloaked {
            native::refresh(self.hwnd);
            if native::cloak(self.hwnd, false) {
                self.cloaked = false;
                crate::startup_profile::mark("startup_uncloaked");
            } else {
                crate::startup_profile::mark("startup_uncloak_failed");
            }
        }
    }
}
impl Drop for StartupWindow {
    fn drop(&mut self) {
        #[cfg(windows)]
        if self.cloaked {
            let _ = native::cloak(self.hwnd, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn waits_for_a_subsequent_visible_frame_and_has_fallback() {
        assert_eq!(action(None, 1, false, false), Action::BlackFrame);
        assert_eq!(action(Some(1), 1, true, false), Action::BlackFrame);
        assert_eq!(action(Some(1), 2, false, false), Action::Wait);
        assert_eq!(action(Some(1), 2, true, false), Action::Poll);
        assert_eq!(action(Some(1), 2, false, true), Action::Fallback);
    }
}
