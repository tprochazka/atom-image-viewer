//! Sidecar edits are separate from the photo and never overwrite unrelated files.
use crate::localization::text as tr;
use crate::{
    crop::{Bounds, SourceIdentity},
    privacy::PrivacySnapshot,
};
use anyhow::{Context, Result, bail, ensure};
use blake2::{Blake2s256, Digest};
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

#[cfg(test)]
use crate::files::path_with_suffix;
pub(crate) use crate::files::sidecar_metadata;

pub(crate) fn has_sidecar(source: &Path) -> Result<bool> {
    Ok(!sidecar_metadata(source)?
        .1
        .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound))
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
        walked = walked.checked_add(8).context(tr("invalid-png-header"))?;
        let n = u32::from_be_bytes(h[..4].try_into().unwrap()) as u64;
        if &h[4..] == b"acTL" {
            return Ok(false);
        }
        if &h[4..] == b"IDAT" {
            return Ok(true);
        }
        ensure!(&h[4..] != b"IEND", tr("the-png-contains-no-image-data"));
        walked = walked
            .checked_add(n + 4)
            .context(tr("invalid-png-header"))?;
        ensure!(
            walked <= 4 * 1024 * 1024,
            tr("the-png-header-is-too-large-to-verify")
        );
        file.seek(SeekFrom::Current((n + 4) as i64))?;
    }
    bail!(tr("too-many-png-chunks"))
}
fn allowed(policy: &RwLock<PrivacySnapshot>, source: &Path, sidecar: &Path) -> Result<()> {
    let parent = source.parent().context(tr("the-folder-is-missing"))?;
    ensure!(
        crate::privacy::allows_worker(policy, source)
            && crate::privacy::allows_worker(policy, sidecar)
            && crate::privacy::allows_worker(policy, parent),
        tr("access-is-blocked-by-privacy-protection")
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
        tr("the-edit-file-belongs-to-another-application-or")
    );
    ensure!(
        sidecar.source_identity == *identity,
        tr("the-source-image-has-changed")
    );
    ensure!(
        identity.modified_ns.is_some(),
        tr("could-not-verify-the-source-modification-time")
    );
    ensure!(
        sidecar.original == original
            && sidecar.orientation == orientation
            && (1..=8).contains(&orientation),
        tr("the-source-dimensions-or-orientation-have-changed")
    );
    let b = sidecar.crop;
    ensure!(
        b.width > 0
            && b.height > 0
            && b.x.checked_add(b.width).is_some_and(|x| x <= original[0])
            && b.y.checked_add(b.height).is_some_and(|y| y <= original[1]),
        tr("invalid-crop-bounds")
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
        tr("the-edit-file-is-not-a-regular-file")
    );
    ensure!(meta.len() <= LIMIT, tr("the-edit-file-is-too-large"));
    let mut file = fs::File::open(path)?;
    let opened = SourceIdentity::from_metadata(&file.metadata()?);
    ensure!(
        opened.modified_ns.is_some(),
        tr("could-not-verify-the-edit-file-s-modification")
    );
    ensure!(
        opened == SourceIdentity::from_metadata(&meta),
        tr("the-edit-file-has-changed")
    );
    let mut bytes = Vec::new();
    (&mut file).take(LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= LIMIT,
        tr("the-edit-file-is-too-large")
    );
    ensure!(
        SourceIdentity::from_metadata(&file.metadata()?) == opened,
        tr("the-edit-file-has-changed")
    );
    let after = fs::symlink_metadata(path)?;
    ensure!(
        after.is_file()
            && !after.file_type().is_symlink()
            && SourceIdentity::from_metadata(&after) == opened,
        tr("the-edit-file-has-changed")
    );
    let json: serde_json::Value =
        serde_json::from_slice(&bytes).context(tr("the-edit-file-is-invalid"))?;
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
        tr("the-edit-file-contains-unknown-fields")
    );
    let sidecar: Sidecar = serde_json::from_value(json).context(tr("the-edit-file-is-invalid"))?;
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
        tr("edits-are-supported-only-for-static-jpeg-and")
    );
    validate(&edit, identity, original, orientation)?;
    ensure!(
        crate::crop::source_identity(source)? == *identity,
        tr("the-source-image-has-changed")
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EditRevision(Option<[u8; 32]>);

#[derive(Clone, Copy, Debug)]
pub(crate) struct EditorEdit {
    pub revision: EditRevision,
    pub bounds: Option<Bounds>,
}

fn edit_revision(existing: Option<&(Sidecar, Vec<u8>, SourceIdentity)>) -> EditRevision {
    EditRevision(existing.map(|(_, bytes, _)| Blake2s256::digest(bytes).into()))
}

pub(crate) fn read_editor_edit(
    source: &Path,
    identity: &SourceIdentity,
    original: [u32; 2],
    orientation: u8,
    policy: &RwLock<PrivacySnapshot>,
) -> Result<EditorEdit> {
    let path = sidecar_path(source)?;
    allowed(policy, source, &path)?;
    let existing = read_existing(&path)?;
    Ok(EditorEdit {
        revision: edit_revision(existing.as_ref()),
        bounds: existing.as_ref().and_then(|(edit, _, _)| {
            validate(edit, identity, original, orientation)
                .ok()
                .map(|()| edit.crop)
        }),
    })
}

// A non-destructive edit never replaces the source, so its open handle
// provides a stable advisory lock across concurrent save and reset calls.
fn lock_editor_source(source: &Path, identity: &SourceIdentity) -> Result<fs::File> {
    let file = fs::File::open(source)?;
    file.lock()?;
    ensure!(
        SourceIdentity::from_metadata(&file.metadata()?) == *identity
            && crate::crop::source_identity(source)? == *identity,
        tr("the-source-image-has-changed")
    );
    Ok(file)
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
    let expected = read_editor_edit(source, identity, original, orientation, policy)?.revision;
    save_checked(
        source,
        identity,
        original,
        orientation,
        bounds,
        expected,
        policy,
        cancel,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn save_checked(
    source: &Path,
    identity: &SourceIdentity,
    original: [u32; 2],
    orientation: u8,
    bounds: Bounds,
    expected: EditRevision,
    policy: &RwLock<PrivacySnapshot>,
    cancel: &AtomicBool,
) -> Result<()> {
    ensure!(!cancel.load(Ordering::Acquire), tr("saving-was-cancelled"));
    let path = sidecar_path(source)?;
    allowed(policy, source, &path)?;
    ensure!(
        crate::crop::source_identity(source)? == *identity,
        tr("the-source-image-has-changed")
    );
    ensure!(
        is_supported_static(source)?,
        tr("cropping-is-supported-only-for-static-jpeg-and")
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
    let _locked_source = lock_editor_source(source, identity)?;
    let previous = read_existing(&path)?;
    ensure!(
        edit_revision(previous.as_ref()) == expected,
        tr("the-edit-file-changed-in-the-meantime")
    );
    if let Some((existing, _, _)) = &previous {
        validate(
            existing,
            &existing.source_identity,
            existing.original,
            existing.orientation,
        )?;
    }
    let bytes = serde_json::to_vec(&edit)?;
    ensure!(
        bytes.len() as u64 <= LIMIT,
        tr("the-edit-file-is-too-large")
    );
    let mut tmp =
        tempfile::NamedTempFile::new_in(source.parent().context(tr("the-folder-is-missing"))?)?;
    tmp.write_all(&bytes)?;
    tmp.as_file().sync_all()?;
    allowed(policy, source, &path)?;
    ensure!(
        crate::crop::source_identity(source)? == *identity,
        tr("the-source-image-has-changed")
    );
    ensure!(!cancel.load(Ordering::Acquire), tr("saving-was-cancelled"));
    match previous {
        None => {
            let _guard = crate::privacy::commit_guard(policy, &[source, &path])?;
            ensure!(!cancel.load(Ordering::Acquire), tr("saving-was-cancelled"));
            #[cfg(target_os = "macos")]
            crate::files::persist_staged_file(tmp.into_temp_path(), &path)?;
            #[cfg(not(target_os = "macos"))]
            tmp.persist_noclobber(&path).map_err(|e| e.error)?;
        }
        Some((_, old, stamp)) => {
            let Some((current, now, current_stamp)) = read_existing(&path)? else {
                bail!(tr("the-edit-file-was-removed"))
            };
            validate(
                &current,
                &current.source_identity,
                current.original,
                current.orientation,
            )?;
            ensure!(
                now == old && current_stamp == stamp,
                tr("the-edit-file-changed-in-the-meantime")
            );
            ensure!(!cancel.load(Ordering::Acquire), tr("saving-was-cancelled"));
            let _guard = crate::privacy::commit_guard(policy, &[source, &path])?;
            ensure!(!cancel.load(Ordering::Acquire), tr("saving-was-cancelled"));
            tmp.persist(&path).map_err(|e| e.error)?;
        }
    }
    Ok(())
}
/// Rotate the photo and update its validated crop in displayed coordinates.
/// If updating the sidecar fails after the photo changes, the error explicitly reports the
/// partial result; callers must reload the actual source and sidecar rather than assume rollback.
#[allow(clippy::too_many_arguments)]
pub fn rotate_preserving_crop(
    source: &Path,
    clockwise: bool,
    identity: &SourceIdentity,
    original: [u32; 2],
    orientation: u8,
    expected_crop: Option<Bounds>,
    policy: &RwLock<PrivacySnapshot>,
    mode: crate::settings::ExifRotation,
) -> Result<()> {
    rotate_preserving_crop_impl(
        source,
        clockwise,
        identity,
        original,
        orientation,
        expected_crop,
        policy,
        mode,
        || {},
    )
}

#[allow(clippy::too_many_arguments)]
fn rotate_preserving_crop_impl(
    source: &Path,
    clockwise: bool,
    identity: &SourceIdentity,
    original: [u32; 2],
    orientation: u8,
    expected_crop: Option<Bounds>,
    policy: &RwLock<PrivacySnapshot>,
    mode: crate::settings::ExifRotation,
    before_publish: impl FnMut(),
) -> Result<()> {
    use image::ImageDecoder;
    let path = sidecar_path(source)?;
    allowed(policy, source, &path)?;
    ensure!(
        crate::crop::source_identity(source)? == *identity,
        tr("the-photo-has-changed-since-it-was-loaded")
    );
    let reader = image::ImageReader::open(source)?.with_guessed_format()?;
    let format = reader
        .format()
        .filter(|format| crate::rotation::supports(source, Some(*format)))
        .context(tr("the-image-cannot-be-rewritten-in-its-original-format"))?;
    let mut decoder = reader.into_decoder()?;
    let size = decoder.dimensions();
    let has_alpha = decoder.color_type().has_alpha();
    let actual_orientation = decoder.orientation()?.to_exif();
    let displayed = if (5..=8).contains(&actual_orientation) {
        [size.1, size.0]
    } else {
        [size.0, size.1]
    };
    ensure!(
        actual_orientation == orientation && displayed == original,
        tr("the-photo-dimensions-or-orientation-have-changed-since")
    );
    drop(decoder);
    ensure!(
        load(source, identity, original, orientation, policy)? == expected_crop,
        tr("the-crop-has-changed-since-it-was-loaded")
    );
    let rotated = expected_crop
        .map(|bounds| {
            bounds
                .rotated(original, clockwise)
                .context(tr("invalid-crop-coordinates"))
        })
        .transpose()?;
    allowed(policy, source, &path)?;
    ensure!(
        crate::crop::source_identity(source)? == *identity,
        tr("the-photo-has-changed-since-it-was-loaded")
    );
    let mut updated_orientation = 1;
    crate::metadata::rewrite_photo(source, &path, identity, policy, before_publish, |output| {
        updated_orientation = crate::rotation::write(
            source,
            output,
            format,
            clockwise,
            orientation,
            size,
            has_alpha,
            mode,
        )?;
        ensure!(
            output.metadata()?.len() <= crate::metadata::MAX_REWRITE_BYTES,
            tr("the-file-is-too-large-for-an-atomic")
        );
        // Both metadata and pixel rotations must be decodable before replacing the original.
        output.rewind()?;
        let reader =
            image::ImageReader::new(std::io::BufReader::new(output)).with_guessed_format()?;
        ensure!(
            reader.format() == Some(format),
            tr("the-image-cannot-be-rewritten-in-its-original-format")
        );
        let mut check = reader.into_decoder()?;
        let actual = check.orientation()?.to_exif();
        let (w, h) = check.dimensions();
        let displayed = if (5..=8).contains(&actual) {
            [h, w]
        } else {
            [w, h]
        };
        ensure!(
            actual == updated_orientation
                && (displayed == [original[1], original[0]] || format == image::ImageFormat::Ico),
            tr("the-resulting-orientation-is-unexpected")
        );
        Ok(())
    })?;
    let update = (|| -> Result<()> {
        let updated_identity = crate::crop::source_identity(source)?;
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
            actual == updated_orientation
                && (displayed == [original[1], original[0]] || format == image::ImageFormat::Ico),
            tr("the-resulting-orientation-is-unexpected")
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
    update.context(tr("the-photo-was-rotated-but-verification-or-crop"))?;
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
        bail!(tr("the-edit-file-was-removed"))
    };
    validate(&current, old_identity, original, orientation)?;
    ensure!(
        bytes == current_bytes && stamp == current_stamp,
        tr("the-edit-file-changed-in-the-meantime")
    );
    let _guard = crate::privacy::commit_guard(policy, &[source, &path])?;
    fs::remove_file(path)?;
    Ok(true)
}
/// Deletes only a valid matching own edit, never the original photo.
pub fn reset(
    source: &Path,
    identity: &SourceIdentity,
    original: [u32; 2],
    orientation: u8,
    policy: &RwLock<PrivacySnapshot>,
    cancel: &AtomicBool,
) -> Result<bool> {
    let expected = read_editor_edit(source, identity, original, orientation, policy)?.revision;
    reset_checked(source, identity, expected, policy, cancel)
}

pub(crate) fn reset_checked(
    source: &Path,
    identity: &SourceIdentity,
    expected: EditRevision,
    policy: &RwLock<PrivacySnapshot>,
    cancel: &AtomicBool,
) -> Result<bool> {
    ensure!(
        !cancel.load(Ordering::Acquire),
        tr("restoring-was-cancelled")
    );
    let path = sidecar_path(source)?;
    allowed(policy, source, &path)?;
    ensure!(
        crate::crop::source_identity(source)? == *identity,
        tr("the-source-image-has-changed")
    );
    let _locked_source = lock_editor_source(source, identity)?;
    let previous = read_existing(&path)?;
    ensure!(
        edit_revision(previous.as_ref()) == expected,
        tr("the-edit-file-changed-in-the-meantime")
    );
    let Some((edit, old, stamp)) = previous else {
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
        tr("the-source-image-has-changed")
    );
    let Some((current, now, current_stamp)) = read_existing(&path)? else {
        bail!(tr("the-edit-file-was-removed"))
    };
    validate(
        &current,
        &current.source_identity,
        current.original,
        current.orientation,
    )?;
    ensure!(
        old == now && stamp == current_stamp,
        tr("the-edit-file-changed-in-the-meantime")
    );
    ensure!(
        !cancel.load(Ordering::Acquire),
        tr("restoring-was-cancelled")
    );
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
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        })
    }
    #[test]
    fn editor_cannot_replace_or_reset_an_edit_saved_by_another_window() {
        let dir = tempfile::tempdir().unwrap();
        let path = picture(dir.path());
        let identity = crate::crop::source_identity(&path).unwrap();
        let policy = policy();
        let cancel = AtomicBool::new(false);
        let original = [20, 10];
        let first = Bounds {
            x: 1,
            y: 1,
            width: 10,
            height: 7,
        };
        let latest = Bounds { x: 2, ..first };
        save(&path, &identity, original, 1, first, &policy, &cancel).unwrap();
        let stale = read_editor_edit(&path, &identity, original, 1, &policy).unwrap();
        assert_eq!(stale.bounds, Some(first));
        save(&path, &identity, original, 1, latest, &policy, &cancel).unwrap();
        assert!(
            save_checked(
                &path,
                &identity,
                original,
                1,
                first,
                stale.revision,
                &policy,
                &cancel
            )
            .is_err()
        );
        assert!(reset_checked(&path, &identity, stale.revision, &policy, &cancel).is_err());
        assert_eq!(
            load(&path, &identity, original, 1, &policy).unwrap(),
            Some(latest)
        );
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
    fn rotation_preserves_format_and_rotates_displayed_pixels() {
        use image::{DynamicImage, ImageDecoder, ImageReader};

        let dir = tempfile::tempdir().unwrap();
        let policy = policy();
        let mut pixels = image::RgbImage::new(8, 6);
        for (x, y, pixel) in pixels.enumerate_pixels_mut() {
            *pixel = image::Rgb([(x * 25) as u8, (y * 35) as u8, 40]);
        }
        use crate::settings::ExifRotation;
        let cases = [
            ("jpe", ExifRotation::Always, 6),
            ("jpe", ExifRotation::LossyOnly, 6),
            ("png", ExifRotation::Always, 6),
            ("png", ExifRotation::LossyOnly, 1),
            ("webp", ExifRotation::Always, 6),
            ("webp", ExifRotation::LossyOnly, 1),
            ("bmp", ExifRotation::Always, 1),
            ("tiff", ExifRotation::Always, 6),
            ("tiff", ExifRotation::LossyOnly, 1),
            ("ico", ExifRotation::Always, 1),
            ("gif", ExifRotation::Always, 1),
        ];
        for (extension, mode, first_orientation) in cases {
            let path = dir.path().join(format!("photo.{extension}"));
            if extension == "jpe" {
                pixels
                    .save_with_format(&path, image::ImageFormat::Jpeg)
                    .unwrap();
            } else if extension == "ico" {
                DynamicImage::ImageRgb8(pixels.clone())
                    .to_rgba8()
                    .save(&path)
                    .unwrap();
            } else {
                pixels.save(&path).unwrap();
            }
            let read = || {
                let reader = ImageReader::open(&path)
                    .unwrap()
                    .with_guessed_format()
                    .unwrap();
                let format = reader.format().unwrap();
                let mut decoder = reader.into_decoder().unwrap();
                let orientation = decoder.orientation().unwrap();
                let mut image = DynamicImage::from_decoder(decoder).unwrap();
                image.apply_orientation(orientation);
                (format, orientation.to_exif(), image.to_rgba8())
            };
            let (format, orientation, original) = read();
            let mut size = [original.width(), original.height()];
            let mut orientation = orientation;
            for clockwise in [true, false] {
                let identity = crate::crop::source_identity(&path).unwrap();
                rotate_preserving_crop(
                    &path,
                    clockwise,
                    &identity,
                    size,
                    orientation,
                    None,
                    &policy,
                    mode,
                )
                .unwrap_or_else(|error| panic!("{extension}: {error:#}"));
                let (actual_format, actual_orientation, actual) = read();
                assert_eq!(actual_format, format, "{extension}");
                assert_eq!(
                    actual_orientation,
                    if clockwise { first_orientation } else { 1 },
                    "{extension}, {mode:?}"
                );
                let expected = if clockwise {
                    image::imageops::rotate90(&original)
                } else {
                    original.clone()
                };
                assert_eq!(actual, expected, "{extension}");
                orientation = actual_orientation;
                size.swap(0, 1);
            }
        }
    }

    #[test]
    fn never_uses_physical_jpeg_rotation_even_when_orientation_already_exists() {
        use image::{ImageDecoder, ImageReader};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        image::RgbImage::from_pixel(8, 6, image::Rgb([30, 60, 90]))
            .save(&path)
            .unwrap();
        let original = fs::read(&path).unwrap();
        fs::write(
            &path,
            crate::metadata::jpeg_with_orientation(&original, 6).unwrap(),
        )
        .unwrap();
        let identity = crate::crop::source_identity(&path).unwrap();
        rotate_preserving_crop(
            &path,
            true,
            &identity,
            [6, 8],
            6,
            None,
            &policy(),
            crate::settings::ExifRotation::Never,
        )
        .unwrap();
        let mut decoder = ImageReader::open(&path).unwrap().into_decoder().unwrap();
        assert_eq!(decoder.dimensions(), (8, 6));
        assert_eq!(decoder.orientation().unwrap().to_exif(), 1);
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
        rotate_preserving_crop(
            &path,
            true,
            &before.source_identity,
            before.source_original,
            before.source_orientation,
            before.applied_crop,
            &policy,
            crate::settings::ExifRotation::Always,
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
        rotate_preserving_crop(
            &path,
            false,
            &after.source_identity,
            after.source_original,
            after.source_orientation,
            after.applied_crop,
            &policy,
            crate::settings::ExifRotation::Always,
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
            canonical_locations: Default::default(),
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
            rotate_preserving_crop_impl(
                &worker_path,
                true,
                &id,
                [8, 6],
                1,
                Some(crop),
                &worker_policy,
                crate::settings::ExifRotation::Always,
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
            canonical_locations: Default::default(),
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
        let result = rotate_preserving_crop_impl(
            &path,
            true,
            &id,
            [8, 6],
            1,
            Some(crop),
            &policy,
            crate::settings::ExifRotation::Always,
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
        assert!(
            rotate_preserving_crop(
                &path,
                true,
                &id,
                [8, 6],
                1,
                None,
                &policy,
                crate::settings::ExifRotation::Always
            )
            .is_err()
        );
        assert!(
            rotate_preserving_crop(
                &path,
                true,
                &id,
                [8, 6],
                6,
                Some(crop),
                &policy,
                crate::settings::ExifRotation::Always
            )
            .is_err()
        );
        assert!(
            rotate_preserving_crop(
                &path,
                true,
                &id,
                [9, 6],
                1,
                Some(crop),
                &policy,
                crate::settings::ExifRotation::Always
            )
            .is_err()
        );
        let mut stale = id.clone();
        stale.len += 1;
        assert!(
            rotate_preserving_crop(
                &path,
                true,
                &stale,
                [8, 6],
                1,
                Some(crop),
                &policy,
                crate::settings::ExifRotation::Always
            )
            .is_err()
        );
        let locked = RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![dir.path().to_owned()],
            unlocked: false,
        });
        assert!(
            rotate_preserving_crop(
                &path,
                true,
                &id,
                [8, 6],
                1,
                Some(crop),
                &locked,
                crate::settings::ExifRotation::Always
            )
            .is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), bytes);
        fs::write(sidecar_path(&path).unwrap(), b"foreign malformed").unwrap();
        assert!(
            rotate_preserving_crop(
                &path,
                true,
                &id,
                [8, 6],
                1,
                Some(crop),
                &policy,
                crate::settings::ExifRotation::Always
            )
            .is_err()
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
            canonical_locations: Default::default(),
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
