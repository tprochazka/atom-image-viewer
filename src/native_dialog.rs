//! Native file dialogs. Call from a worker so the caller can wait for the user.

use crate::localization::text as tr;
use std::path::PathBuf;

#[cfg(target_os = "macos")]
mod macos;

#[cfg(all(target_os = "macos", feature = "native-dialog-probe"))]
pub use macos::probe::run as probe_macos_file_panels;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::dispatch as dispatch_linux_picker;
#[cfg(all(target_os = "linux", not(test)))]
pub(crate) use linux::shutdown as shutdown_linux_picker;

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) trait PlatformWindow:
    raw_window_handle::HasWindowHandle + raw_window_handle::HasDisplayHandle + Send + Sync
{
}
#[cfg(any(target_os = "linux", target_os = "macos"))]
impl<T> PlatformWindow for T where
    T: raw_window_handle::HasWindowHandle + raw_window_handle::HasDisplayHandle + Send + Sync
{
}

#[derive(Default)]
pub(crate) struct Owner {
    #[cfg(windows)]
    pub(crate) hwnd: isize,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub(crate) window: Option<std::sync::Arc<dyn PlatformWindow>>,
}

#[cfg(windows)]
pub(crate) fn pick_folder(
    owner: Owner,
    initial: Option<PathBuf>,
) -> anyhow::Result<Option<PathBuf>> {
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
        if let Err(error) = dialog.Show(Some(HWND(owner.hwnd as *mut _))) {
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

pub(crate) fn available() -> bool {
    #[cfg(target_os = "linux")]
    {
        // Portals run over the session bus; minimal desktops can also use Zenity.
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some() {
            return true;
        }
        std::env::var_os("PATH").is_some_and(|path| {
            std::env::split_paths(&path).any(|directory| directory.join("zenity").is_file())
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        cfg!(any(windows, target_os = "macos"))
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn run_dialog(
    show: impl FnOnce() -> anyhow::Result<Option<PathBuf>>,
) -> anyhow::Result<Option<PathBuf>> {
    use std::sync::{Mutex, TryLockError};

    static ACTIVE: Mutex<()> = Mutex::new(());
    let _active = match ACTIVE.try_lock() {
        Ok(lock) => lock,
        Err(TryLockError::WouldBlock) => return Ok(None),
        Err(TryLockError::Poisoned(_)) => anyhow::bail!(tr("system-file-dialog-unavailable")),
    };
    show()
}

#[cfg(target_os = "linux")]
fn dialog(title: &str, initial: Option<PathBuf>) -> rfd::FileDialog {
    let dialog = rfd::FileDialog::new().set_title(title);
    match initial {
        Some(path) => dialog.set_directory(path),
        None => dialog,
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn pick_folder(
    owner: Owner,
    initial: Option<PathBuf>,
) -> anyhow::Result<Option<PathBuf>> {
    linux::select(owner, linux::Kind::Folder, initial.as_deref())
}

#[cfg(target_os = "macos")]
pub(crate) fn pick_folder(
    owner: Owner,
    initial: Option<PathBuf>,
) -> anyhow::Result<Option<PathBuf>> {
    macos::select(owner, macos::Kind::Folder, initial)
}

#[cfg(target_os = "linux")]
pub(crate) fn pick_image(
    owner: Owner,
    initial: Option<PathBuf>,
) -> anyhow::Result<Option<PathBuf>> {
    linux::select(owner, linux::Kind::Image, initial.as_deref())
}

#[cfg(target_os = "macos")]
pub(crate) fn pick_image(
    owner: Owner,
    initial: Option<PathBuf>,
) -> anyhow::Result<Option<PathBuf>> {
    macos::select(owner, macos::Kind::Image, initial)
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub(crate) fn pick_folder(
    _owner: Owner,
    _initial: Option<PathBuf>,
) -> anyhow::Result<Option<PathBuf>> {
    anyhow::bail!(tr("system-file-dialog-unavailable"))
}

/// Ask for a cropped copy's destination on a dedicated STA worker.
/// The caller must still validate the extension and create the file without overwriting.
#[cfg(windows)]
pub(crate) fn save_copy_path(
    _owner: Owner,
    source: &std::path::Path,
) -> Result<Option<PathBuf>, String> {
    use std::{
        ffi::OsString,
        os::windows::ffi::{OsStrExt, OsStringExt},
    };
    use windows::{
        Win32::{
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoTaskMemFree, CoUninitialize,
            },
            UI::Shell::{
                Common::COMDLG_FILTERSPEC, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR,
                FOS_OVERWRITEPROMPT, FileSaveDialog, IFileSaveDialog, IShellItem,
                SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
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
    fn wide(s: &std::ffi::OsStr) -> Result<Vec<u16>, String> {
        let mut v: Vec<_> = s.encode_wide().collect();
        if v.contains(&0) {
            return Err(tr("the-path-contains-an-invalid-null-character").into());
        }
        v.push(0);
        Ok(v)
    }
    let extension = source
        .extension()
        .filter(|s| !s.is_empty())
        .ok_or(tr("the-file-has-no-extension"))?;
    let stem = source
        .file_stem()
        .filter(|s| !s.is_empty())
        .ok_or(tr("the-file-has-no-name"))?;
    let mut filename = OsString::from(stem);
    filename.push("-crop.");
    filename.push(extension);
    let mut pattern = OsString::from("*.");
    pattern.push(extension);
    let filename = wide(&filename)?;
    let extension = wide(extension)?;
    let pattern = wide(&pattern)?;
    let label: Vec<u16> = "Stejný formát obrázku\0".encode_utf16().collect();
    let filter = [COMDLG_FILTERSPEC {
        pszName: PCWSTR(label.as_ptr()),
        pszSpec: PCWSTR(pattern.as_ptr()),
    }];
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(|e| e.to_string())?;
        let _apartment = Apartment;
        let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| e.to_string())?;
        let options = dialog.GetOptions().map_err(|e| e.to_string())?;
        dialog
            .SetOptions((options | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR) & !FOS_OVERWRITEPROMPT)
            .map_err(|e| e.to_string())?;
        dialog.SetFileTypes(&filter).map_err(|e| e.to_string())?;
        dialog
            .SetFileName(PCWSTR(filename.as_ptr()))
            .map_err(|e| e.to_string())?;
        dialog
            .SetDefaultExtension(PCWSTR(extension.as_ptr()))
            .map_err(|e| e.to_string())?;
        if let Some(parent) = source.parent() {
            let path = wide(parent.as_os_str())?;
            let mut folder =
                SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(path.as_ptr()), None).ok();
            // Shell providers may reject verbatim filesystem prefixes. Retry in shell
            // parsing form while retaining the original UTF-16 code units.
            if folder.is_none() && path.starts_with(&[92, 92, 63, 92]) {
                let mut shell_path = if path.get(4..8) == Some(&[85, 78, 67, 92]) {
                    let mut unc = vec![92, 92];
                    unc.extend_from_slice(&path[8..]);
                    unc
                } else {
                    path[4..].to_vec()
                };
                if shell_path.last() != Some(&0) {
                    shell_path.push(0);
                }
                folder = SHCreateItemFromParsingName::<_, _, IShellItem>(
                    PCWSTR(shell_path.as_ptr()),
                    None,
                )
                .ok();
            }
            if let Some(folder) = folder {
                let _ = dialog.SetFolder(&folder);
            }
        }
        if let Err(error) = dialog.Show(None) {
            if error.code().0 as u32 == 0x8007_04c7 {
                return Ok(None);
            }
            return Err(error.to_string());
        }
        let item = dialog.GetResult().map_err(|e| e.to_string())?;
        let path = TaskString(
            item.GetDisplayName(SIGDN_FILESYSPATH)
                .map_err(|e| e.to_string())?,
        );
        let len = (0..).take_while(|&i| *path.0.0.add(i) != 0).count();
        Ok(Some(PathBuf::from(OsString::from_wide(
            std::slice::from_raw_parts(path.0.0, len),
        ))))
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn save_copy_path(
    owner: Owner,
    source: &std::path::Path,
) -> Result<Option<PathBuf>, String> {
    linux::select(owner, linux::Kind::CropCopy, Some(source)).map_err(|error| error.to_string())
}

#[cfg(target_os = "macos")]
pub(crate) fn save_copy_path(
    owner: Owner,
    source: &std::path::Path,
) -> Result<Option<PathBuf>, String> {
    let (extension, name) = crop_copy_name(source).map_err(|error| error.to_string())?;
    macos::select(
        owner,
        macos::Kind::CropCopy {
            extension: extension.to_owned(),
            name,
        },
        source.parent().map(PathBuf::from),
    )
    .map_err(|error| error.to_string())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn crop_copy_name(source: &std::path::Path) -> anyhow::Result<(&str, String)> {
    let extension = source
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| anyhow::anyhow!(tr("the-file-has-no-extension")))?;
    let stem = source
        .file_stem()
        .ok_or_else(|| anyhow::anyhow!(tr("the-file-has-no-name")))?;
    Ok((
        extension,
        format!("{}-crop.{extension}", stem.to_string_lossy()),
    ))
}

#[cfg(target_os = "linux")]
fn choose_crop_destination(source: &std::path::Path) -> anyhow::Result<Option<PathBuf>> {
    let (extension, name) = crop_copy_name(source)?;
    Ok(
        dialog(tr("save-cropped-copy"), source.parent().map(PathBuf::from))
            .add_filter(tr("same-image-format"), &[extension])
            .set_file_name(name)
            .save_file(),
    )
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub(crate) fn save_copy_path(
    _owner: Owner,
    _source: &std::path::Path,
) -> Result<Option<PathBuf>, String> {
    Err(tr("system-file-dialog-unavailable").into())
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests {
    use super::*;

    #[test]
    fn native_picker_rejects_another_request_until_it_closes() {
        let path = PathBuf::from("chosen.png");
        let selected = run_dialog(|| {
            assert!(
                run_dialog(|| panic!("opened a second native dialog"))
                    .unwrap()
                    .is_none()
            );
            Ok(Some(path.clone()))
        })
        .unwrap();
        assert_eq!(selected, Some(path));
        assert!(
            run_dialog(|| Ok(Some(PathBuf::from("next.png"))))
                .unwrap()
                .is_some()
        );
    }
}
