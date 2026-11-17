//! First-run installation. Elevated mode accepts no paths from the command line.
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallMode {
    CurrentUser,
    AllUsers,
    Portable,
}
#[derive(Clone, Debug)]
pub struct InstallRequest {
    pub mode: InstallMode,
    pub start_menu_shortcut: bool,
    pub desktop_shortcut: bool,
}
#[derive(Clone, Debug)]
pub struct InstallPaths {
    pub current_user: PathBuf,
    pub all_users: PathBuf,
    pub portable: PathBuf,
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::MetadataExt,
    };
    use windows::{
        Win32::{
            Foundation::CloseHandle,
            System::{
                Com::{
                    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance,
                    CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile,
                },
                Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject},
            },
            UI::{
                Shell::{
                    FOLDERID_CommonPrograms, FOLDERID_Desktop, FOLDERID_LocalAppData,
                    FOLDERID_ProgramFiles, FOLDERID_Programs, FOLDERID_PublicDesktop, IShellLinkW,
                    IsUserAnAdmin, KF_FLAG_DEFAULT, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
                    SHGetKnownFolderPath, ShellExecuteExW, ShellLink,
                },
                WindowsAndMessaging::SW_SHOWNORMAL,
            },
        },
        core::{GUID, Interface, PCWSTR, w},
    };

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(Some(0)).collect()
    }
    fn known(id: &GUID) -> Result<PathBuf, String> {
        unsafe {
            let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).map_err(|e| e.to_string())?;
            let mut n = 0;
            while *p.0.add(n) != 0 {
                n += 1;
            }
            let result = PathBuf::from(std::ffi::OsString::from_wide(std::slice::from_raw_parts(
                p.0, n,
            )));
            CoTaskMemFree(Some(p.0.cast()));
            Ok(result)
        }
    }
    fn target(base: PathBuf) -> PathBuf {
        base.join("ATomSoft")
            .join("ImageViewer")
            .join("ATomImageViewer.exe")
    }
    pub fn paths() -> Result<InstallPaths, String> {
        Ok(InstallPaths {
            current_user: target(known(&FOLDERID_LocalAppData)?.join("Programs")),
            all_users: target(known(&FOLDERID_ProgramFiles)?),
            portable: std::env::current_exe().map_err(|e| e.to_string())?,
        })
    }
    // Reject junctions, symlinks and other reparse points on every existing component.
    fn reject_reparse(path: &Path) -> Result<(), String> {
        for component in path.ancestors() {
            match std::fs::symlink_metadata(component) {
                Ok(meta) if meta.file_attributes() & 0x400 != 0 => {
                    return Err(format!(
                        "Instalační cesta obsahuje přesměrování: {}",
                        component.display()
                    ));
                }
                Ok(_) => (),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(e) => return Err(e.to_string()),
            }
        }
        Ok(())
    }
    fn copy_atomic(source: &Path, target: &Path) -> Result<(), String> {
        reject_reparse(target)?;
        let dir = target.parent().ok_or("Chybí instalační složka")?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        reject_reparse(target)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        let mut src = std::fs::File::open(source).map_err(|e| e.to_string())?;
        std::io::copy(&mut src, &mut temp).map_err(|e| e.to_string())?;
        temp.as_file().sync_all().map_err(|e| e.to_string())?;
        reject_reparse(target)?;
        temp.persist(target).map_err(|e| e.error.to_string())?;
        Ok(())
    }
    fn elevated_copy(request: &InstallRequest) -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let filename = wide(&exe);
        let params = match (request.start_menu_shortcut, request.desktop_shortcut) {
            (false, false) => w!("--internal-install-all-users"),
            (true, false) => w!("--internal-install-all-users --start-menu"),
            (false, true) => w!("--internal-install-all-users --desktop"),
            (true, true) => w!("--internal-install-all-users --start-menu --desktop"),
        };
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            lpVerb: w!("runas"),
            lpFile: PCWSTR(filename.as_ptr()),
            lpParameters: params,
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        unsafe {
            ShellExecuteExW(&mut info)
                .map_err(|e| format!("Instalaci se zvýšenými oprávněními nelze spustit: {e}"))?;
            let wait = WaitForSingleObject(info.hProcess, INFINITE);
            let mut code = 1;
            let result = GetExitCodeProcess(info.hProcess, &mut code);
            let _ = CloseHandle(info.hProcess);
            if wait.0 != 0 {
                return Err("Čekání na instalaci selhalo".into());
            }
            result.map_err(|e| e.to_string())?;
            if code != 0 {
                return Err(format!(
                    "Instalace pro všechny uživatele selhala (kód {code})."
                ));
            }
        }
        Ok(())
    }
    fn shortcut(dir: &Path, target: &Path) -> Result<(), String> {
        let destination = dir.join("ATomImageViewer.lnk");
        reject_reparse(&destination)?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        reject_reparse(dir)?;
        let temp = tempfile::Builder::new()
            .suffix(".lnk")
            .tempfile_in(dir)
            .map_err(|e| e.to_string())?;
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .ok()
            .map_err(|e| e.to_string())?;
        let result = (|| unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| e.to_string())?;
            let exe = wide(target);
            let working = wide(target.parent().ok_or("Chybí instalační složka")?);
            link.SetPath(PCWSTR(exe.as_ptr()))
                .map_err(|e| e.to_string())?;
            link.SetWorkingDirectory(PCWSTR(working.as_ptr()))
                .map_err(|e| e.to_string())?;
            link.SetIconLocation(PCWSTR(exe.as_ptr()), 0)
                .map_err(|e| e.to_string())?;
            link.SetDescription(w!("ATomImageViewer - ATomSoft"))
                .map_err(|e| e.to_string())?;
            let persist: IPersistFile = link
                .cast()
                .map_err(|e: windows::core::Error| e.to_string())?;
            let path = wide(temp.path());
            persist
                .Save(PCWSTR(path.as_ptr()), true)
                .map_err(|e| e.to_string())?;
            reject_reparse(&destination)?;
            temp.persist(destination).map_err(|e| e.error.to_string())?;
            Ok(())
        })();
        unsafe { CoUninitialize() };
        result
    }
    fn prepare_portable_config(executable: &Path) -> Result<(), String> {
        let dir = executable
            .parent()
            .ok_or("Chybí složka aplikace")?
            .join("config");
        let created = !dir.exists();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let result = (|| {
            use std::io::Write;
            let mut probe = tempfile::NamedTempFile::new_in(&dir).map_err(|e| e.to_string())?;
            probe.write_all(b"probe").map_err(|e| e.to_string())?;
            probe.as_file().sync_all().map_err(|e| e.to_string())?;
            probe.close().map_err(|e| e.to_string())
        })();
        if result.is_err() && created {
            let _ = std::fs::remove_dir(&dir);
        }
        result
    }
    pub fn perform(request: &InstallRequest) -> Result<PathBuf, String> {
        if unsafe { IsUserAnAdmin().as_bool() } {
            return Err("Spusťte aplikaci běžně, bez oprávnění správce.".into());
        }
        let paths = paths()?;
        let target = match request.mode {
            InstallMode::CurrentUser => paths.current_user,
            InstallMode::AllUsers => paths.all_users,
            InstallMode::Portable => paths.portable.clone(),
        };
        match request.mode {
            InstallMode::CurrentUser => {
                if target != paths.portable {
                    copy_atomic(&paths.portable, &target)?;
                }
            }
            InstallMode::AllUsers => {
                if target != paths.portable {
                    elevated_copy(request)?;
                }
            }
            InstallMode::Portable => (),
        }
        if request.mode != InstallMode::AllUsers && request.start_menu_shortcut {
            shortcut(&known(&FOLDERID_Programs)?, &target)?;
        }
        if request.mode != InstallMode::AllUsers && request.desktop_shortcut {
            shortcut(&known(&FOLDERID_Desktop)?, &target)?;
        }
        if request.mode == InstallMode::Portable {
            prepare_portable_config(&target)?;
        }
        Ok(target)
    }
    pub fn dispatch() -> Option<i32> {
        let mut arguments = std::env::args_os().skip(1);
        if arguments
            .next()
            .is_some_and(|a| a == "--internal-install-all-users")
        {
            let args: Vec<_> =
                std::iter::once(std::ffi::OsString::from("--internal-install-all-users"))
                    .chain(arguments)
                    .collect();
            let valid = args.len() <= 3
                && args
                    .iter()
                    .skip(1)
                    .all(|a| a == "--start-menu" || a == "--desktop")
                && (args.len() < 3 || args[1] != args[2]);
            return Some(
                if valid
                    && (|| {
                        let source = std::env::current_exe().map_err(|e| e.to_string())?;
                        let target = paths()?.all_users;
                        copy_atomic(&source, &target)?;
                        if args.iter().any(|a| a == "--start-menu") {
                            shortcut(&known(&FOLDERID_CommonPrograms)?, &target)?;
                        }
                        if args.iter().any(|a| a == "--desktop") {
                            shortcut(&known(&FOLDERID_PublicDesktop)?, &target)?;
                        }
                        Ok::<(), String>(())
                    })()
                    .is_ok()
                {
                    0
                } else {
                    1
                },
            );
        }
        None
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn native_shortcut_round_trips_target() {
            let dir = tempfile::tempdir().unwrap();
            let target = std::env::current_exe().unwrap();
            shortcut(dir.path(), &target).expect("create temporary shortcut through COM");
            unsafe {
                use windows::Win32::System::Com::STGM_READ;
                CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
                let link: IShellLinkW =
                    CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
                let persist: IPersistFile = link.cast().unwrap();
                let path = wide(&dir.path().join("ATomImageViewer.lnk"));
                persist.Load(PCWSTR(path.as_ptr()), STGM_READ).unwrap();
                let mut buffer = [0u16; 32768];
                link.GetPath(&mut buffer, std::ptr::null_mut(), 0).unwrap();
                let end = buffer.iter().position(|&c| c == 0).unwrap();
                let loaded = PathBuf::from(std::ffi::OsString::from_wide(&buffer[..end]));
                assert_eq!(loaded, target);
                drop(persist);
                drop(link);
                CoUninitialize();
            }
        }
        #[test]
        fn portable_config_is_created_and_probe_is_removed() {
            let dir = tempfile::tempdir().unwrap();
            let config = dir.path().join("config");
            prepare_portable_config(&dir.path().join("app.exe")).unwrap();
            assert!(config.is_dir());
            assert_eq!(std::fs::read_dir(config).unwrap().count(), 0);
        }
        #[test]
        fn portable_config_failure_preserves_existing_file() {
            let dir = tempfile::tempdir().unwrap();
            let config = dir.path().join("config");
            std::fs::write(&config, b"existing").unwrap();
            assert!(prepare_portable_config(&dir.path().join("app.exe")).is_err());
            assert_eq!(std::fs::read(config).unwrap(), b"existing");
        }
        #[test]
        fn failed_copy_preserves_existing_target() {
            let dir = tempfile::tempdir().unwrap();
            let destination = dir.path().join("app.exe");
            std::fs::write(&destination, b"old").unwrap();
            assert!(copy_atomic(&dir.path().join("missing.exe"), &destination).is_err());
            assert_eq!(std::fs::read(destination).unwrap(), b"old");
        }
        #[test]
        fn existing_reparse_ancestor_is_rejected_when_symlinks_are_available() {
            let dir = tempfile::tempdir().unwrap();
            let real = dir.path().join("real");
            let link = dir.path().join("link");
            std::fs::create_dir(&real).unwrap();
            if std::os::windows::fs::symlink_dir(&real, &link).is_ok() {
                assert!(reject_reparse(&link.join("app.exe")).is_err());
            }
        }
        #[test]
        fn copy_replaces_only_after_staging() {
            let dir = tempfile::tempdir().unwrap();
            let source = dir.path().join("source.exe");
            let destination = dir.path().join("nested").join("app.exe");
            std::fs::write(&source, b"new").unwrap();
            copy_atomic(&source, &destination).unwrap();
            assert_eq!(std::fs::read(destination).unwrap(), b"new");
        }
    }
}
#[cfg(windows)]
pub use native::{paths, perform};
#[cfg(windows)]
pub fn dispatch_internal_install() -> Option<i32> {
    native::dispatch()
}

#[cfg(not(windows))]
pub fn paths() -> Result<InstallPaths, String> {
    Err("Instalace je dostupná pouze ve Windows".into())
}
#[cfg(not(windows))]
pub fn perform(_: &InstallRequest) -> Result<PathBuf, String> {
    Err("Instalace je dostupná pouze ve Windows".into())
}
#[cfg(not(windows))]
pub fn dispatch_internal_install() -> Option<i32> {
    None
}
