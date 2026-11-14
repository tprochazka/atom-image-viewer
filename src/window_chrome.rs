//! Keep native activation from repainting the viewer's custom title bar.

#[cfg(windows)]
mod platform {
    use std::{marker::PhantomData, rc::Rc};
    use windows::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        UI::{
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::{IsIconic, WM_NCACTIVATE, WM_NCDESTROY},
        },
    };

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
