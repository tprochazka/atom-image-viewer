//! Native folder chooser. Call on a dedicated STA UI worker, not the render thread.

use std::path::PathBuf;

#[cfg(windows)]
pub fn pick_folder(owner: isize, initial: Option<PathBuf>) -> anyhow::Result<Option<PathBuf>> {
    use std::{
        ffi::OsString,
        os::windows::ffi::{OsStrExt, OsStringExt},
    };
    use windows::{
        Win32::{
            Foundation::HWND,
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoTaskMemFree, CoUninitialize,
            },
            UI::Shell::{
                FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PICKFOLDERS, FileOpenDialog,
                IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
            },
        },
        core::PCWSTR,
    };

    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }
    struct TaskString(windows::core::PWSTR);
    impl Drop for TaskString {
        fn drop(&mut self) {
            unsafe { CoTaskMemFree(Some(self.0.0.cast())) }
        }
    }

    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _apartment = Apartment;
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(
            dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR,
        )?;
        if let Some(path) = initial {
            let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
            // An unavailable initial location should not prevent opening the chooser.
            if !wide.contains(&0) {
                wide.push(0);
                if let Ok(folder) =
                    SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(wide.as_ptr()), None)
                {
                    let _ = dialog.SetFolder(&folder);
                }
            }
        }
        if let Err(error) = dialog.Show(Some(HWND(owner as *mut _))) {
            // HRESULT_FROM_WIN32(ERROR_CANCELLED)
            if error.code().0 as u32 == 0x8007_04c7 {
                return Ok(None);
            }
            return Err(error.into());
        }
        let item = dialog.GetResult()?;
        let path = TaskString(item.GetDisplayName(SIGDN_FILESYSPATH)?);
        let len = (0..).take_while(|&i| *path.0.0.add(i) != 0).count();
        let wide = std::slice::from_raw_parts(path.0.0, len);
        Ok(Some(PathBuf::from(OsString::from_wide(wide))))
    }
}

#[cfg(not(windows))]
pub fn pick_folder(_owner: isize, _initial: Option<PathBuf>) -> anyhow::Result<Option<PathBuf>> {
    anyhow::bail!("Native folder selection is only available on Windows")
}
