use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub const EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "jpe", "png", "gif", "webp", "bmp", "tif", "tiff", "ico",
];
pub fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}
pub fn renamed_path(path: &Path, name: &str) -> Result<PathBuf> {
    ensure!(
        !name.trim().is_empty() && name == name.trim(),
        "Název nesmí být prázdný ani končit mezerou"
    );
    ensure!(
        !name
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
            && !name.ends_with('.'),
        "Neplatné znaky v názvu"
    );
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    ensure!(
        ![
            "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
            "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9"
        ]
        .contains(&stem.as_str()),
        "Vyhrazený název Windows"
    );
    let target = path.with_file_name(name);
    ensure!(
        is_image(&target),
        "Zachovejte podporovanou obrazovou příponu"
    );
    Ok(target)
}
pub fn rename_photo(path: &Path, name: &str) -> Result<PathBuf> {
    let source = fs::symlink_metadata(path)?;
    ensure!(
        source.is_file() && !source.file_type().is_symlink(),
        "Nelze přejmenovat adresář nebo odkaz"
    );
    let dest = renamed_path(path, name)?;
    if dest == path {
        return Ok(dest);
    }
    ensure!(!dest.exists(), "Cílový soubor už existuje");
    rename_no_replace(path, &dest).context("Přejmenování se nezdařilo")?;
    Ok(dest)
}
pub fn move_photo(path: &Path, folder: &Path) -> Result<PathBuf> {
    ensure!(folder.is_dir(), "Cílová složka neexistuje");
    let dest = folder.join(path.file_name().context("Chybí název")?);
    if dest == path {
        return Ok(dest);
    }
    ensure!(!dest.exists(), "Cílový soubor už existuje");
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        meta.is_file() && !meta.file_type().is_symlink(),
        "Nelze přesouvat odkaz nebo adresář"
    );
    #[cfg(windows)]
    if rename_no_replace(path, &dest).is_ok() {
        return Ok(dest);
    }
    // create_new also prevents overwrite across volumes and SMB shares.
    // Keep source until destination is completely copied and flushed.
    let mut tmp = tempfile::NamedTempFile::new_in(folder)?;
    let mut input = fs::File::open(path)?;
    std::io::copy(&mut input, &mut tmp)?;
    tmp.as_file()
        .set_times(fs::FileTimes::new().set_modified(meta.modified()?))?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(&dest).map_err(|e| e.error)?;
    let current = fs::metadata(path)?;
    ensure!(
        current.len() == meta.len() && current.modified()? == meta.modified()?,
        "Zdroj se změnil; obě kopie zachovány"
    );
    fs::remove_file(path)
        .context("Kopie je uložena, ale původní soubor se nepodařilo odstranit")?;
    Ok(dest)
}

// Unlike std::fs::rename, this operation cannot replace an existing target,
// including when the target is created after the UI's collision check.
#[cfg(windows)]
pub fn rename_no_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    }
    let from: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    if from[..from.len() - 1].contains(&0) || to[..to.len() - 1].contains(&0) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "NUL in path",
        ));
    }
    // No REPLACE_EXISTING and no COPY_ALLOWED: cross-volume uses the staged-copy path.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}
#[cfg(not(windows))]
pub fn rename_no_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::hard_link(from, to)?;
    fs::remove_file(from)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kernel_rename_refuses_to_replace_even_without_precheck() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a.jpg");
        let b = d.path().join("b.jpg");
        fs::write(&a, b"source").unwrap();
        fs::write(&b, b"target").unwrap();
        assert!(rename_no_replace(&a, &b).is_err());
        assert_eq!(fs::read(&a).unwrap(), b"source");
        assert_eq!(fs::read(&b).unwrap(), b"target");
    }
}
