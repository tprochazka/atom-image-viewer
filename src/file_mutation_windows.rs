use crate::localization::text as tr;
use std::{
    fs::{File, OpenOptions},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::Path,
};
use windows::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::{
        DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_READ_ATTRIBUTES, FILE_RENAME_INFO, FILE_SHARE_READ, FileDispositionInfo,
        FileRenameInfo, SetFileInformationByHandle,
    },
};

pub(crate) fn open(path: &Path) -> anyhow::Result<File> {
    let file = OpenOptions::new()
        .access_mode(DELETE.0 | FILE_READ_ATTRIBUTES.0)
        .share_mode(FILE_SHARE_READ.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)?;
    let metadata = file.metadata()?;
    anyhow::ensure!(
        metadata.is_file() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
        tr("the-file-being-verified-is-not-a-regular")
    );
    Ok(file)
}

pub(crate) fn remove(file: File) -> anyhow::Result<()> {
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: file owns an open DELETE handle and disposition is valid for this class.
    unsafe {
        SetFileInformationByHandle(
            HANDLE(file.as_raw_handle()),
            FileDispositionInfo,
            std::ptr::from_ref(&disposition).cast(),
            std::mem::size_of_val(&disposition) as u32,
        )?;
    }
    Ok(())
}

pub(crate) fn rename_no_replace(file: File, destination: &Path) -> anyhow::Result<()> {
    anyhow::ensure!(
        destination.is_absolute(),
        tr("the-destination-must-be-an-absolute-path")
    );
    let name: Vec<u16> = destination.as_os_str().encode_wide().collect();
    anyhow::ensure!(
        !name.contains(&0),
        tr("invalid-character-in-the-destination-name")
    );
    let length = name.len() * std::mem::size_of::<u16>();
    let name_start = std::mem::offset_of!(FILE_RENAME_INFO, FileName);
    let size = (name_start + length + 2).max(std::mem::size_of::<FILE_RENAME_INFO>());
    let alignment = std::mem::size_of::<usize>();
    let mut buffer = vec![0usize; size.div_ceil(alignment)];
    let ptr = buffer.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    // SAFETY: the usize allocation has sufficient alignment for FILE_RENAME_INFO
    // and space for its name including the trailing NUL. The zero-filled buffer
    // supplies NULL RootDirectory and FALSE ReplaceIfExists.
    unsafe {
        (*ptr).FileNameLength = u32::try_from(length)?;
        std::ptr::copy_nonoverlapping(
            name.as_ptr(),
            ptr.cast::<u8>().add(name_start).cast::<u16>(),
            name.len(),
        );
        SetFileInformationByHandle(
            HANDLE(file.as_raw_handle()),
            FileRenameInfo,
            ptr.cast(),
            u32::try_from(size)?,
        )?;
    }
    Ok(())
}
