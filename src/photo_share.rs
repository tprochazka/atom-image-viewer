use std::{
    path::Path,
    sync::{Arc, Mutex, RwLock},
};
use windows::{
    ApplicationModel::DataTransfer::{DataPackage, DataRequestedEventArgs, DataTransferManager},
    Foundation::TypedEventHandler,
    Storage::{IStorageItem, StorageFile},
    Win32::{
        Foundation::HWND,
        System::WinRT::{
            RO_INIT_MULTITHREADED, RO_INIT_SINGLETHREADED, RO_INIT_TYPE, RoInitialize,
            RoUninitialize,
        },
        UI::Shell::IDataTransferManagerInterop,
    },
    core::{AgileReference, HSTRING, Interface, factory},
};

struct Apartment;

impl Apartment {
    fn new(model: RO_INIT_TYPE) -> windows::core::Result<Self> {
        unsafe { RoInitialize(model) }?;
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

pub(crate) struct PreparedFile {
    file: AgileReference<StorageFile>,
    epoch: u64,
}

/// Prepare the original file off the window thread, including slow network paths.
pub(crate) fn prepare(
    path: &Path,
    policy: &RwLock<crate::privacy::PrivacySnapshot>,
) -> anyhow::Result<PreparedFile> {
    let epoch = policy
        .read()
        .map_err(|_| anyhow::anyhow!("Privacy state unavailable"))?
        .epoch;
    anyhow::ensure!(crate::privacy::allows_worker(policy, path), "Access denied");
    let _apartment = Apartment::new(RO_INIT_MULTITHREADED)?;
    let mut path = crate::path_display::shell_path(path)
        .ok_or_else(|| anyhow::anyhow!("Unsupported file path"))?;
    path.pop(); // HSTRING does not take the shell path’s trailing NUL.
    let file = pollster::block_on(StorageFile::GetFileFromPathAsync(&HSTRING::from_wide(
        &path,
    ))?)?;
    Ok(PreparedFile {
        file: AgileReference::new(&file)?,
        epoch,
    })
}

pub(crate) struct ShareSheet {
    interop: IDataTransferManagerInterop,
    manager: DataTransferManager,
    owner: HWND,
    registration: Option<i64>,
    _apartment: Apartment,
}

impl ShareSheet {
    /// Call on the window thread. WinRT checks support at runtime.
    pub(crate) fn for_window(hwnd: isize) -> Option<Self> {
        if hwnd == 0 {
            return None;
        }
        let apartment = Apartment::new(RO_INIT_SINGLETHREADED).ok()?;
        if !DataTransferManager::IsSupported().ok()? {
            return None;
        }
        let owner = HWND(hwnd as *mut _);
        let interop = factory::<DataTransferManager, IDataTransferManagerInterop>().ok()?;
        let manager = unsafe { interop.GetForWindow(owner) }.ok()?;
        Some(Self {
            interop,
            manager,
            owner,
            registration: None,
            _apartment: apartment,
        })
    }

    pub(crate) fn show(
        &mut self,
        prepared: PreparedFile,
        policy: Arc<RwLock<crate::privacy::PrivacySnapshot>>,
    ) -> windows::core::Result<()> {
        if let Some(token) = self.registration {
            self.manager.RemoveDataRequested(token)?;
            self.registration = None;
        }
        let PreparedFile { file, epoch } = prepared;
        let file = Mutex::new(Some(file));
        let error = HSTRING::from(crate::localization::text("share-photo-failed"));
        let handler = TypedEventHandler::<DataTransferManager, DataRequestedEventArgs>::new(
            move |_, args| {
                let Some(args) = args.as_ref() else {
                    return Ok(());
                };
                let request = args.Request()?;
                let accepted = policy.read().is_ok_and(|policy| policy.epoch == epoch);
                if !accepted {
                    return request.FailWithDisplayText(&error);
                }
                let Some(file) = file.lock().ok().and_then(|mut file| file.take()) else {
                    return request.FailWithDisplayText(&error);
                };
                request
                    .Data()
                    .and_then(|data| set_file(&data, &file.resolve()?))
                    .or_else(|_| request.FailWithDisplayText(&error))
            },
        );
        let token = self.manager.DataRequested(&handler)?;
        self.registration = Some(token);
        if let Err(error) = unsafe { self.interop.ShowShareUIForWindow(self.owner) } {
            if self.manager.RemoveDataRequested(token).is_ok() {
                self.registration = None;
            }
            return Err(error);
        }
        Ok(())
    }
}

fn set_file(data: &DataPackage, file: &StorageFile) -> windows::core::Result<()> {
    data.Properties()?.SetTitle(&file.Name()?)?;
    let item = file.cast::<IStorageItem>()?;
    let items = windows_collections::IIterable::<IStorageItem>::from(vec![Some(item)]);
    data.SetStorageItemsReadOnly(&items)
}

impl Drop for ShareSheet {
    fn drop(&mut self) {
        if let Some(token) = self.registration {
            let _ = self.manager.RemoveDataRequested(token);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_package_contains_the_original_file() -> anyhow::Result<()> {
        let _apartment = Apartment::new(RO_INIT_MULTITHREADED)?;
        let folder = tempfile::tempdir()?;
        let path = folder.path().canonicalize()?.join("Žlutá fotka.png");
        std::fs::write(&path, b"photo fixture")?;
        let policy = RwLock::new(crate::privacy::snapshot(&Default::default(), false));
        let file = prepare(&path, &policy)?.file.resolve()?;

        let data = DataPackage::new()?;
        set_file(&data, &file)?;
        let items = pollster::block_on(data.GetView()?.GetStorageItemsAsync()?)?;
        assert_eq!(items.Size()?, 1);
        assert_eq!(items.GetAt(0)?.Name()?, HSTRING::from("Žlutá fotka.png"));
        assert_eq!(
            std::fs::read(items.GetAt(0)?.Path()?.to_os_string())?,
            b"photo fixture"
        );
        Ok(())
    }
}
