use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
};

/// Atomically replace an existing file. Transient Windows sharing/access errors
/// retain both the old destination and the same temporary file. A caller which
/// edits an existing image must revalidate its identity before every attempt.
pub(crate) fn persist_replacing<Lease>(
    file: tempfile::NamedTempFile,
    path: &Path,
    mut validate: impl FnMut() -> Result<Lease>,
) -> Result<()> {
    #[cfg(not(windows))]
    {
        let _lease = validate()?;
        file.persist(path).map_err(|error| error.error)?;
        Ok(())
    }
    #[cfg(windows)]
    {
        let mut file = file;
        let mut delays = [5, 10, 20, 40, 80].into_iter();
        loop {
            let lease = validate()?;
            let result = file.persist(path);
            drop(lease);
            match result {
                Ok(_) => return Ok(()),
                Err(error) => {
                    if matches!(error.error.raw_os_error(), Some(5 | 32 | 33))
                        && let Some(ms) = delays.next()
                    {
                        file = error.file;
                        std::thread::sleep(std::time::Duration::from_millis(ms));
                    } else {
                        return Err(error.error.into());
                    }
                }
            }
        }
    }
}

#[cfg(all(test, windows))]
#[test]
fn replacement_revalidates_before_retry_and_keeps_changed_destination() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("destination");
    fs::write(&target, b"original").unwrap();
    let original_permissions = fs::metadata(&target).unwrap().permissions();
    let mut readonly = original_permissions.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&target, readonly).unwrap();
    let mut temporary = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
    std::io::Write::write_all(&mut temporary, b"replacement").unwrap();
    let mut attempts = 0;
    let result = persist_replacing(temporary, &target, || {
        attempts += 1;
        if attempts > 1 {
            fs::set_permissions(&target, original_permissions.clone())?;
            fs::write(&target, b"external change")?;
            anyhow::bail!("The caller detected a changed original");
        }
        Ok(())
    });
    // Also restore permissions if an unexpected first-attempt result occurs.
    fs::set_permissions(&target, original_permissions).unwrap();
    assert!(result.is_err());
    assert_eq!(attempts, 2);
    assert_eq!(fs::read(target).unwrap(), b"external change");
}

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
type SharedPolicy = Arc<RwLock<crate::privacy::PrivacySnapshot>>;

fn authorize(policy: &SharedPolicy, paths: &[&Path]) -> Result<crate::privacy::PrivacySnapshot> {
    let snapshot = policy
        .read()
        .map_err(|_| anyhow::anyhow!("Soukromí není dostupné"))?
        .clone();
    ensure!(
        paths.iter().all(|path| snapshot.allows(path)),
        "Soubor nebo složka je zamčená"
    );
    Ok(snapshot)
}
fn authorized_commit<T>(
    policy: &SharedPolicy,
    paths: &[&Path],
    commit: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let snapshot = authorize(policy, paths)?;
    let current = policy
        .read()
        .map_err(|_| anyhow::anyhow!("Soukromí není dostupné"))?;
    ensure!(
        crate::privacy::same_policy(&current, &snapshot),
        "Nastavení soukromí se změnilo"
    );
    commit()
}

pub fn rename_photo_authorized(path: &Path, name: &str, policy: &SharedPolicy) -> Result<PathBuf> {
    rename_photo_checked(path, name, policy, None)
}
pub fn rename_photo_authorized_expected(
    path: &Path,
    name: &str,
    policy: &SharedPolicy,
    expected: &crate::crop::SourceIdentity,
) -> Result<PathBuf> {
    rename_photo_checked(path, name, policy, Some(expected))
}
fn rename_photo_checked(
    path: &Path,
    name: &str,
    policy: &SharedPolicy,
    expected: Option<&crate::crop::SourceIdentity>,
) -> Result<PathBuf> {
    let dest = renamed_path(path, name)?;
    authorize(policy, &[path, &dest])?;
    let source = fs::symlink_metadata(path)?;
    ensure!(
        source.is_file() && !source.file_type().is_symlink(),
        "Nelze přejmenovat adresář nebo odkaz"
    );
    if let Some(expected) = expected {
        verify_move_source(path, expected)?;
    }
    if dest == path {
        return Ok(dest);
    }
    ensure!(!dest.exists(), "Cílový soubor už existuje");
    with_companion_authorized(path, &dest, policy, |_| {
        if let Some(expected) = expected {
            verify_move_source(path, expected)?;
        }
        rename_no_replace(path, &dest).context("Přejmenování se nezdařilo")
    })?;
    Ok(dest)
}
pub fn move_photo_authorized(path: &Path, folder: &Path, policy: &SharedPolicy) -> Result<PathBuf> {
    move_photo_checked(path, folder, policy, None)
}
pub fn move_photo_authorized_expected(
    path: &Path,
    folder: &Path,
    policy: &SharedPolicy,
    expected: &crate::crop::SourceIdentity,
) -> Result<PathBuf> {
    move_photo_checked(path, folder, policy, Some(expected))
}
fn verify_move_source(path: &Path, expected: &crate::crop::SourceIdentity) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        meta.is_file()
            && !meta.file_type().is_symlink()
            && crate::crop::SourceIdentity::from_metadata(&meta) == *expected,
        "Zdrojová fotografie se změnila; operace byla zrušena"
    );
    Ok(())
}
fn move_photo_checked(
    path: &Path,
    folder: &Path,
    policy: &SharedPolicy,
    expected: Option<&crate::crop::SourceIdentity>,
) -> Result<PathBuf> {
    let dest = folder.join(path.file_name().context("Chybí název")?);
    authorize(policy, &[path, &dest])?;
    ensure!(folder.is_dir(), "Cílová složka neexistuje");
    if let Some(expected) = expected {
        verify_move_source(path, expected)?;
    }
    if dest == path {
        return Ok(dest);
    }
    ensure!(!dest.exists(), "Cílový soubor už existuje");
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        meta.is_file() && !meta.file_type().is_symlink(),
        "Nelze přesouvat odkaz nebo adresář"
    );
    // Try the constant-time same-volume operation first. It never copies data.
    let fast = with_companion_authorized(path, &dest, policy, |_| {
        if let Some(expected) = expected {
            verify_move_source(path, expected)?;
        }
        rename_no_replace(path, &dest).map_err(Into::into)
    });
    match fast {
        Ok(()) => return Ok(dest),
        Err(error)
            if error
                .downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.raw_os_error() == Some(if cfg!(windows) { 17 } else { 18 })) => {
        }
        Err(error) => return Err(error),
    }
    // A lock or collision aborts before creating a potentially large staging copy.
    authorize(policy, &[path, &dest])?;
    ensure!(!dest.exists(), "Cílový soubor už existuje");
    move_photo_copy(path, &dest, folder, &meta, policy, || {})?;
    Ok(dest)
}
fn move_photo_copy(
    path: &Path,
    dest: &Path,
    folder: &Path,
    meta: &fs::Metadata,
    policy: &SharedPolicy,
    before_commit: impl FnOnce(),
) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(folder)?;
    std::io::copy(&mut fs::File::open(path)?, &mut tmp)?;
    tmp.as_file()
        .set_times(fs::FileTimes::new().set_modified(meta.modified()?))?;
    tmp.as_file().sync_all()?;
    let staged = crate::crop::SourceIdentity::from_metadata(&tmp.as_file().metadata()?);
    with_companion_prepared(
        path,
        dest,
        policy,
        || {
            let current = fs::metadata(path)?;
            ensure!(
                current.len() == meta.len() && current.modified()? == meta.modified()?,
                "Zdroj se změnil; původní soubor zachován"
            );
            before_commit();
            Ok(())
        },
        |has_companion| {
            verify_move_source(path, &crate::crop::SourceIdentity::from_metadata(meta))?;
            ensure!(
                !has_companion || staged == crate::crop::SourceIdentity::from_metadata(meta),
                "Cílový svazek nedokáže zachovat čas souboru"
            );
            tmp.persist_noclobber(dest).map_err(|e| e.error)?;
            fs::remove_file(path)
                .context("Kopie je uložena, ale původní soubor se nepodařilo odstranit")?;
            Ok(())
        },
    )?;
    Ok(())
}
fn unrestricted() -> SharedPolicy {
    Arc::new(RwLock::new(crate::privacy::PrivacySnapshot {
        epoch: 0,
        folders: vec![],
        unlocked: true,
    }))
}
pub fn rename_photo(path: &Path, name: &str) -> Result<PathBuf> {
    rename_photo_authorized(path, name, &unrestricted())
}
pub fn move_photo(path: &Path, folder: &Path) -> Result<PathBuf> {
    move_photo_authorized(path, folder, &unrestricted())
}

// Publish a validated companion first. A collision or malformed source companion
// stops the operation before the original image is touched.
fn companion_path(path: &Path) -> Result<PathBuf> {
    let mut name = path
        .file_name()
        .context("Chybí název obrázku")?
        .to_os_string();
    name.push(".atomimage.json");
    Ok(path.with_file_name(name))
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct OwnedSidecar {
    app: String,
    version: u8,
    source_identity: crate::crop::SourceIdentity,
    original: [u32; 2],
    orientation: u8,
    crop: crate::crop::Bounds,
}
struct Companion {
    path: PathBuf,
    bytes: Vec<u8>,
    stamp: crate::crop::SourceIdentity,
}
fn read_companion(path: &Path) -> Result<Option<Companion>> {
    use std::io::Read;
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    ensure!(
        meta.is_file() && !meta.file_type().is_symlink() && meta.len() <= 64 * 1024,
        "Soubor úprav není běžný soubor nebo je příliš velký"
    );
    let stamp = crate::crop::SourceIdentity::from_metadata(&meta);
    ensure!(stamp.modified_ns.is_some(), "Nelze ověřit soubor úprav");
    let mut file = fs::File::open(path)?;
    ensure!(
        crate::crop::SourceIdentity::from_metadata(&file.metadata()?) == stamp,
        "Soubor úprav se změnil"
    );
    let mut bytes = Vec::new();
    (&mut file).take(64 * 1024 + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= 64 * 1024
            && crate::crop::SourceIdentity::from_metadata(&file.metadata()?) == stamp,
        "Soubor úprav se změnil"
    );
    let now = fs::symlink_metadata(path)?;
    ensure!(
        now.is_file()
            && !now.file_type().is_symlink()
            && crate::crop::SourceIdentity::from_metadata(&now) == stamp,
        "Soubor úprav se změnil"
    );
    let json: serde_json::Value =
        serde_json::from_slice(&bytes).context("Soubor úprav není platný")?;
    let exact = |v: &serde_json::Value, keys: &[&str]| {
        v.as_object()
            .is_some_and(|o| o.len() == keys.len() && keys.iter().all(|k| o.contains_key(*k)))
    };
    ensure!(
        exact(
            &json,
            &[
                "app",
                "version",
                "source_identity",
                "original",
                "orientation",
                "crop"
            ]
        ) && exact(&json["source_identity"], &["len", "modified_ns"])
            && exact(&json["crop"], &["x", "y", "width", "height"]),
        "Soubor úprav má neznámá pole"
    );
    let edit: OwnedSidecar = serde_json::from_value(json).context("Soubor úprav není platný")?;
    let b = edit.crop;
    ensure!(
        edit.app == "ATomImageViewer"
            && edit.version == 1
            && edit.source_identity.modified_ns.is_some()
            && (1..=8).contains(&edit.orientation)
            && b.width > 0
            && b.height > 0
            && b.x
                .checked_add(b.width)
                .is_some_and(|v| v <= edit.original[0])
            && b.y
                .checked_add(b.height)
                .is_some_and(|v| v <= edit.original[1]),
        "Soubor úprav není platný nebo patří jiné aplikaci"
    );
    Ok(Some(Companion {
        path: path.to_owned(),
        bytes,
        stamp,
    }))
}
fn unchanged_companion(c: &Companion) -> bool {
    read_companion(&c.path)
        .ok()
        .flatten()
        .is_some_and(|now| now.stamp == c.stamp && now.bytes == c.bytes)
}
fn same_file_contents(a: &Path, b: &Path) -> bool {
    use std::io::Read;
    if [a, b].iter().any(|path| {
        !fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && !m.file_type().is_symlink())
    }) {
        return false;
    }
    let Ok(mut a) = fs::File::open(a) else {
        return false;
    };
    let Ok(mut b) = fs::File::open(b) else {
        return false;
    };
    let (Ok(am), Ok(bm)) = (a.metadata(), b.metadata()) else {
        return false;
    };
    if !am.is_file() || !bm.is_file() || am.len() != bm.len() {
        return false;
    }
    let mut x = [0; 65536];
    let mut y = [0; 65536];
    loop {
        let (Ok(n), Ok(m)) = (a.read(&mut x), b.read(&mut y)) else {
            return false;
        };
        if n != m || x[..n] != y[..m] {
            return false;
        }
        if n == 0 {
            return true;
        }
    }
}
fn with_companion_authorized<F>(
    source: &Path,
    dest: &Path,
    policy: &SharedPolicy,
    operation: F,
) -> Result<()>
where
    F: FnOnce(bool) -> Result<()>,
{
    with_companion_prepared(source, dest, policy, || Ok(()), operation)
}
fn with_companion_prepared<F>(
    source: &Path,
    dest: &Path,
    policy: &SharedPolicy,
    before_commit: impl FnOnce() -> Result<()>,
    operation: F,
) -> Result<()>
where
    F: FnOnce(bool) -> Result<()>,
{
    use std::io::Write;
    let old_path = companion_path(source)?;
    let new_path = companion_path(dest)?;
    ensure!(
        fs::symlink_metadata(&new_path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
        "Cílový soubor úprav již existuje nebo není přístupný"
    );
    let source_image = crate::crop::source_identity(source)?;
    let old = read_companion(&old_path)?;
    let new = if let Some(ref old) = old {
        let mut tmp =
            tempfile::NamedTempFile::new_in(dest.parent().context("Chybí cílová složka")?)?;
        tmp.write_all(&old.bytes)?;
        tmp.flush()?;
        tmp.as_file().sync_all()?;
        ensure!(
            unchanged_companion(old) && crate::crop::source_identity(source)? == source_image,
            "Zdroj nebo soubor úprav se změnil"
        );
        Some(tmp)
    } else {
        None
    };
    before_commit()?;
    let mut published = false;
    let result = authorized_commit(policy, &[source, dest], || {
        if let Some(tmp) = new {
            tmp.persist_noclobber(&new_path).map_err(|e| e.error)?;
            published = true;
        }
        operation(old.is_some())
    });
    let new = if published {
        read_companion(&new_path)?
    } else {
        None
    };
    match result {
        Ok(()) => {
            // If an external process has changed either side, retain both copies.
            if let (Some(old), Some(new)) = (&old, &new)
                && unchanged_companion(old)
                && unchanged_companion(new)
            {
                let _ = authorized_commit(policy, &[source, dest], || {
                    fs::remove_file(&old.path)?;
                    Ok(())
                });
            }
            Ok(())
        }
        Err(e) => {
            if new.is_none() {
                return Err(e);
            }
            // A cross-volume copy can succeed even if removing the source fails.
            // Keep the companion with both byte-identical images in that case.
            let both_images_match = same_file_contents(source, dest)
                && crate::crop::source_identity(source).ok().as_ref() == Some(&source_image)
                && crate::crop::source_identity(dest).ok().as_ref() == Some(&source_image);
            if !both_images_match
                && let Some(new) = &new
                && unchanged_companion(new)
            {
                // This removes only the verified artifact we just created; cleanup
                // must remain possible after Lock to avoid leaving a sidecar behind.
                let _ = authorized_commit(policy, &[], || {
                    fs::remove_file(&new.path)?;
                    Ok(())
                });
            }
            Err(e)
        }
    }
}

#[cfg(test)]
fn with_companion<F: FnOnce(bool) -> Result<()>>(
    source: &Path,
    dest: &Path,
    operation: F,
) -> Result<()> {
    with_companion_authorized(source, dest, &unrestricted(), operation)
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
    fn lock_before_commit_preserves_image_and_sidecar() {
        use std::sync::{Arc, Barrier};
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.png");
        let bytes = fixture(&src);
        let dest = d.path().join("b.png");
        let policy = Arc::new(RwLock::new(crate::privacy::PrivacySnapshot {
            epoch: 0,
            folders: vec![d.path().to_owned()],
            unlocked: true,
        }));
        let ready = Arc::new(Barrier::new(2));
        let resume = Arc::new(Barrier::new(2));
        let (p, r, go, source, target) = (
            policy.clone(),
            ready.clone(),
            resume.clone(),
            src.clone(),
            dest.clone(),
        );
        let worker = std::thread::spawn(move || {
            with_companion_prepared(
                &source,
                &target,
                &p,
                || {
                    r.wait();
                    go.wait();
                    Ok(())
                },
                |_| {
                    rename_no_replace(&source, &target)?;
                    Ok(())
                },
            )
        });
        ready.wait();
        policy.write().unwrap().unlocked = false;
        resume.wait();
        assert!(worker.join().unwrap().is_err());
        assert_eq!(fs::read(&src).unwrap(), b"original photo bytes");
        assert_eq!(fs::read(companion_path(&src).unwrap()).unwrap(), bytes);
        assert!(!dest.exists());
        assert!(!companion_path(&dest).unwrap().exists());
        policy.write().unwrap().unlocked = true;
        assert_eq!(
            rename_photo_authorized(&src, "b.png", &policy).unwrap(),
            dest
        );
    }

    #[test]
    fn lock_before_staged_copy_publication_keeps_source() {
        use std::sync::{Arc, Barrier};
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.png");
        let bytes = fixture(&src);
        let dest = d.path().join("b.png");
        let policy = Arc::new(RwLock::new(crate::privacy::PrivacySnapshot {
            epoch: 0,
            folders: vec![d.path().to_owned()],
            unlocked: true,
        }));
        let ready = Arc::new(Barrier::new(2));
        let resume = Arc::new(Barrier::new(2));
        let (p, r, go, source, target) = (
            policy.clone(),
            ready.clone(),
            resume.clone(),
            src.clone(),
            dest.clone(),
        );
        let worker = std::thread::spawn(move || {
            let meta = fs::metadata(&source).unwrap();
            let folder = target.parent().unwrap();
            move_photo_copy(&source, &target, folder, &meta, &p, || {
                r.wait();
                go.wait();
            })
        });
        ready.wait();
        policy.write().unwrap().unlocked = false;
        resume.wait();
        assert!(worker.join().unwrap().is_err());
        assert_eq!(fs::read(&src).unwrap(), b"original photo bytes");
        assert_eq!(fs::read(companion_path(&src).unwrap()).unwrap(), bytes);
        assert!(!dest.exists());
        assert!(!companion_path(&dest).unwrap().exists());
        policy.write().unwrap().unlocked = true;
        let meta = fs::metadata(&src).unwrap();
        move_photo_copy(&src, &dest, d.path(), &meta, &policy, || {}).unwrap();
        assert!(!src.exists());
        assert_eq!(fs::read(&dest).unwrap(), b"original photo bytes");
        assert_eq!(fs::read(companion_path(&dest).unwrap()).unwrap(), bytes);
    }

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
    fn fixture(path: &Path) -> Vec<u8> {
        fs::write(path, b"original photo bytes").unwrap();
        let identity = crate::crop::source_identity(path).unwrap();
        let json = serde_json::json!({"app":"ATomImageViewer", "version":1, "source_identity":identity, "original":[20,10], "orientation":1, "crop":{"x":2,"y":1,"width":8,"height":6}});
        let bytes = serde_json::to_vec(&json).unwrap();
        fs::write(companion_path(path).unwrap(), &bytes).unwrap();
        bytes
    }
    #[test]
    fn rename_and_move_keep_owned_companion() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.png");
        let bytes = fixture(&src);
        let renamed = rename_photo(&src, "b.png").unwrap();
        assert!(!src.exists());
        assert!(!companion_path(&src).unwrap().exists());
        assert_eq!(fs::read(companion_path(&renamed).unwrap()).unwrap(), bytes);
        let folder = d.path().join("folder");
        fs::create_dir(&folder).unwrap();
        let moved = move_photo(&renamed, &folder).unwrap();
        assert!(!renamed.exists());
        assert!(!companion_path(&renamed).unwrap().exists());
        assert_eq!(fs::read(&moved).unwrap(), b"original photo bytes");
        assert_eq!(fs::read(companion_path(&moved).unwrap()).unwrap(), bytes);
    }
    #[test]
    fn companion_collision_and_bad_source_leave_originals() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.png");
        let bytes = fixture(&src);
        let dest = d.path().join("b.png");
        let collision = companion_path(&dest).unwrap();
        fs::write(&collision, b"foreign").unwrap();
        assert!(rename_photo(&src, "b.png").is_err());
        assert!(!dest.exists());
        assert_eq!(fs::read(&src).unwrap(), b"original photo bytes");
        assert_eq!(fs::read(companion_path(&src).unwrap()).unwrap(), bytes);
        assert_eq!(fs::read(&collision).unwrap(), b"foreign");
        let folder = d.path().join("folder");
        fs::create_dir(&folder).unwrap();
        let move_dest = folder.join("a.png");
        let move_collision = companion_path(&move_dest).unwrap();
        fs::write(&move_collision, b"foreign move").unwrap();
        assert!(move_photo(&src, &folder).is_err());
        assert!(!move_dest.exists());
        assert_eq!(fs::read(&src).unwrap(), b"original photo bytes");
        assert_eq!(fs::read(companion_path(&src).unwrap()).unwrap(), bytes);
        assert_eq!(fs::read(move_collision).unwrap(), b"foreign move");
        fs::remove_file(&collision).unwrap();
        fs::write(companion_path(&src).unwrap(), b"foreign or malformed").unwrap();
        assert!(rename_photo(&src, "b.png").is_err());
        assert!(!dest.exists());
        assert_eq!(fs::read(&src).unwrap(), b"original photo bytes");
        assert_eq!(
            fs::read(companion_path(&src).unwrap()).unwrap(),
            b"foreign or malformed"
        );
    }
    #[test]
    fn image_operation_failure_cleans_only_own_companion() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.png");
        let bytes = fixture(&src);
        let dest = d.path().join("b.png");
        assert!(with_companion(&src, &dest, |_| anyhow::bail!("failure")).is_err());
        assert!(!companion_path(&dest).unwrap().exists());
        assert_eq!(fs::read(companion_path(&src).unwrap()).unwrap(), bytes);
        assert!(
            with_companion(&src, &dest, |_| {
                fs::copy(&src, &dest)?;
                let m = fs::metadata(&src)?.modified()?;
                fs::File::options()
                    .write(true)
                    .open(&dest)?
                    .set_times(fs::FileTimes::new().set_modified(m))?;
                anyhow::bail!("source unlink failed")
            })
            .is_err()
        );
        assert_eq!(fs::read(companion_path(&src).unwrap()).unwrap(), bytes);
        assert_eq!(fs::read(companion_path(&dest).unwrap()).unwrap(), bytes);
    }
}
