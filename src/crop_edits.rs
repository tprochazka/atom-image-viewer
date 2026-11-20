//! Sidecar edits are separate from the photo and never overwrite unrelated files.
use crate::{
    crop::{Bounds, SourceIdentity},
    privacy::PrivacySnapshot,
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        RwLock,
        atomic::{AtomicBool, Ordering},
    },
};

const LIMIT: u64 = 64 * 1024;
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sidecar {
    pub app: String,
    pub version: u8,
    pub source_identity: SourceIdentity,
    pub original: [u32; 2],
    pub orientation: u8,
    pub crop: Bounds,
}
pub fn sidecar_path(source: &Path) -> Result<PathBuf> {
    Ok(sidecar_metadata(source)?.0)
}

pub(crate) fn sidecar_metadata(source: &Path) -> Result<(PathBuf, std::io::Result<fs::Metadata>)> {
    let current = new_sidecar_path(source)?;
    let current_metadata = fs::symlink_metadata(&current);
    let missing = |result: &std::io::Result<_>| matches!(result, Err(error) if error.kind() == std::io::ErrorKind::NotFound);
    if missing(&current_metadata) {
        let legacy = path_with_suffix(source, ".atomimage.json")?;
        let legacy_metadata = fs::symlink_metadata(&legacy);
        if !missing(&legacy_metadata) {
            return Ok((legacy, legacy_metadata));
        }
    }
    Ok((current, current_metadata))
}

pub(crate) fn has_sidecar(source: &Path) -> Result<bool> {
    Ok(!sidecar_metadata(source)?
        .1
        .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound))
}

fn path_with_suffix(source: &Path, suffix: &str) -> Result<PathBuf> {
    let mut name = source
        .file_name()
        .context("Zdroj nemá název")?
        .to_os_string();
    name.push(suffix);
    Ok(source.with_file_name(name))
}

fn new_sidecar_path(source: &Path) -> Result<PathBuf> {
    path_with_suffix(
        source,
        &format!(".{}.json", crate::identity::PHOTO_FILE_NAMESPACE),
    )
}
/// Permit only real JPEG or non-animated PNG. The PNG pre-IDAT scan is bounded;
/// APNG requires acTL before IDAT. A malformed or excessive header fails closed.
pub fn is_supported_static(source: &Path) -> Result<bool> {
    is_supported_static_reader(&mut fs::File::open(source)?)
}

pub(crate) fn is_supported_static_reader(file: &mut (impl Read + Seek)) -> Result<bool> {
    let mut signature = [0u8; 8];
    file.read_exact(&mut signature)?;
    if signature.starts_with(&[0xff, 0xd8, 0xff]) {
        return Ok(true);
    }
    if signature != [137, 80, 78, 71, 13, 10, 26, 10] {
        return Ok(false);
    }
    let mut walked = 8u64;
    for _ in 0..4096 {
        let mut h = [0u8; 8];
        file.read_exact(&mut h)?;
        walked = walked.checked_add(8).context("Neplatná PNG hlavička")?;
        let n = u32::from_be_bytes(h[..4].try_into().unwrap()) as u64;
        if &h[4..] == b"acTL" {
            return Ok(false);
        }
        if &h[4..] == b"IDAT" {
            return Ok(true);
        }
        ensure!(&h[4..] != b"IEND", "PNG neobsahuje obrazová data");
        walked = walked.checked_add(n + 4).context("Neplatná PNG hlavička")?;
        ensure!(
            walked <= 4 * 1024 * 1024,
            "Hlavička PNG je pro ověření příliš velká"
        );
        file.seek(SeekFrom::Current((n + 4) as i64))?;
    }
    bail!("Příliš mnoho PNG bloků")
}
fn allowed(policy: &RwLock<PrivacySnapshot>, source: &Path, sidecar: &Path) -> Result<()> {
    let parent = source.parent().context("Chybí složka")?;
    ensure!(
        crate::privacy::allows_worker(policy, source)
            && crate::privacy::allows_worker(policy, sidecar)
            && crate::privacy::allows_worker(policy, parent),
        "Přístup je blokován ochranou soukromí"
    );
    Ok(())
}
fn validate(
    sidecar: &Sidecar,
    identity: &SourceIdentity,
    original: [u32; 2],
    orientation: u8,
) -> Result<()> {
    ensure!(
        sidecar.app == "ATomImageViewer" && sidecar.version == 1,
        "Soubor úprav nepatří této aplikaci nebo má nepodporovanou verzi"
    );
    ensure!(
        sidecar.source_identity == *identity,
        "Zdrojový obrázek se změnil"
    );
    ensure!(
        identity.modified_ns.is_some(),
        "Nelze ověřit čas změny zdroje"
    );
    ensure!(
        sidecar.original == original
            && sidecar.orientation == orientation
            && (1..=8).contains(&orientation),
        "Rozměry nebo orientace zdroje se změnily"
    );
    let b = sidecar.crop;
    ensure!(
        b.width > 0
            && b.height > 0
            && b.x.checked_add(b.width).is_some_and(|x| x <= original[0])
            && b.y.checked_add(b.height).is_some_and(|y| y <= original[1]),
        "Neplatné hranice ořezu"
    );
    Ok(())
}
fn read_existing(path: &Path) -> Result<Option<(Sidecar, Vec<u8>, SourceIdentity)>> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    ensure!(
        meta.is_file() && !meta.file_type().is_symlink(),
        "Soubor úprav není běžný soubor"
    );
    ensure!(meta.len() <= LIMIT, "Soubor úprav je příliš velký");
    let mut file = fs::File::open(path)?;
    let opened = SourceIdentity::from_metadata(&file.metadata()?);
    ensure!(
        opened.modified_ns.is_some(),
        "Nelze ověřit čas změny souboru úprav"
    );
    ensure!(
        opened == SourceIdentity::from_metadata(&meta),
        "Soubor úprav se změnil"
    );
    let mut bytes = Vec::new();
    (&mut file).take(LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= LIMIT, "Soubor úprav je příliš velký");
    ensure!(
        SourceIdentity::from_metadata(&file.metadata()?) == opened,
        "Soubor úprav se změnil"
    );
    let after = fs::symlink_metadata(path)?;
    ensure!(
        after.is_file()
            && !after.file_type().is_symlink()
            && SourceIdentity::from_metadata(&after) == opened,
        "Soubor úprav se změnil"
    );
    let json: serde_json::Value =
        serde_json::from_slice(&bytes).context("Soubor úprav není platný")?;
    let exact = |value: &serde_json::Value, keys: &[&str]| {
        value.as_object().is_some_and(|obj| {
            obj.len() == keys.len() && keys.iter().all(|key| obj.contains_key(*key))
        })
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
    let sidecar: Sidecar = serde_json::from_value(json).context("Soubor úprav není platný")?;
    Ok(Some((sidecar, bytes, opened)))
}
/// Returns only a validated edit; callers treat an error as a visible warning and show the original.
pub fn load(
    source: &Path,
    identity: &SourceIdentity,
    original: [u32; 2],
    orientation: u8,
    policy: &RwLock<PrivacySnapshot>,
) -> Result<Option<Bounds>> {
    let path = sidecar_path(source)?;
    allowed(policy, source, &path)?;
    let Some((edit, _, _)) = read_existing(&path)? else {
        return Ok(None);
    };
    ensure!(
        is_supported_static(source)?,
        "Úpravu lze použít pouze na statický JPEG nebo PNG"
    );
    validate(&edit, identity, original, orientation)?;
    ensure!(
        crate::crop::source_identity(source)? == *identity,
        "Zdrojový obrázek se změnil"
    );
    Ok(Some(edit.crop))
}
/// Whether a well-formed own sidecar exists, including an edit for an older source version.
pub fn is_owned(source: &Path, policy: &RwLock<PrivacySnapshot>) -> Result<bool> {
    let path = sidecar_path(source)?;
    allowed(policy, source, &path)?;
    let Some((edit, _, _)) = read_existing(&path)? else {
        return Ok(false);
    };
    validate(
        &edit,
        &edit.source_identity,
        edit.original,
        edit.orientation,
    )?;
    Ok(true)
}
/// Saves beside the source. Existing files are replaced only if they are valid matching sidecars.
pub fn save(
    source: &Path,
    identity: &SourceIdentity,
    original: [u32; 2],
    orientation: u8,
    bounds: Bounds,
    policy: &RwLock<PrivacySnapshot>,
    cancel: &AtomicBool,
) -> Result<()> {
    ensure!(!cancel.load(Ordering::Acquire), "Uložení bylo zrušeno");
    let path = sidecar_path(source)?;
    allowed(policy, source, &path)?;
    ensure!(
        crate::crop::source_identity(source)? == *identity,
        "Zdrojový obrázek se změnil"
    );
    ensure!(
        is_supported_static(source)?,
        "Ořez je dostupný pouze pro statický JPEG nebo PNG"
    );
    let edit = Sidecar {
        app: "ATomImageViewer".into(),
        version: 1,
        source_identity: identity.clone(),
        original,
        orientation,
        crop: bounds,
    };
    validate(&edit, identity, original, orientation)?;
    let previous = read_existing(&path)?;
    if let Some((existing, _, _)) = &previous {
        validate(
            existing,
            &existing.source_identity,
            existing.original,
            existing.orientation,
        )?;
    }
    let bytes = serde_json::to_vec(&edit)?;
    ensure!(bytes.len() as u64 <= LIMIT, "Soubor úprav je příliš velký");
    let mut tmp = tempfile::NamedTempFile::new_in(source.parent().context("Chybí složka")?)?;
    tmp.write_all(&bytes)?;
    tmp.as_file().sync_all()?;
    allowed(policy, source, &path)?;
    ensure!(
        crate::crop::source_identity(source)? == *identity,
        "Zdrojový obrázek se změnil"
    );
    ensure!(!cancel.load(Ordering::Acquire), "Uložení bylo zrušeno");
    match previous {
        None => {
            let _guard = crate::privacy::commit_guard(policy, &[source, &path])?;
            ensure!(!cancel.load(Ordering::Acquire), "Uložení bylo zrušeno");
            tmp.persist_noclobber(&path).map_err(|e| e.error)?;
        }
        Some((_, old, stamp)) => {
            let Some((current, now, current_stamp)) = read_existing(&path)? else {
                bail!("Soubor úprav byl odstraněn")
            };
            validate(
                &current,
                &current.source_identity,
                current.original,
                current.orientation,
            )?;
            ensure!(
                now == old && current_stamp == stamp,
                "Soubor úprav se mezitím změnil"
            );
            ensure!(!cancel.load(Ordering::Acquire), "Uložení bylo zrušeno");
            let _guard = crate::privacy::commit_guard(policy, &[source, &path])?;
            ensure!(!cancel.load(Ordering::Acquire), "Uložení bylo zrušeno");
            tmp.persist(&path).map_err(|e| e.error)?;
        }
    }
    Ok(())
}
/// Rotate the JPEG's orientation and update its validated crop in displayed coordinates.
/// If updating the sidecar fails after the JPEG changes, the error explicitly reports the
/// partial result; callers must reload the actual source and sidecar rather than assume rollback.
pub fn rotate_jpeg_preserving_crop(
    source: &Path,
    clockwise: bool,
    identity: &SourceIdentity,
    original: [u32; 2],
    orientation: u8,
    expected_crop: Option<Bounds>,
    policy: &RwLock<PrivacySnapshot>,
) -> Result<()> {
    rotate_jpeg_preserving_crop_impl(
        source,
        clockwise,
        identity,
        original,
        orientation,
        expected_crop,
        policy,
        || {},
    )
}

#[allow(clippy::too_many_arguments)]
fn rotate_jpeg_preserving_crop_impl(
    source: &Path,
    clockwise: bool,
    identity: &SourceIdentity,
    original: [u32; 2],
    orientation: u8,
    expected_crop: Option<Bounds>,
    policy: &RwLock<PrivacySnapshot>,
    before_publish: impl FnMut(),
) -> Result<()> {
    use image::ImageDecoder;
    let path = sidecar_path(source)?;
    allowed(policy, source, &path)?;
    ensure!(
        crate::crop::source_identity(source)? == *identity,
        "Fotografie se od načtení změnila"
    );
    let reader = image::ImageReader::open(source)?.with_guessed_format()?;
    ensure!(
        reader.format() == Some(image::ImageFormat::Jpeg),
        "Otočit lze pouze JPEG"
    );
    let mut decoder = reader.into_decoder()?;
    let size = decoder.dimensions();
    let actual_orientation = decoder.orientation()?.to_exif();
    let displayed = if (5..=8).contains(&actual_orientation) {
        [size.1, size.0]
    } else {
        [size.0, size.1]
    };
    ensure!(
        actual_orientation == orientation
            && displayed == original
            && crate::metadata::read(source).orientation == u32::from(orientation),
        "Rozměry nebo orientace fotografie se od načtení změnily"
    );
    drop(decoder);
    ensure!(
        load(source, identity, original, orientation, policy)? == expected_crop,
        "Ořez se od načtení změnil"
    );
    let rotated = expected_crop
        .map(|bounds| {
            bounds
                .rotated(original, clockwise)
                .context("Neplatne souradnice orezu")
        })
        .transpose()?;
    allowed(policy, source, &path)?;
    ensure!(
        crate::crop::source_identity(source)? == *identity,
        "Fotografie se od načtení změnila"
    );
    crate::metadata::rotate_jpeg_impl(source, clockwise, &path, policy, before_publish)?;
    let update = (|| -> Result<()> {
        let updated_identity = crate::crop::source_identity(source)?;
        let updated_orientation =
            crate::metadata::rotated_orientation(u32::from(orientation), clockwise) as u8;
        let mut check = image::ImageReader::open(source)?
            .with_guessed_format()?
            .into_decoder()?;
        let actual = check.orientation()?.to_exif();
        let size = check.dimensions();
        let displayed = if (5..=8).contains(&actual) {
            [size.1, size.0]
        } else {
            [size.0, size.1]
        };
        ensure!(
            actual == updated_orientation && displayed == [original[1], original[0]],
            "Výsledná orientace neodpovídá očekávání"
        );
        drop(check);
        if let Some(bounds) = rotated {
            save(
                source,
                &updated_identity,
                [original[1], original[0]],
                updated_orientation,
                bounds,
                policy,
                &AtomicBool::new(false),
            )?;
        }
        Ok(())
    })();
    update.context("Fotografie byla otočena, ale následné ověření nebo aktualizace ořezu selhaly; znovu načtěte aktuální stav")?;
    Ok(())
}
/// Remove only the edit belonging to the source version that was replaced.
pub fn remove_after_overwrite(
    source: &Path,
    old_identity: &SourceIdentity,
    original: [u32; 2],
    orientation: u8,
    policy: &RwLock<PrivacySnapshot>,
) -> Result<bool> {
    let path = sidecar_path(source)?;
    allowed(policy, source, &path)?;
    let Some((edit, bytes, stamp)) = read_existing(&path)? else {
        return Ok(false);
    };
    validate(&edit, old_identity, original, orientation)?;
    allowed(policy, source, &path)?;
    let Some((current, current_bytes, current_stamp)) = read_existing(&path)? else {
        bail!("Soubor úprav byl odstraněn")
    };
    validate(&current, old_identity, original, orientation)?;
    ensure!(
        bytes == current_bytes && stamp == current_stamp,
        "Soubor úprav se mezitím změnil"
    );
    let _guard = crate::privacy::commit_guard(policy, &[source, &path])?;
    fs::remove_file(path)?;
    Ok(true)
}
/// Deletes only a valid matching own edit, never the original photo.
pub fn reset(
    source: &Path,
    identity: &SourceIdentity,
    _original: [u32; 2],
    _orientation: u8,
    policy: &RwLock<PrivacySnapshot>,
    cancel: &AtomicBool,
) -> Result<bool> {
    ensure!(!cancel.load(Ordering::Acquire), "Obnovení bylo zrušeno");
    let path = sidecar_path(source)?;
    allowed(policy, source, &path)?;
    ensure!(
        crate::crop::source_identity(source)? == *identity,
        "Zdrojový obrázek se změnil"
    );
    let Some((edit, old, stamp)) = read_existing(&path)? else {
        return Ok(false);
    };
    validate(
        &edit,
        &edit.source_identity,
        edit.original,
        edit.orientation,
    )?;
    allowed(policy, source, &path)?;
    ensure!(
        crate::crop::source_identity(source)? == *identity,
        "Zdrojový obrázek se změnil"
    );
    let Some((current, now, current_stamp)) = read_existing(&path)? else {
        bail!("Soubor úprav byl odstraněn")
    };
    validate(
        &current,
        &current.source_identity,
        current.original,
        current.orientation,
    )?;
    ensure!(
        old == now && stamp == current_stamp,
        "Soubor úprav se mezitím změnil"
    );
    ensure!(!cancel.load(Ordering::Acquire), "Obnovení bylo zrušeno");
    let _guard = crate::privacy::commit_guard(policy, &[source, &path])?;
    fs::remove_file(path)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    fn policy() -> RwLock<PrivacySnapshot> {
        RwLock::new(PrivacySnapshot {
            epoch: 0,
            folders: vec![],
            unlocked: false,
        })
    }
    fn picture(dir: &Path) -> PathBuf {
        let path = dir.join("příliš-猫.png");
        image::RgbaImage::from_pixel(20, 10, image::Rgba([30, 40, 50, 255]))
            .save(&path)
            .unwrap();
        path
    }
    #[test]
    fn new_edit_uses_atomviewer_and_legacy_edit_still_loads_and_resets() {
        let dir = tempfile::tempdir().unwrap();
        let path = picture(dir.path());
        let id = crate::crop::source_identity(&path).unwrap();
        let policy = policy();
        let cancel = AtomicBool::new(false);
        let crop = Bounds {
            x: 1,
            y: 1,
            width: 8,
            height: 6,
        };
        save(&path, &id, [20, 10], 1, crop, &policy, &cancel).unwrap();
        let current = path_with_suffix(&path, ".atomviewer.json").unwrap();
        let legacy = path_with_suffix(&path, ".atomimage.json").unwrap();
        assert!(current.is_file());
        fs::rename(&current, &legacy).unwrap();
        assert!(has_sidecar(&path).unwrap());
        assert_eq!(load(&path, &id, [20, 10], 1, &policy).unwrap(), Some(crop));
        assert!(reset(&path, &id, [20, 10], 1, &policy, &cancel).unwrap());
        assert!(!legacy.exists());
        assert!(!has_sidecar(&path).unwrap());
    }
    #[test]
    fn overwrite_cleanup_only_removes_matching_owned_sidecar() {
        let dir = tempfile::tempdir().unwrap();
        let path = picture(dir.path());
        let id = crate::crop::source_identity(&path).unwrap();
        let policy = policy();
        let cancel = AtomicBool::new(false);
        let crop = Bounds {
            x: 1,
            y: 1,
            width: 8,
            height: 6,
        };
        save(&path, &id, [20, 10], 1, crop, &policy, &cancel).unwrap();
        assert!(remove_after_overwrite(&path, &id, [20, 10], 1, &policy).unwrap());
        let side = sidecar_path(&path).unwrap();
        fs::write(&side, b"foreign").unwrap();
        assert!(remove_after_overwrite(&path, &id, [20, 10], 1, &policy).is_err());
        assert_eq!(fs::read(side).unwrap(), b"foreign");
    }
    #[test]
    fn save_load_replace_and_reset_leave_source_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let path = picture(dir.path());
        let bytes = fs::read(&path).unwrap();
        let id = crate::crop::source_identity(&path).unwrap();
        let policy = policy();
        let cancel = AtomicBool::new(false);
        let crop = Bounds {
            x: 2,
            y: 1,
            width: 8,
            height: 6,
        };
        assert!(load(&path, &id, [20, 10], 1, &policy).unwrap().is_none());
        save(&path, &id, [20, 10], 1, crop, &policy, &cancel).unwrap();
        assert_eq!(load(&path, &id, [20, 10], 1, &policy).unwrap(), Some(crop));
        let updated = Bounds {
            x: 1,
            y: 1,
            width: 5,
            height: 7,
        };
        save(&path, &id, [20, 10], 1, updated, &policy, &cancel).unwrap();
        assert_eq!(
            load(&path, &id, [20, 10], 1, &policy).unwrap(),
            Some(updated)
        );
        assert!(reset(&path, &id, [20, 10], 1, &policy, &cancel).unwrap());
        assert!(!reset(&path, &id, [20, 10], 1, &policy, &cancel).unwrap());
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    #[test]
    fn malformed_stale_oversized_foreign_and_cancel_do_not_overwrite_or_delete() {
        let dir = tempfile::tempdir().unwrap();
        let path = picture(dir.path());
        let side = sidecar_path(&path).unwrap();
        let id = crate::crop::source_identity(&path).unwrap();
        let policy = policy();
        let cancel = AtomicBool::new(false);
        let crop = Bounds {
            x: 0,
            y: 0,
            width: 10,
            height: 5,
        };
        for foreign in [
            b"not json".to_vec(),
            vec![b'x'; 65537],
            b"{\"version\":99}".to_vec(),
        ] {
            fs::write(&side, &foreign).unwrap();
            assert!(save(&path, &id, [20, 10], 1, crop, &policy, &cancel).is_err());
            assert!(reset(&path, &id, [20, 10], 1, &policy, &cancel).is_err());
            assert_eq!(fs::read(&side).unwrap(), foreign);
        }
        fs::remove_file(&side).unwrap();
        let invalid = Bounds {
            x: 19,
            y: 0,
            width: 2,
            height: 1,
        };
        assert!(save(&path, &id, [20, 10], 1, invalid, &policy, &cancel).is_err());
        assert!(!side.exists());
        cancel.store(true, Ordering::Release);
        assert!(save(&path, &id, [20, 10], 1, crop, &policy, &cancel).is_err());
        assert!(!side.exists());
        cancel.store(false, Ordering::Release);
        save(&path, &id, [20, 10], 1, crop, &policy, &cancel).unwrap();
        let edited = fs::read(&side).unwrap();
        image::RgbaImage::from_pixel(21, 10, image::Rgba([11, 22, 33, 255]))
            .save(&path)
            .unwrap();
        assert!(
            load(
                &path,
                &crate::crop::source_identity(&path).unwrap(),
                [20, 10],
                1,
                &policy
            )
            .is_err()
        );
        assert!(reset(&path, &id, [20, 10], 1, &policy, &cancel).is_err());
        assert_eq!(fs::read(&side).unwrap(), edited);
        assert!(is_owned(&path, &policy).unwrap());
        let current = crate::crop::source_identity(&path).unwrap();
        save(&path, &current, [21, 10], 1, crop, &policy, &cancel).unwrap();
        assert_eq!(
            load(&path, &current, [21, 10], 1, &policy).unwrap(),
            Some(crop)
        );
        assert!(reset(&path, &current, [21, 10], 1, &policy, &cancel).unwrap());
    }
    fn jpeg_scan(bytes: &[u8]) -> &[u8] {
        assert!(bytes.starts_with(&[0xff, 0xd8]));
        let mut pos = 2;
        while pos + 4 <= bytes.len() {
            assert_eq!(bytes[pos], 0xff);
            while bytes[pos] == 0xff {
                pos += 1;
            }
            let marker = bytes[pos];
            pos += 1;
            let len = u16::from_be_bytes([bytes[pos], bytes[pos + 1]]) as usize;
            if marker == 0xda {
                return &bytes[pos - 2..];
            }
            pos += len;
        }
        panic!("missing JPEG scan");
    }
    fn displayed(
        worker: &crate::media::Worker,
        path: &Path,
        id: u64,
    ) -> std::sync::Arc<crate::media::Photo> {
        worker
            .tx
            .send(crate::media::Command::LoadFresh(crate::media::Request {
                id,
                path: path.to_owned(),
                prefetch: vec![],
            }))
            .unwrap();
        worker
            .rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap()
            .photo
            .unwrap()
    }
    #[test]
    fn rotation_updates_sidecar_and_display_both_directions_without_reencoding_scan() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        let mut image = image::RgbImage::new(8, 6);
        for (x, y, pixel) in image.enumerate_pixels_mut() {
            *pixel = image::Rgb([(x * 25) as u8, (y * 35) as u8, 40]);
        }
        image.save(&path).unwrap();
        let raw = fs::read(&path).unwrap();
        let scan = jpeg_scan(&raw).to_vec();
        let policy = std::sync::Arc::new(policy());
        let cancel = AtomicBool::new(false);
        let id = crate::crop::source_identity(&path).unwrap();
        let original = Bounds {
            x: 1,
            y: 2,
            width: 4,
            height: 3,
        };
        save(&path, &id, [8, 6], 1, original, &policy, &cancel).unwrap();
        let worker = crate::media::Worker::start(policy.clone());
        let before = displayed(&worker, &path, 1);
        assert_eq!(
            (before.original, before.source_original, before.applied_crop),
            ([4, 3], [8, 6], Some(original))
        );
        rotate_jpeg_preserving_crop(
            &path,
            true,
            &before.source_identity,
            before.source_original,
            before.source_orientation,
            before.applied_crop,
            &policy,
        )
        .unwrap();
        assert_eq!(jpeg_scan(&fs::read(&path).unwrap()), scan);
        let after = displayed(&worker, &path, 2);
        assert_eq!(
            (
                after.original,
                after.source_original,
                after.source_orientation,
                after.applied_crop
            ),
            (
                [3, 4],
                [6, 8],
                6,
                Some(Bounds {
                    x: 1,
                    y: 1,
                    width: 3,
                    height: 4
                })
            )
        );
        for y in 0..3usize {
            for x in 0..4usize {
                let rotated_x = 2 - y;
                let rotated_y = x;
                assert_eq!(
                    before.pixels.pixels[y * 4 + x],
                    after.pixels.pixels[rotated_y * 3 + rotated_x]
                );
            }
        }
        rotate_jpeg_preserving_crop(
            &path,
            false,
            &after.source_identity,
            after.source_original,
            after.source_orientation,
            after.applied_crop,
            &policy,
        )
        .unwrap();
        assert_eq!(jpeg_scan(&fs::read(&path).unwrap()), scan);
        let back = displayed(&worker, &path, 3);
        assert_eq!(
            (
                back.original,
                back.source_original,
                back.source_orientation,
                back.applied_crop
            ),
            ([4, 3], [8, 6], 1, Some(original))
        );
    }
    #[test]
    fn rotation_lock_before_publish_preserves_source_and_sidecar() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        image::RgbImage::new(8, 6).save(&path).unwrap();
        let policy = std::sync::Arc::new(RwLock::new(PrivacySnapshot {
            epoch: 0,
            folders: vec![dir.path().to_owned()],
            unlocked: true,
        }));
        let id = crate::crop::source_identity(&path).unwrap();
        let crop = Bounds {
            x: 1,
            y: 1,
            width: 4,
            height: 3,
        };
        save(
            &path,
            &id,
            [8, 6],
            1,
            crop,
            &policy,
            &AtomicBool::new(false),
        )
        .unwrap();
        let side = sidecar_path(&path).unwrap();
        let original = fs::read(&path).unwrap();
        let original_side = fs::read(&side).unwrap();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let (resume_tx, resume_rx) = std::sync::mpsc::channel();
        let worker_path = path.clone();
        let worker_policy = policy.clone();
        let worker = std::thread::spawn(move || {
            rotate_jpeg_preserving_crop_impl(
                &worker_path,
                true,
                &id,
                [8, 6],
                1,
                Some(crop),
                &worker_policy,
                || {
                    ready_tx.send(()).unwrap();
                    resume_rx.recv().unwrap();
                },
            )
        });
        ready_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        policy.write().unwrap().unlocked = false;
        resume_tx.send(()).unwrap();
        assert!(worker.join().unwrap().is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(fs::read(&side).unwrap(), original_side);
    }
    #[cfg(windows)]
    #[test]
    fn rotation_lock_before_retry_preserves_source_and_sidecar() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        image::RgbImage::new(8, 6).save(&path).unwrap();
        let policy = RwLock::new(PrivacySnapshot {
            epoch: 0,
            folders: vec![dir.path().to_owned()],
            unlocked: true,
        });
        let id = crate::crop::source_identity(&path).unwrap();
        let crop = Bounds {
            x: 1,
            y: 1,
            width: 4,
            height: 3,
        };
        save(
            &path,
            &id,
            [8, 6],
            1,
            crop,
            &policy,
            &AtomicBool::new(false),
        )
        .unwrap();
        let side = sidecar_path(&path).unwrap();
        let original = fs::read(&path).unwrap();
        let original_side = fs::read(&side).unwrap();
        let permissions = fs::metadata(&path).unwrap().permissions();
        let mut attempts = 0;
        let result = rotate_jpeg_preserving_crop_impl(
            &path,
            true,
            &id,
            [8, 6],
            1,
            Some(crop),
            &policy,
            || {
                attempts += 1;
                if attempts == 1 {
                    let mut readonly = permissions.clone();
                    readonly.set_readonly(true);
                    fs::set_permissions(&path, readonly).unwrap();
                } else {
                    fs::set_permissions(&path, permissions.clone()).unwrap();
                    policy.write().unwrap().unlocked = false;
                }
            },
        );
        fs::set_permissions(&path, permissions).unwrap();
        assert!(result.is_err());
        assert_eq!(attempts, 2);
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(fs::read(&side).unwrap(), original_side);
    }
    #[test]
    fn rotation_rejects_stale_or_locked_state_before_changing_source() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        image::RgbImage::new(8, 6).save(&path).unwrap();
        let policy = policy();
        let id = crate::crop::source_identity(&path).unwrap();
        let crop = Bounds {
            x: 1,
            y: 1,
            width: 4,
            height: 3,
        };
        let cancel = AtomicBool::new(false);
        save(&path, &id, [8, 6], 1, crop, &policy, &cancel).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert!(rotate_jpeg_preserving_crop(&path, true, &id, [8, 6], 1, None, &policy).is_err());
        assert!(
            rotate_jpeg_preserving_crop(&path, true, &id, [8, 6], 6, Some(crop), &policy).is_err()
        );
        assert!(
            rotate_jpeg_preserving_crop(&path, true, &id, [9, 6], 1, Some(crop), &policy).is_err()
        );
        let mut stale = id.clone();
        stale.len += 1;
        assert!(
            rotate_jpeg_preserving_crop(&path, true, &stale, [8, 6], 1, Some(crop), &policy)
                .is_err()
        );
        let locked = RwLock::new(PrivacySnapshot {
            epoch: 0,
            folders: vec![dir.path().to_owned()],
            unlocked: false,
        });
        assert!(
            rotate_jpeg_preserving_crop(&path, true, &id, [8, 6], 1, Some(crop), &locked).is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), bytes);
        fs::write(sidecar_path(&path).unwrap(), b"foreign malformed").unwrap();
        assert!(
            rotate_jpeg_preserving_crop(&path, true, &id, [8, 6], 1, Some(crop), &policy).is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    #[test]
    fn locked_paths_and_animated_or_other_formats_are_denied() {
        let dir = tempfile::tempdir().unwrap();
        let path = picture(dir.path());
        let id = crate::crop::source_identity(&path).unwrap();
        let cancel = AtomicBool::new(false);
        let policy = RwLock::new(PrivacySnapshot {
            epoch: 0,
            folders: vec![dir.path().to_owned()],
            unlocked: false,
        });
        let b = Bounds {
            x: 0,
            y: 0,
            width: 5,
            height: 5,
        };
        assert!(save(&path, &id, [20, 10], 1, b, &policy, &cancel).is_err());
        assert!(!sidecar_path(&path).unwrap().exists());
        let apng = dir.path().join("animated.png");
        let mut bytes = vec![137, 80, 78, 71, 13, 10, 26, 10];
        bytes.extend(8u32.to_be_bytes());
        bytes.extend(b"acTL");
        bytes.extend([0; 12]);
        fs::write(&apng, bytes).unwrap();
        assert!(!is_supported_static(&apng).unwrap());
        let gif = dir.path().join("a.gif");
        fs::write(&gif, b"GIF89a012345").unwrap();
        assert!(!is_supported_static(&gif).unwrap());
    }
}
