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
    let dest = renamed_path(path, name)?;
    if dest == path {
        return Ok(dest);
    }
    ensure!(!dest.exists(), "Cílový soubor už existuje");
    // On Windows rename never replaces an existing file.
    fs::rename(path, &dest).context("Přejmenování se nezdařilo")?;
    Ok(dest)
}
pub fn move_photo(path: &Path, folder: &Path) -> Result<PathBuf> {
    ensure!(folder.is_dir(), "Cílová složka neexistuje");
    let dest = folder.join(path.file_name().context("Chybí název")?);
    if dest == path {
        return Ok(dest);
    }
    ensure!(!dest.exists(), "Cílový soubor už existuje");
    #[cfg(windows)]
    if fs::rename(path, &dest).is_ok() {
        return Ok(dest);
    }
    // create_new also prevents overwrite across volumes and SMB shares.
    // Keep source until destination is completely copied and flushed.
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        meta.is_file() && !meta.file_type().is_symlink(),
        "Nelze přesouvat odkaz"
    );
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
