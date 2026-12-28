use crate::localization::text as tr;
use std::{
    os::windows::ffi::OsStrExt,
    path::{Component, Path, Prefix},
    sync::{Arc, Mutex},
};
use windows::{
    Win32::{
        System::Com::{
            CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
        },
        UI::Shell::*,
    },
    core::{HRESULT, PCWSTR, Ref, implement},
};

#[implement(IFileOperationProgressSink)]
struct Sink {
    result: Arc<Mutex<Option<(HRESULT, bool)>>>,
}
#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn StartOperations(&self) -> windows::core::Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostRenameItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> windows::core::Result<()> {
        if flags & (TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32) == 0 {
            return Err(windows::core::Error::from_hresult(HRESULT(
                0x80004004u32 as i32,
            )));
        }
        Ok(())
    }
    fn PostDeleteItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        hr: HRESULT,
        item: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        *self.result.lock().unwrap() = Some((hr, item.is_some()));
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostNewItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> windows::core::Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }
}

fn share_key(path: &Path) -> Option<String> {
    match path.components().next()? {
        Component::Prefix(prefix) => match prefix.kind() {
            Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => Some(format!(
                "share:{}/{}",
                server.to_str()?.to_ascii_lowercase(),
                share.to_str()?.to_ascii_lowercase()
            )),
            _ => None,
        },
        _ => None,
    }
}

pub(super) fn source_key(path: &Path) -> Option<String> {
    use windows::Win32::Storage::FileSystem::{
        GetVolumeNameForVolumeMountPointW, GetVolumePathNameW,
    };
    if let Some(share) = share_key(path) {
        return Some(share);
    }
    let input = crate::path_display::shell_path(path)?;
    let mut root = vec![0_u16; 32768];
    let mut volume = [0_u16; 64];
    if unsafe { GetVolumePathNameW(PCWSTR(input.as_ptr()), &mut root) }.is_ok()
        && unsafe { GetVolumeNameForVolumeMountPointW(PCWSTR(root.as_ptr()), &mut volume) }.is_ok()
    {
        let end = volume.iter().position(|&unit| unit == 0)?;
        return Some(format!(
            "volume:{}",
            String::from_utf16(&volume[..end])
                .ok()?
                .to_ascii_lowercase()
        ));
    }
    // A drive letter alone is not a stable identity for a mapped network share.
    let drive = [input[0], b':' as u16, 0];
    #[link(name = "mpr")]
    unsafe extern "system" {
        fn WNetGetConnectionW(local: *const u16, remote: *mut u16, len: *mut u32) -> u32;
    }
    let mut remote = vec![0_u16; 32768];
    let mut len = remote.len() as u32;
    if input.get(1) != Some(&(b':' as u16))
        || unsafe { WNetGetConnectionW(drive.as_ptr(), remote.as_mut_ptr(), &mut len) } != 0
    {
        return None;
    }
    let end = remote.iter().position(|&unit| unit == 0)?;
    share_key(Path::new(&String::from_utf16(&remote[..end]).ok()?))
}

pub fn validate_location(path: &Path) -> anyhow::Result<bool> {
    // UNC and non-fixed volumes do not support the guaranteed recycle workflow.
    let drive = match path.components().next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::Disk(d) | Prefix::VerbatimDisk(d) => d,
            Prefix::UNC(..) | Prefix::VerbatimUNC(..) => return Ok(false),
            _ => anyhow::bail!(tr("could-not-determine-the-local-drive")),
        },
        _ => anyhow::bail!(tr("could-not-determine-the-local-drive")),
    };
    let root = [drive as u16, b':' as u16, b'\\' as u16, 0];
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
    }
    match unsafe { GetDriveTypeW(root.as_ptr()) } {
        0 | 1 => anyhow::bail!(tr("could-not-determine-the-drive-type")),
        3 => Ok(true),
        _ => Ok(false),
    }
}

pub fn recycle(path: &Path) -> anyhow::Result<()> {
    anyhow::ensure!(
        validate_location(path)?,
        tr("the-recycle-bin-is-unavailable")
    );
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    }
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }
    let _apartment = Apartment;
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    // Shell parsing uses DOS paths; canonicalize returns the local verbatim form.
    // Strip only the local-drive prefix, preserving all original UTF-16 units.
    if wide.starts_with(&[92, 92, 63, 92]) {
        wide.drain(..4);
    }
    wide.push(0);
    let result = Arc::new(Mutex::new(None));
    let sink: IFileOperationProgressSink = Sink {
        result: result.clone(),
    }
    .into();
    unsafe {
        let operation: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        operation.SetOperationFlags(
            FOFX_RECYCLEONDELETE | FOFX_EARLYFAILURE | FOF_NO_UI | FOF_ALLOWUNDO,
        )?;
        let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None)?;
        operation.DeleteItem(&item, &sink)?;
        operation.PerformOperations()?;
        anyhow::ensure!(
            !operation.GetAnyOperationsAborted()?.as_bool(),
            tr("the-recycle-bin-operation-was-interrupted")
        );
    }
    let outcome = *result.lock().unwrap();
    let (hr, recycled) =
        outcome.ok_or_else(|| anyhow::anyhow!(tr("the-recycle-bin-did-not-confirm-removal")))?;
    hr.ok()?;
    anyhow::ensure!(recycled, tr("the-recycle-bin-did-not-confirm-that-it"));
    Ok(())
}

#[cfg(test)]
mod tests {

    #[test]
    fn consent_is_scoped_to_the_unc_share() {
        let plain = super::share_key(std::path::Path::new(r"\\NAS\Pictures\first.jpg"));
        let canonical = super::share_key(std::path::Path::new(
            r"\\?\UNC\nas\pictures\nested\second.jpg",
        ));
        assert!(plain.is_some());
        assert_eq!(plain, canonical);
        assert_ne!(
            plain,
            super::share_key(std::path::Path::new(r"\\NAS\Backup\first.jpg"))
        );
    }
    #[test]
    fn unc_locations_are_unavailable_and_malformed_paths_error() {
        use std::path::Path;
        assert!(!super::validate_location(Path::new(r"\\server\share\photo.jpg")).unwrap());
        assert!(!super::validate_location(Path::new(r"\\?\UNC\server\share\photo.jpg")).unwrap());
        assert!(super::validate_location(Path::new("relative-photo.jpg")).is_err());
    }
    #[test]
    #[ignore = "Moves only a generated fixture into the real Recycle Bin"]
    fn real_recycle_fixture() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("atom-viewer-recycle-fixture.txt");
        std::fs::write(&path, b"synthetic recycle fixture").unwrap();
        super::recycle(&path).unwrap();
        assert!(!path.exists());
    }
}
