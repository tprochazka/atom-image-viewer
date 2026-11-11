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

pub fn validate_location(path: &Path) -> anyhow::Result<()> {
    // Only a fixed local drive is eligible; reject network, removable, and UNC paths.
    let drive = match path.components().next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::Disk(d) | Prefix::VerbatimDisk(d) => d,
            _ => anyhow::bail!("Koš není pro síťové cesty dostupný"),
        },
        _ => anyhow::bail!("Nelze určit místní disk"),
    };
    let root = [drive as u16, b':' as u16, b'\\' as u16, 0];
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
    }
    anyhow::ensure!(
        unsafe { GetDriveTypeW(root.as_ptr()) } == 3,
        "Koš je podporován jen na místním pevném disku"
    );
    Ok(())
}

pub fn recycle(path: &Path) -> anyhow::Result<()> {
    validate_location(path)?;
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
            "Operace koše byla přerušena"
        );
    }
    let outcome = *result.lock().unwrap();
    let (hr, recycled) = outcome.ok_or_else(|| anyhow::anyhow!("Koš nepotvrdil odstranění"))?;
    hr.ok()?;
    anyhow::ensure!(recycled, "Koš nepotvrdil uložení souboru");
    Ok(())
}

#[cfg(test)]
mod tests {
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
