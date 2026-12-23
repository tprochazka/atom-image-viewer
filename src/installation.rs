//! First-run installation. Elevated mode accepts no paths from the command line.
#[cfg(windows)]
use crate::localization::{format as trf, text as tr};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};

pub(crate) const START_SHORTCUT_FAILURE: &str = "the-app-is-ready-but-the-start-menu";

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
const PREPARING: u8 = 0;
const PUBLISHING: u8 = 1;
const CANCELLED: u8 = 2;
#[cfg(windows)]
const HELPER_OWNS_INSTALL: u8 = 3;

#[derive(Clone, Default)]
pub(crate) struct InstallControl(Arc<AtomicU8>);

impl InstallControl {
    pub(crate) fn allow_close(&self) -> bool {
        // A close before publishing cancels in-process work. Once a separate
        // helper owns the write it may finish even after the wizard exits.
        self.0
            .compare_exchange(PREPARING, CANCELLED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
            || self.0.load(Ordering::Acquire) != PUBLISHING
    }

    #[cfg(windows)]
    fn begin(&self, phase: u8) -> Result<(), Failure> {
        self.0
            .compare_exchange(PREPARING, phase, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| ())
            .map_err(|_| Failure::new(Stage::Prepare, tr("installation-was-cancelled")))
    }
}

#[cfg(windows)]
#[derive(Clone, Copy)]
#[repr(u32)]
enum Stage {
    Prepare = 2,
    PublishApplication = 3,
    PublishStart = 4,
    PublishDesktop = 5,
}

#[cfg(windows)]
impl Stage {
    fn message(self) -> &'static str {
        match self {
            Self::Prepare => tr("could-not-prepare-the-installation"),
            Self::PublishApplication => tr("could-not-save-the-application-to-the-destination"),
            Self::PublishStart => tr(START_SHORTCUT_FAILURE),
            Self::PublishDesktop => tr("the-app-is-ready-but-the-desktop-shortcut"),
        }
    }

    #[cfg(windows)]
    fn from_code(code: u32) -> Option<Self> {
        match code {
            2 => Some(Self::Prepare),
            3 => Some(Self::PublishApplication),
            4 => Some(Self::PublishStart),
            5 => Some(Self::PublishDesktop),
            _ => None,
        }
    }
}

#[cfg(windows)]
struct Failure {
    stage: Stage,
    detail: String,
}

#[cfg(windows)]
impl Failure {
    fn new(stage: Stage, detail: impl Into<String>) -> Self {
        Self {
            stage,
            detail: detail.into(),
        }
    }
}

#[cfg(windows)]
impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.stage.message(), self.detail)
    }
}
#[cfg(test)]
#[derive(Clone, Debug)]
pub struct InstallPaths {
    pub current_user: PathBuf,
    pub all_users: PathBuf,
    pub portable: PathBuf,
}

pub(crate) fn is_managed_executable(exe: &Path) -> bool {
    installed_target_matches(
        exe,
        [
            std::env::var_os("LOCALAPPDATA").map(|path| PathBuf::from(path).join("Programs")),
            std::env::var_os("ProgramFiles").map(PathBuf::from),
            std::env::var_os("ProgramFiles(x86)").map(PathBuf::from),
        ]
        .into_iter()
        .flatten(),
    )
}

fn installed_target_matches(exe: &Path, bases: impl IntoIterator<Item = PathBuf>) -> bool {
    bases.into_iter().any(|base| same_path(exe, &target(base)))
}

fn target(base: PathBuf) -> PathBuf {
    base.join("ATomSoft")
        .join("ImageViewer")
        .join("ATomImageViewer.exe")
}

fn same_path(left: &Path, right: &Path) -> bool {
    fn key(path: &Path) -> Option<String> {
        path.to_str()?;
        Some(
            crate::path_display::display_path(path)
                .replace('/', "\\")
                .to_lowercase(),
        )
    }
    left == right || key(left).zip(key(right)).is_some_and(|(a, b)| a == b)
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::{MetadataExt, OpenOptionsExt},
    };
    use windows::{
        Win32::{
            Foundation::{CloseHandle, ERROR_CANCELLED, WAIT_OBJECT_0, WAIT_TIMEOUT},
            Storage::FileSystem::GetLongPathNameW,
            System::{
                Com::{
                    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance,
                    CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ,
                },
                Threading::{GetExitCodeProcess, WaitForSingleObject},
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
    pub fn path(mode: InstallMode) -> Result<PathBuf, String> {
        match mode {
            InstallMode::CurrentUser => {
                let local = known(&FOLDERID_LocalAppData).map_err(|e| {
                    trf(
                        "the-local-data-folder-is-unavailable",
                        &[("e", (e).to_string())],
                    )
                })?;
                Ok(target(local.join("Programs")))
            }
            InstallMode::AllUsers => {
                let common = known(&FOLDERID_ProgramFiles).map_err(|e| {
                    trf(
                        "the-program-files-folder-is-unavailable",
                        &[("e", (e).to_string())],
                    )
                })?;
                Ok(target(common))
            }
            InstallMode::Portable => current_exe(),
        }
    }
    fn current_exe() -> Result<PathBuf, String> {
        std::env::current_exe().map_err(|e| {
            trf(
                "the-path-to-the-running-app-is-unavailable",
                &[("e", (e).to_string())],
            )
        })
    }
    // Reject junctions, symlinks and other reparse points on every existing component.
    fn reject_reparse(path: &Path) -> Result<(), String> {
        for component in path.ancestors() {
            match std::fs::symlink_metadata(component) {
                Ok(meta) if meta.file_attributes() & 0x400 != 0 => {
                    return Err(trf(
                        "the-installation-path-contains-a-redirect",
                        &[("a", (component.display()).to_string())],
                    ));
                }
                Ok(_) => (),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(e) => return Err(e.to_string()),
            }
        }
        Ok(())
    }
    fn stage_copy(source: &Path, target: &Path) -> Result<StagedFile, String> {
        reject_reparse(target)?;
        let dir = target
            .parent()
            .ok_or(tr("the-installation-folder-is-missing"))?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        reject_reparse(target)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        let mut src = std::fs::File::open(source).map_err(|e| e.to_string())?;
        std::io::copy(&mut src, &mut temp).map_err(|e| e.to_string())?;
        temp.as_file().sync_all().map_err(|e| e.to_string())?;
        Ok(StagedFile {
            temp,
            destination: target.to_owned(),
        })
    }
    struct StagedFile {
        temp: tempfile::NamedTempFile,
        destination: PathBuf,
    }

    impl StagedFile {
        fn publish(self) -> Result<(), String> {
            reject_reparse(&self.destination)?;
            self.temp
                .persist(&self.destination)
                .map_err(|e| e.error.to_string())?;
            Ok(())
        }
    }
    fn elevated_copy(
        request: &InstallRequest,
        exe: &Path,
        control: &InstallControl,
    ) -> Result<(), String> {
        let filename = wide(exe);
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
        control
            .begin(HELPER_OWNS_INSTALL)
            .map_err(|e| e.to_string())?;
        unsafe {
            ShellExecuteExW(&mut info).map_err(|e| {
                if e.code() == windows::core::HRESULT::from_win32(ERROR_CANCELLED.0) {
                    tr("elevation-was-cancelled").to_owned()
                } else {
                    trf(
                        "could-not-start-the-elevated-installer",
                        &[("e", (e).to_string())],
                    )
                }
            })?;
            if info.hProcess.is_invalid() {
                return Err(tr("could-not-check-the-status-of-the-system").into());
            }
            // The helper owns the writes. Never terminate it just because a
            // redirected folder or administrative operation takes longer.
            let wait = WaitForSingleObject(info.hProcess, 30_000);
            let mut code = 1;
            let result =
                (wait == WAIT_OBJECT_0).then(|| GetExitCodeProcess(info.hProcess, &mut code));
            let _ = CloseHandle(info.hProcess);
            if wait == WAIT_TIMEOUT {
                return Err(tr("system-wide-installation-is-still-running-and-will").into());
            }
            result
                .ok_or(tr("could-not-determine-the-result-of-the-system"))?
                .map_err(|e| e.to_string())?;
            if code != 0 {
                return Err(Stage::from_code(code)
                    .map(|stage| stage.message().to_owned())
                    .unwrap_or_else(|| {
                        trf(
                            "installation-for-all-users-failed-code",
                            &[("code", (code).to_string())],
                        )
                    }));
            }
        }
        Ok(())
    }
    const VIEWER_SHORTCUT: &str = "ATom Image Viewer.lnk";
    const LEGACY_SHORTCUT: &str = "ATomImageViewer.lnk";

    fn stage_shortcut(destination: PathBuf, target: &Path) -> Result<StagedFile, String> {
        reject_reparse(&destination)?;
        verify_shortcut_owner(&destination, target)?;
        let dir = destination
            .parent()
            .ok_or(tr("the-shortcut-folder-is-missing"))?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        reject_reparse(dir)?;
        let temp = tempfile::Builder::new()
            .suffix(".lnk")
            .tempfile_in(dir)
            .map_err(|e| e.to_string())?;
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .ok()
            .map_err(|e| e.to_string())?;
        let result: Result<(), String> = (|| unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| e.to_string())?;
            let exe = wide(target);
            let working = wide(
                target
                    .parent()
                    .ok_or(tr("the-installation-folder-is-missing"))?,
            );
            link.SetPath(PCWSTR(exe.as_ptr()))
                .map_err(|e| e.to_string())?;
            link.SetWorkingDirectory(PCWSTR(working.as_ptr()))
                .map_err(|e| e.to_string())?;
            link.SetIconLocation(PCWSTR(exe.as_ptr()), 0)
                .map_err(|e| e.to_string())?;
            let id = crate::identity::app();
            let description = format!("{} - {}", id.display_name, id.manufacturer)
                .encode_utf16()
                .chain(Some(0))
                .collect::<Vec<_>>();
            link.SetDescription(PCWSTR(description.as_ptr()))
                .map_err(|e| e.to_string())?;
            let persist: IPersistFile = link
                .cast()
                .map_err(|e: windows::core::Error| e.to_string())?;
            let path = wide(temp.path());
            persist
                .Save(PCWSTR(path.as_ptr()), true)
                .map_err(|e| e.to_string())?;
            Ok(())
        })();
        unsafe { CoUninitialize() };
        result?;
        Ok(StagedFile { temp, destination })
    }

    fn verify_shortcut_owner(path: &Path, target: &Path) -> Result<(), String> {
        match std::fs::symlink_metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Ok(meta) if meta.is_file() && shortcut_points_to(path, target) => Ok(()),
            Ok(_) => Err(trf(
                "a-different-shortcut-already-exists-at-the-destination",
                &[("a", (path.display()).to_string())],
            )),
            Err(e) => Err(e.to_string()),
        }
    }

    fn shortcut_points_to(path: &Path, target: &Path) -> bool {
        // Read the stored target through COM without resolving or launching it.
        if unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_err() {
            return false;
        }
        let loaded = (|| unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            let persist: IPersistFile = link.cast()?;
            let path = wide(path);
            persist.Load(PCWSTR(path.as_ptr()), STGM_READ)?;
            let mut buffer = [0u16; 32768];
            link.GetPath(&mut buffer, std::ptr::null_mut(), 0)?;
            let end = buffer
                .iter()
                .position(|&unit| unit == 0)
                .unwrap_or(buffer.len());
            Ok::<_, windows::core::Error>(PathBuf::from(std::ffi::OsString::from_wide(
                &buffer[..end],
            )))
        })();
        unsafe { CoUninitialize() };
        loaded.is_ok_and(|path| shortcut_targets_match(&path, target))
    }

    fn shortcut_targets_match(left: &Path, right: &Path) -> bool {
        fn expand_short_name(path: &Path) -> PathBuf {
            if !path.is_absolute() || !path.as_os_str().as_encoded_bytes().contains(&b'~') {
                return path.to_owned();
            }
            let input = wide(path);
            let mut buffer = vec![0u16; 32768];
            // The input is NUL-terminated and the output buffer remains writable.
            let length = unsafe { GetLongPathNameW(PCWSTR(input.as_ptr()), Some(&mut buffer)) };
            if length == 0 || length as usize >= buffer.len() {
                return path.to_owned();
            }
            PathBuf::from(std::ffi::OsString::from_wide(&buffer[..length as usize]))
        }

        // Shell links can return the long spelling of the 8.3 path they were
        // given. Expand names only, without resolving junctions as aliases.
        same_path(left, right) || same_path(&expand_short_name(left), &expand_short_name(right))
    }

    fn publish_shortcut(staged: StagedFile, target: &Path) -> Result<(), String> {
        let StagedFile { temp, destination } = staged;
        reject_reparse(&destination)?;
        if !shortcut_points_to(&destination, target) {
            // An existing link to the same EXE already satisfies a retry.
            // Publish new links without overwriting anything that arrived after staging.
            temp.persist_noclobber(&destination)
                .map_err(|e| e.error.to_string())?;
        }
        shortcut_points_to(&destination, target)
            .then_some(())
            .ok_or_else(|| {
                trf(
                    "could-not-verify-the-shortcut-target",
                    &[("a", (destination.display()).to_string())],
                )
            })
    }

    fn cleanup_start_links(programs: &Path, target: &Path) {
        for path in [
            programs.join(LEGACY_SHORTCUT),
            programs.join("ATomSoft").join(LEGACY_SHORTCUT),
        ] {
            if reject_reparse(&path).is_ok() && shortcut_points_to(&path, target) {
                // The verified new link is usable even if a legacy link is locked.
                let _ = std::fs::remove_file(path);
            }
        }
    }
    fn prepare_portable_config(executable: &Path) -> Result<(), String> {
        let dir = executable
            .parent()
            .ok_or(tr("the-application-folder-is-missing"))?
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
    pub(crate) fn perform(
        request: &InstallRequest,
        control: &InstallControl,
    ) -> Result<PathBuf, String> {
        if unsafe { IsUserAnAdmin().as_bool() } {
            return Err(tr("run-the-application-without-administrator-privileges").into());
        }
        let source = current_exe()?;
        let target = if request.mode == InstallMode::Portable {
            source.clone()
        } else {
            path(request.mode)?
        };
        if request.mode == InstallMode::AllUsers {
            elevated_copy(request, &source, control)?;
        } else {
            install_files(request, &source, &target, control).map_err(|e| e.to_string())?;
        }
        Ok(target)
    }

    fn install_files(
        request: &InstallRequest,
        source: &Path,
        target: &Path,
        control: &InstallControl,
    ) -> Result<(), Failure> {
        let preparing = |detail| Failure::new(Stage::Prepare, detail);
        let common = request.mode == InstallMode::AllUsers;
        let programs = request
            .start_menu_shortcut
            .then(|| {
                known(if common {
                    &FOLDERID_CommonPrograms
                } else {
                    &FOLDERID_Programs
                })
                .map_err(|e| preparing(trf("start-menu-folder", &[("e", (e).to_string())])))
            })
            .transpose()?;
        let desktop = request
            .desktop_shortcut
            .then(|| {
                known(if common {
                    &FOLDERID_PublicDesktop
                } else {
                    &FOLDERID_Desktop
                })
                .map_err(|e| preparing(trf("desktop-folder", &[("e", (e).to_string())])))
            })
            .transpose()?;
        let start = programs
            .map(|base| {
                stage_shortcut(base.join("ATomSoft").join(VIEWER_SHORTCUT), target)
                    .map(|staged| (staged, base))
                    .map_err(|e| preparing(trf("start-menu-shortcut", &[("e", (e).to_string())])))
            })
            .transpose()?;
        let desktop = desktop
            .map(|base| {
                stage_shortcut(base.join(VIEWER_SHORTCUT), target)
                    .map_err(|e| preparing(trf("desktop-shortcut", &[("e", (e).to_string())])))
            })
            .transpose()?;

        // A timed-out elevated helper can finish independently. Its copy may
        // not overlap with another installer publishing to the same target.
        let _target_lock = if request.mode == InstallMode::Portable {
            None
        } else {
            Some(lock_target(target).map_err(preparing)?)
        };
        let executable = stage_executable(source, target).map_err(preparing)?;

        // Publish only after every requested link and the new binary are
        // staged. A later link failure reports what was already installed.
        control.begin(PUBLISHING)?;
        if request.mode == InstallMode::Portable {
            prepare_portable_config(target)
                .map_err(|e| Failure::new(Stage::PublishApplication, e))?;
        }
        publish_install(executable, start, desktop, target)
    }

    fn publish_install(
        executable: Option<StagedFile>,
        start: Option<(StagedFile, PathBuf)>,
        desktop: Option<StagedFile>,
        target: &Path,
    ) -> Result<(), Failure> {
        if let Some(executable) = executable {
            executable
                .publish()
                .map_err(|e| Failure::new(Stage::PublishApplication, e))?;
        }
        if let Some((start, programs)) = start {
            publish_shortcut(start, target).map_err(|e| Failure::new(Stage::PublishStart, e))?;
            cleanup_start_links(&programs, target);
        }
        if let Some(desktop) = desktop {
            publish_shortcut(desktop, target)
                .map_err(|e| Failure::new(Stage::PublishDesktop, e))?;
        }
        Ok(())
    }

    fn stage_executable(source: &Path, target: &Path) -> Result<Option<StagedFile>, String> {
        if same_path(source, target) {
            return Ok(None);
        }
        reject_reparse(target)?;
        // A retry after a shortcut error can complete even if the already
        // installed copy is running and Windows won't let us replace its file.
        if crate::files::compare_file_contents(source, target).is_ok_and(|same| same) {
            return Ok(None);
        }
        stage_copy(source, target).map(Some)
    }

    fn lock_target(target: &Path) -> Result<std::fs::File, String> {
        let dir = target
            .parent()
            .ok_or(tr("the-installation-folder-is-missing"))?;
        let lock_path = dir.join(".atomviewer-install.lock");
        reject_reparse(&lock_path)?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        reject_reparse(&lock_path)?;
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)
            .map_err(|e| e.to_string())?;
        lock.try_lock().map_err(|e| {
            trf(
                "the-destination-is-unavailable-or-another-installation-is",
                &[("e", (e).to_string())],
            )
        })?;
        Ok(lock)
    }
    pub(crate) fn update_needs_elevation() -> bool {
        static ELEVATION: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ELEVATION.get_or_init(|| {
            current_exe()
                .ok()
                .zip(path(InstallMode::AllUsers).ok())
                .is_some_and(|(exe, all_users)| same_path(&exe, &all_users))
        })
    }

    pub(crate) fn launch_update(
        package: crate::updates::Package,
        restart: bool,
    ) -> anyhow::Result<()> {
        // Keep the verified file read-only until CreateProcess has opened it.
        let locked = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&package.path)?;
        crate::updates::verify_windows_package(&package.path, &locked, &package.version)?;
        // Run a copy of the trusted, currently installed updater. The new
        // payload is data until it has been verified and safely installed.
        let helper = package.directory.path().join("AtomViewerUpdater.exe");
        std::fs::copy(std::env::current_exe()?, &helper)?;
        let ready = package.directory.path().join("ready");
        let mut command = std::process::Command::new(&helper);
        command
            .arg("--internal-apply-update")
            .arg(std::process::id().to_string())
            .arg(package.version.to_string());
        if restart {
            command.arg("--restart");
        }
        let mut child = command.spawn()?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !ready.is_file() {
            if child.try_wait()?.is_some() || std::time::Instant::now() >= deadline {
                anyhow::bail!("The update launcher did not attach to the viewer");
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let _ = package.directory.keep();
        Ok(())
    }

    fn apply_update(pid: u32, version: semver::Version, restart: bool) -> Result<(), String> {
        use windows::{
            Win32::System::Threading::{
                OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
                PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW,
            },
            core::PWSTR,
        };
        struct Process(windows::Win32::Foundation::HANDLE);
        impl Drop for Process {
            fn drop(&mut self) {
                let _ = unsafe { CloseHandle(self.0) };
            }
        }
        let process = Process(unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                pid,
            )
            .map_err(|error| error.to_string())?
        });
        let mut buffer = vec![0u16; 32_768];
        let mut length = buffer.len() as u32;
        unsafe {
            QueryFullProcessImageNameW(
                process.0,
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &mut length,
            )
        }
        .map_err(|error| error.to_string())?;
        let destination = PathBuf::from(std::ffi::OsString::from_wide(&buffer[..length as usize]));
        let all_users = same_path(&destination, &path(InstallMode::AllUsers)?);
        if !is_managed_executable(&destination)
            && !destination
                .parent()
                .is_some_and(|dir| dir.join("config").is_dir())
            && crate::settings::config_override().is_none()
        {
            return Err(tr("update-install-failed").into());
        }
        reject_reparse(&destination)?;
        let helper = current_exe()?;
        if !crate::files::compare_file_contents(&helper, &destination).is_ok_and(|same| same) {
            return Err(tr("update-install-failed").into());
        }
        let source = helper.with_file_name("ATomImageViewer.exe");
        let locked = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&source)
            .map_err(|error| error.to_string())?;
        crate::updates::verify_windows_package(&source, &locked, &version)
            .map_err(|error| error.to_string())?;
        let original = std::fs::metadata(&destination).map_err(|error| error.to_string())?;
        let ready = helper.with_file_name("ready");
        std::fs::File::create_new(&ready).map_err(|error| error.to_string())?;
        if unsafe { WaitForSingleObject(process.0, 60_000) } != WAIT_OBJECT_0 {
            return Err(tr("update-install-failed").into());
        }

        let _target_lock = if all_users {
            None
        } else {
            Some(lock_target(&destination)?)
        };
        let observed = std::fs::metadata(&destination).map_err(|error| error.to_string())?;
        if observed.len() != original.len() || observed.modified().ok() != original.modified().ok()
        {
            return Err(tr("update-install-failed").into());
        }
        if all_users {
            elevated_copy(
                &InstallRequest {
                    mode: InstallMode::AllUsers,
                    start_menu_shortcut: false,
                    desktop_shortcut: false,
                },
                &source,
                &InstallControl::default(),
            )
        } else {
            stage_copy(&source, &destination)?.publish()
        }?;
        if restart {
            std::process::Command::new(&destination)
                .spawn()
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    pub(crate) fn report_update_error() {
        let title: Vec<_> = crate::identity::app()
            .display_name
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let message = std::ffi::OsStr::new(tr("update-install-failed"))
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>();
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
            MessageBoxW(
                None,
                PCWSTR(message.as_ptr()),
                PCWSTR(title.as_ptr()),
                MB_OK | MB_ICONERROR,
            );
        }
    }

    pub fn dispatch() -> Option<i32> {
        let mut arguments = std::env::args_os().skip(1);
        let command = arguments.next()?;
        if command == "--internal-apply-update" {
            let pid = arguments
                .next()
                .and_then(|value| value.to_str()?.parse().ok());
            let version = arguments
                .next()
                .and_then(|value| value.to_str()?.parse().ok());
            let (Some(pid), Some(version)) = (pid, version) else {
                return Some(1);
            };
            let restart = match arguments.next().as_deref() {
                None => false,
                Some(flag) if flag == "--restart" && arguments.next().is_none() => true,
                _ => return Some(1),
            };
            if let Err(error) = apply_update(pid, version, restart) {
                eprintln!("{error}");
                report_update_error();
                return Some(1);
            }
            return Some(0);
        }
        if command == "--internal-install-all-users" {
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
            if !valid || !unsafe { IsUserAnAdmin().as_bool() } {
                return Some(1);
            }
            let request = InstallRequest {
                mode: InstallMode::AllUsers,
                start_menu_shortcut: args.iter().any(|a| a == "--start-menu"),
                desktop_shortcut: args.iter().any(|a| a == "--desktop"),
            };
            let outcome = (|| {
                let source = current_exe().map_err(|e| Failure::new(Stage::Prepare, e))?;
                let target = path(request.mode).map_err(|e| Failure::new(Stage::Prepare, e))?;
                install_files(&request, &source, &target, &InstallControl::default())
            })();
            return Some(match outcome {
                Ok(()) => 0,
                Err(failure) => failure.stage as i32,
            });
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
            publish_shortcut(
                stage_shortcut(dir.path().join(LEGACY_SHORTCUT), &target).unwrap(),
                &target,
            )
            .expect("create temporary shortcut through COM");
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
        fn managed_target_checks_exact_install_location_and_windows_spelling() {
            let bases = [PathBuf::from(r"C:\Program Files")];
            assert!(installed_target_matches(
                Path::new(r"\\?\c:\PROGRAM FILES\ATomSoft\ImageViewer\ATOMIMAGEVIEWER.EXE"),
                bases.clone()
            ));
            assert!(!installed_target_matches(
                Path::new(r"C:\Program Files\Portable\ATomImageViewer.exe"),
                bases.clone()
            ));
            assert!(!installed_target_matches(
                Path::new(r"C:\Program Files Other\ATomSoft\ImageViewer\ATomImageViewer.exe"),
                bases
            ));
        }

        #[test]
        fn start_retry_uses_one_link_and_cleans_only_its_old_target() {
            let dir = tempfile::tempdir().unwrap();
            let target = std::env::current_exe().unwrap();
            let foreign = dir.path().join("foreign.exe");
            std::fs::write(&foreign, b"test").unwrap();
            let owned = dir.path().join(LEGACY_SHORTCUT);
            let unrelated = dir.path().join("ATomSoft").join(LEGACY_SHORTCUT);
            let destination = dir.path().join("ATomSoft").join(VIEWER_SHORTCUT);
            publish_shortcut(stage_shortcut(owned.clone(), &target).unwrap(), &target).unwrap();
            publish_shortcut(
                stage_shortcut(unrelated.clone(), &foreign).unwrap(),
                &foreign,
            )
            .unwrap();
            for _ in 0..2 {
                publish_shortcut(
                    stage_shortcut(destination.clone(), &target).unwrap(),
                    &target,
                )
                .unwrap();
                cleanup_start_links(dir.path(), &target);
            }
            assert!(!owned.exists());
            assert!(shortcut_points_to(&unrelated, &foreign));
            assert!(shortcut_points_to(&destination, &target));
        }

        #[test]
        fn shortcut_published_by_someone_else_after_staging_is_preserved() {
            let dir = tempfile::tempdir().unwrap();
            let target = std::env::current_exe().unwrap();
            let destination = dir.path().join(VIEWER_SHORTCUT);
            let staged = stage_shortcut(destination.clone(), &target).unwrap();
            std::fs::write(&destination, b"unrelated").unwrap();
            assert!(publish_shortcut(staged, &target).is_err());
            assert_eq!(std::fs::read(destination).unwrap(), b"unrelated");
        }

        #[test]
        fn late_start_failure_reports_phase_and_preserves_the_new_executable() {
            let dir = tempfile::tempdir().unwrap();
            let source = dir.path().join("source.exe");
            let target = dir.path().join("app.exe");
            let destination = dir.path().join("ATomSoft").join(VIEWER_SHORTCUT);
            std::fs::write(&source, b"new").unwrap();
            std::fs::write(&target, b"old").unwrap();
            let executable = stage_copy(&source, &target).unwrap();
            let start = stage_shortcut(destination.clone(), &target).unwrap();
            std::fs::write(&destination, b"unrelated").unwrap();
            let result = publish_install(
                Some(executable),
                Some((start, dir.path().to_owned())),
                None,
                &target,
            );
            assert!(matches!(
                result,
                Err(Failure {
                    stage: Stage::PublishStart,
                    ..
                })
            ));
            assert_eq!(std::fs::read(target).unwrap(), b"new");
            assert_eq!(std::fs::read(destination).unwrap(), b"unrelated");
        }

        #[test]
        fn close_cancels_preparation_but_cannot_interrupt_in_process_publish() {
            let cancelled = InstallControl::default();
            assert!(cancelled.allow_close());
            assert!(cancelled.begin(PUBLISHING).is_err());
            let committing = InstallControl::default();
            assert!(committing.begin(PUBLISHING).is_ok());
            assert!(!committing.allow_close());
            let detached = InstallControl::default();
            assert!(detached.begin(HELPER_OWNS_INSTALL).is_ok());
            assert!(detached.allow_close());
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
            assert!(stage_copy(&dir.path().join("missing.exe"), &destination).is_err());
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
            stage_copy(&source, &destination)
                .unwrap()
                .publish()
                .unwrap();
            assert_eq!(std::fs::read(destination).unwrap(), b"new");
        }

        #[test]
        fn concurrent_attempt_cannot_publish_same_target() {
            let dir = tempfile::tempdir().unwrap();
            let destination = dir.path().join("app.exe");
            let lock = lock_target(&destination).unwrap();
            assert!(lock_target(&destination).is_err());
            drop(lock);
            assert!(lock_target(&destination).is_ok());
        }

        #[test]
        fn retry_only_stages_a_copy_if_the_installed_binary_differs() {
            let dir = tempfile::tempdir().unwrap();
            let source = dir.path().join("source.exe");
            let destination = dir.path().join("app.exe");
            std::fs::write(&source, b"same").unwrap();
            std::fs::write(&destination, b"same").unwrap();
            assert!(stage_executable(&source, &destination).unwrap().is_none());
            std::fs::write(&destination, b"old!").unwrap();
            assert!(stage_executable(&source, &destination).unwrap().is_some());
            assert_eq!(std::fs::read(destination).unwrap(), b"old!");
        }
    }
}
#[cfg(windows)]
pub use native::path;
#[cfg(windows)]
pub(crate) use native::perform;
#[cfg(windows)]
pub fn dispatch_internal_install() -> Option<i32> {
    native::dispatch()
}

#[cfg(not(windows))]
pub fn path(_: InstallMode) -> Result<PathBuf, String> {
    Err("Instalace je dostupná pouze ve Windows".into())
}
#[cfg(not(windows))]
pub(crate) fn perform(_: &InstallRequest, _: &InstallControl) -> Result<PathBuf, String> {
    Err("Instalace je dostupná pouze ve Windows".into())
}
#[cfg(not(windows))]
pub fn dispatch_internal_install() -> Option<i32> {
    None
}

#[cfg(windows)]
pub(crate) use native::{launch_update, report_update_error, update_needs_elevation};
