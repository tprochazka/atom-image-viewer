//! Keep native activation from repainting the viewer's custom title bar.

#[cfg(windows)]
mod platform {
    use std::{marker::PhantomData, rc::Rc};
    use windows::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        UI::{
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::{
                GWL_STYLE, GetWindowLongW, GetWindowRect, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT,
                HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IsIconic, IsZoomed, WM_NCACTIVATE,
                WM_NCDESTROY, WM_NCHITTEST, WS_SIZEBOX,
            },
        },
    };

    // GetDpiForWindow is available on supported Windows 10 and 11 systems.
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetDpiForWindow(hwnd: HWND) -> u32;
    }

    fn resize_hit(rect: RECT, x: i32, y: i32, border: i32) -> Option<u32> {
        if x < rect.left || x >= rect.right || y < rect.top || y >= rect.bottom {
            return None;
        }
        let left = x < rect.left + border;
        let right = x >= rect.right - border;
        let top = y < rect.top + border;
        let bottom = y >= rect.bottom - border;
        match (left, right, top, bottom) {
            (true, _, true, _) => Some(HTTOPLEFT),
            (_, true, true, _) => Some(HTTOPRIGHT),
            (true, _, _, true) => Some(HTBOTTOMLEFT),
            (_, true, _, true) => Some(HTBOTTOMRIGHT),
            (true, _, _, _) => Some(HTLEFT),
            (_, true, _, _) => Some(HTRIGHT),
            (_, _, true, _) => Some(HTTOP),
            (_, _, _, true) => Some(HTBOTTOM),
            _ => None,
        }
    }

    pub struct WindowChrome {
        hwnd: HWND,
        attached: bool,
        _ui_thread: PhantomData<Rc<()>>,
    }

    impl WindowChrome {
        pub fn install(hwnd: isize) -> Self {
            let hwnd = HWND(hwnd as *mut _);
            let attached = !hwnd.0.is_null()
                && unsafe { SetWindowSubclass(hwnd, Some(subclass), 0, 0).as_bool() };
            Self {
                hwnd,
                attached,
                _ui_thread: PhantomData,
            }
        }
    }

    impl Drop for WindowChrome {
        fn drop(&mut self) {
            if self.attached {
                unsafe {
                    let _ = RemoveWindowSubclass(self.hwnd, Some(subclass), 0);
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
        _data: usize,
    ) -> LRESULT {
        if message == WM_NCDESTROY {
            unsafe {
                let _ = RemoveWindowSubclass(hwnd, Some(subclass), id);
            }
        }
        if message == WM_NCHITTEST
            && !unsafe { IsZoomed(hwnd).as_bool() }
            && (unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32 & WS_SIZEBOX.0) != 0
        {
            let mut rect = RECT::default();
            if unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok() {
                // LPARAM packs signed screen coordinates, including monitors
                // to the left of or above the primary display.
                let x = lparam.0 as u16 as i16 as i32;
                let y = (lparam.0 >> 16) as u16 as i16 as i32;
                let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
                let border = ((8 * dpi + 48) / 96) as i32;
                if let Some(hit) = resize_hit(rect, x, y, border) {
                    return LRESULT(hit as isize);
                }
            }
        }
        // winit must still receive the original activation and update focus.
        // DefWindowProc documents -1 as suppressing non-client repaint. Keep
        // the original message when minimized so Windows can update the icon.
        // https://learn.microsoft.com/en-us/windows/win32/winmsg/wm-ncactivate
        let lparam = if message == WM_NCACTIVATE && !unsafe { IsIconic(hwnd).as_bool() } {
            LPARAM(-1)
        } else {
            lparam
        };
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn resize_edges_and_corners_use_signed_screen_coordinates() {
            let r = RECT {
                left: -1000,
                top: -500,
                right: -200,
                bottom: 100,
            };
            for (point, expected) in [
                ((-1000, -500), Some(HTTOPLEFT)),
                ((-201, -500), Some(HTTOPRIGHT)),
                ((-1000, 99), Some(HTBOTTOMLEFT)),
                ((-201, 99), Some(HTBOTTOMRIGHT)),
                ((-1000, 0), Some(HTLEFT)),
                ((-201, 0), Some(HTRIGHT)),
                ((-500, -500), Some(HTTOP)),
                ((-500, 99), Some(HTBOTTOM)),
                ((-992, -492), None),
                ((-1001, 0), None),
                ((-200, 0), None),
            ] {
                assert_eq!(resize_hit(r, point.0, point.1, 8), expected, "{point:?}");
            }
        }

        #[test]
        fn hidden_native_window_routes_border_hits_to_windows() {
            use windows::Win32::UI::WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, SendMessageW, SetWindowLongW, WINDOW_EX_STYLE,
                WS_MAXIMIZE, WS_POPUP,
            };
            let hwnd = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    windows::core::w!("STATIC"),
                    windows::core::w!(""),
                    WS_POPUP | WS_SIZEBOX,
                    100,
                    100,
                    500,
                    400,
                    None,
                    None,
                    None,
                    None,
                )
            }
            .unwrap();
            let chrome = WindowChrome::install(hwnd.0 as isize);
            assert!(chrome.attached);
            let mut rect = RECT::default();
            unsafe { GetWindowRect(hwnd, &mut rect) }.unwrap();
            let packed =
                |x: i32, y: i32| LPARAM(((y as u16 as u32) << 16 | x as u16 as u32) as isize);
            let hit = || unsafe {
                SendMessageW(
                    hwnd,
                    WM_NCHITTEST,
                    None,
                    Some(packed(rect.left, rect.top + 50)),
                )
            };
            assert_eq!(hit().0, HTLEFT as isize);
            unsafe { SetWindowLongW(hwnd, GWL_STYLE, WS_POPUP.0 as i32) };
            assert_ne!(
                hit().0,
                HTLEFT as isize,
                "fullscreen-style window must not resize"
            );
            unsafe {
                SetWindowLongW(
                    hwnd,
                    GWL_STYLE,
                    (WS_POPUP | WS_SIZEBOX | WS_MAXIMIZE).0 as i32,
                )
            };
            assert!(unsafe { IsZoomed(hwnd).as_bool() });
            assert_ne!(hit().0, HTLEFT as isize, "maximized window must not resize");
            drop(chrome);
            unsafe { DestroyWindow(hwnd) }.unwrap();
        }
    }
}

#[cfg(not(windows))]
mod platform {
    pub struct WindowChrome;
    impl WindowChrome {
        pub fn install(_hwnd: isize) -> Self {
            Self
        }
    }
}

pub use platform::WindowChrome;
