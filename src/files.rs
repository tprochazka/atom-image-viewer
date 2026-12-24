use crate::localization::{format as trf, text as tr};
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

pub(crate) const BUILTIN_FORMATS: &[(&str, &[&str])] = &[
    ("JPEG", &["jpg", "jpeg", "jpe", "jfif"]),
    ("PNG", &["png"]),
    ("GIF", &["gif"]),
    ("WebP", &["webp"]),
    ("BMP", &["bmp"]),
    ("TIFF", &["tif", "tiff"]),
    ("ICO", &["ico", "icon"]),
];
pub(crate) fn is_builtin_extension(extension: &str) -> bool {
    BUILTIN_FORMATS
        .iter()
        .flat_map(|(_, extensions)| *extensions)
        .any(|builtin| extension.eq_ignore_ascii_case(builtin))
}

pub fn is_image(path: &Path) -> bool {
    let Some(extension) = path.extension().and_then(|extension| extension.to_str()) else {
        return false;
    };
    if is_builtin_extension(extension) {
        return true;
    }
    #[cfg(all(
        feature = "gui",
        any(windows, target_os = "linux", target_os = "macos")
    ))]
    if crate::codec_plugins::plugin_for_extension(extension).is_some() {
        return true;
    }
    #[cfg(feature = "gui")]
    return crate::image_formats::is_additional_extension(extension);
    #[cfg(not(feature = "gui"))]
    false
}
pub fn renamed_path(path: &Path, name: &str) -> Result<PathBuf> {
    ensure!(
        !name.trim().is_empty() && name == name.trim(),
        tr("the-name-must-not-be-empty-or-end")
    );
    ensure!(
        !name
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
            && !name.ends_with('.'),
        tr("the-name-contains-invalid-characters")
    );
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    ensure!(
        ![
            "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
            "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9"
        ]
        .contains(&stem.as_str()),
        tr("reserved-windows-name")
    );
    let target = path.with_file_name(name);
    ensure!(
        is_image(&target),
        tr("use-a-supported-image-file-extension")
    );
    Ok(target)
}
type SharedPolicy = Arc<RwLock<crate::privacy::PrivacySnapshot>>;

fn authorize(policy: &SharedPolicy, paths: &[&Path]) -> Result<crate::privacy::PrivacySnapshot> {
    let snapshot = policy
        .read()
        .map_err(|_| anyhow::anyhow!(tr("privacy-protection-is-unavailable")))?
        .clone();
    ensure!(
        paths.iter().all(|path| snapshot.allows(path)),
        tr("the-file-or-folder-is-locked")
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
        .map_err(|_| anyhow::anyhow!(tr("privacy-protection-is-unavailable")))?;
    ensure!(
        crate::privacy::same_policy(&current, &snapshot),
        tr("privacy-settings-have-changed")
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
        tr("cannot-rename-a-folder-or-link")
    );
    if let Some(expected) = expected {
        verify_move_source(path, expected)?;
    }
    if dest == path {
        return Ok(dest);
    }
    ensure!(!dest.exists(), tr("the-destination-file-already-exists-2"));
    let renamed = with_companion_authorized(path, &dest, policy, |_| {
        if let Some(expected) = expected {
            verify_move_source(path, expected)?;
        }
        rename_no_replace(path, &dest).context(tr("could-not-rename-the-file"))
    });
    #[cfg(target_os = "macos")]
    if renamed.as_ref().is_err_and(|error| {
        error
            .downcast_ref::<std::io::Error>()
            .is_some_and(macos_volume_rejects_exclusive_rename)
    }) {
        let folder = dest
            .parent()
            .context(tr("the-destination-folder-is-missing"))?;
        move_photo_copy(path, &dest, folder, &source, policy, || {})?;
        return Ok(dest);
    }
    renamed?;
    Ok(dest)
}
pub fn move_photo_authorized(path: &Path, folder: &Path, policy: &SharedPolicy) -> Result<PathBuf> {
    move_photo_checked(path, folder, None, policy, None).map(|(path, _)| path)
}
pub fn move_photo_authorized_expected(
    path: &Path,
    folder: &Path,
    policy: &SharedPolicy,
    expected: &crate::crop::SourceIdentity,
) -> Result<PathBuf> {
    move_photo_checked(path, folder, None, policy, Some(expected)).map(|(path, _)| path)
}
/// Move under a user-chosen name without replacing a file created concurrently.
pub fn move_photo_named_authorized_expected(
    path: &Path,
    folder: &Path,
    name: &str,
    policy: &SharedPolicy,
    expected: &crate::crop::SourceIdentity,
) -> Result<PathBuf> {
    move_photo_checked(path, folder, Some(name), policy, Some(expected)).map(|(path, _)| path)
}

/// Replace only the destination the caller inspected. Existing owned edit data
/// is backed up together with the image until the new image is committed.
pub fn move_photo_replace_authorized_expected(
    path: &Path,
    folder: &Path,
    policy: &SharedPolicy,
    expected_source: &crate::crop::SourceIdentity,
    expected_target: &crate::crop::SourceIdentity,
) -> Result<PathBuf> {
    move_photo_replace_with_undo(path, folder, policy, expected_source, expected_target, None)
        .map(|(destination, _, _)| destination)
}

pub(crate) struct MoveReplacement {
    target_backup: tempfile::TempDir,
    source_backup: tempfile::TempDir,
    recovery: Option<crate::move_recovery::Journal>,
    portable: bool,
}

pub(crate) struct MoveReceipt {
    pub original: PathBuf,
    pub destination: PathBuf,
    pub identity: crate::crop::SourceIdentity,
    pub replacement: Option<MoveReplacement>,
}

impl MoveReceipt {
    pub(crate) fn undo(&mut self, policy: &SharedPolicy) -> Result<()> {
        let original = &self.original;
        let destination = &self.destination;
        if self.replacement.is_none() {
            let folder = original
                .parent()
                .context(tr("the-original-folder-is-missing"))?;
            let name = original
                .file_name()
                .context(tr("the-original-name-is-missing"))?;
            ensure!(
                original != destination,
                tr("the-source-and-destination-are-the-same")
            );
            // This name came from the filesystem. Preserve its exact bytes even
            // when the rename dialog would reject it as a new name.
            move_photo_to_checked(
                destination,
                folder,
                folder.join(name),
                policy,
                Some(&self.identity),
            )?;
            return Ok(());
        }
        let backup = self.replacement.as_mut().unwrap();
        let portable = backup.portable;
        let source_image = backup.source_backup.path().join("image");
        let source_side = backup.source_backup.path().join("sidecar");
        let target_image = backup.target_backup.path().join("image");
        let target_side = backup.target_backup.path().join("sidecar");
        let moved_image = backup.target_backup.path().join("moved-image");
        let moved_side = backup.target_backup.path().join("moved-sidecar");
        let original_side = companion_path(original)?;
        let destination_side = companion_path(destination)?;
        authorize(
            policy,
            &[original, destination, &source_image, &target_image],
        )?;
        ensure!(
            same_file_contents(&source_image, destination),
            tr("the-moved-photo-has-changed")
        );
        let expected_side = read_companion(&source_side)?;
        let current_side = read_companion(&destination_side)?;
        let expected_destination_edit = expected_side
            .as_ref()
            .map(|side| companion_bytes_for(side, &self.identity))
            .transpose()?;
        ensure!(
            expected_destination_edit.as_ref() == current_side.as_ref().map(|side| &side.bytes),
            tr("the-moved-photo-s-edit-file-has-changed")
        );
        let mut steps: Vec<(&Path, &Path)> = vec![(destination, &moved_image)];
        if current_side.is_some() {
            steps.push((&destination_side, &moved_side));
        }
        steps.push((&source_image, original));
        if expected_side.is_some() {
            steps.push((&source_side, &original_side));
        }
        steps.push((&target_image, destination));
        if read_companion(&target_side)?.is_some() {
            steps.push((&target_side, &destination_side));
        }
        if let Some(recovery) = &mut backup.recovery {
            recovery.begin_undo()?;
        }
        let mut completed = 0;
        let result = authorized_commit(
            policy,
            &[original, destination, &source_image, &target_image],
            || {
                verify_move_source(destination, &self.identity)?;
                ensure!(
                    read_companion(&destination_side)?
                        .as_ref()
                        .map(|side| &side.bytes)
                        == current_side.as_ref().map(|side| &side.bytes),
                    tr("the-edit-file-has-changed")
                );
                for path in [original, &original_side] {
                    ensure!(
                        fs::symlink_metadata(path)
                            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound),
                        tr("the-original-name-or-edit-file-already-exists")
                    );
                }
                for (from, to) in &steps {
                    relocate_for_move(from, to, portable)?;
                    completed += 1;
                }
                Ok(())
            },
        );
        if let Err(error) = result {
            let mut restored = true;
            for (from, to) in steps[..completed].iter().rev() {
                restored &= relocate_for_move(to, from, portable).is_ok();
            }
            if !restored {
                let backup = self.replacement.take().unwrap();
                let original_backup = backup.source_backup.keep();
                let target_backup = backup.target_backup.keep();
                if let Some(recovery) = backup.recovery {
                    recovery.keep();
                }
                anyhow::bail!(trf(
                    "backups-remain-in-and",
                    &[
                        ("error", format!("{:#}", error)),
                        ("a", (original_backup.display()).to_string()),
                        ("b", (target_backup.display()).to_string())
                    ]
                ));
            }
            if let Some(recovery) = &mut backup.recovery {
                // The attempt failed, but all completed steps were reversed.
                // A later crash should preserve the committed original move.
                recovery.commit()?;
            }
            return Err(error);
        }
        Ok(())
    }
}

pub(crate) fn move_photo_replace_with_undo(
    path: &Path,
    folder: &Path,
    policy: &SharedPolicy,
    expected_source: &crate::crop::SourceIdentity,
    expected_target: &crate::crop::SourceIdentity,
    recovery_dir: Option<&Path>,
) -> Result<(PathBuf, crate::crop::SourceIdentity, MoveReplacement)> {
    use std::io::Write;
    let dest = folder.join(path.file_name().context(tr("the-name-is-missing"))?);
    ensure!(
        dest != path && fs::canonicalize(path)? != fs::canonicalize(&dest)?,
        tr("the-source-and-destination-are-the-same")
    );
    authorize(policy, &[path, &dest])?;
    verify_move_source(path, expected_source)?;
    verify_move_source(&dest, expected_target)?;
    let source_side = read_companion(&companion_path(path)?)?;
    let target_side_path = companion_path(&dest)?;
    let target_side = read_companion(&target_side_path)?;
    for (side, identity) in [
        (&source_side, expected_source),
        (&target_side, expected_target),
    ] {
        if let Some(side) = side {
            let edit: OwnedSidecar = serde_json::from_slice(&side.bytes)?;
            ensure!(
                &edit.source_identity == identity,
                tr("the-edit-file-does-not-belong-to-this")
            );
        }
    }
    let meta = fs::symlink_metadata(path)?;
    let image = prepare_photo_copy(path, folder, &meta)?;
    // Comparing full images can take a long time on a share. Do it
    // before acquiring the policy lease and recheck identity at publication.
    ensure!(
        same_file_contents(path, &image),
        tr("the-source-photo-changed-during-copying")
    );
    let published_identity = crate::crop::source_identity(&image)?;
    let mut side_copy = if let Some(side) = &source_side {
        let bytes = companion_bytes_for(side, &published_identity)?;
        let mut tmp = tempfile::NamedTempFile::new_in(folder)?;
        tmp.write_all(&bytes)?;
        Some((
            finish_staged_copy(tmp, fs::metadata(&side.path)?.modified()?)?,
            bytes,
        ))
    } else {
        None
    };
    let backup = tempfile::Builder::new()
        .prefix(&format!(
            ".{}-move-backup-",
            crate::identity::PHOTO_FILE_NAMESPACE
        ))
        .tempdir_in(folder)?;
    let backup_image = backup.path().join("image");
    let backup_side = backup.path().join("sidecar");
    let tombstone = tempfile::Builder::new()
        .prefix(&format!(
            ".{}-move-source-",
            crate::identity::PHOTO_FILE_NAMESPACE
        ))
        .tempdir_in(path.parent().context(tr("the-source-folder-is-missing"))?)?;
    let source_image = tombstone.path().join("image");
    let source_side_path = companion_path(path)?;
    let source_side_backup = tombstone.path().join("sidecar");
    #[cfg(target_os = "macos")]
    let portable = macos_volume_needs_copy(path)? || macos_volume_needs_copy(folder)?;
    #[cfg(not(target_os = "macos"))]
    let portable = false;
    // Record the original names before either rename. Only the profile stores
    // full paths: a backup on a shared disk must not reveal another location.
    let mut recovery = if let Some(directory) = recovery_dir {
        use crate::move_recovery::{Journal, Signature, Versions};
        let capture = |companion: &Option<Companion>| {
            companion
                .as_ref()
                .map(|side| Signature::for_move(&side.path, portable))
                .transpose()
        };
        Some(Journal::create(
            directory,
            [path, &dest],
            [&source_side_path, &target_side_path],
            [tombstone.path(), backup.path()],
            Versions {
                original: Some(Signature::for_move(path, portable)?),
                destination: Some(Signature::for_move(&dest, portable)?),
                published: Some(Signature::for_move(&image, portable)?),
            },
            Versions {
                original: capture(&source_side)?,
                destination: capture(&target_side)?,
                published: side_copy
                    .as_ref()
                    .map(|(side, _)| Signature::for_move(side, portable))
                    .transpose()?,
            },
        )?)
    } else {
        None
    };
    let mut image_backed = false;
    let mut side_backed = false;
    let mut image_published = false;
    let mut side_published = None;
    let mut source_backed = false;
    let mut source_side_backed = false;
    let result = authorized_commit(policy, &[path, &dest], || {
        verify_move_source(path, expected_source)?;
        verify_move_source(&dest, expected_target)?;
        ensure!(
            source_side.as_ref().is_none_or(unchanged_companion),
            tr("the-source-edit-file-has-changed")
        );
        ensure!(
            target_side.as_ref().is_none_or(unchanged_companion),
            tr("the-destination-edit-file-has-changed")
        );
        if source_side.is_none() {
            ensure!(
                read_companion(&companion_path(path)?)?.is_none(),
                tr("a-source-edit-file-appeared-during-the-operation")
            );
        }
        if target_side.is_none() {
            ensure!(
                read_companion(&target_side_path)?.is_none(),
                tr("a-destination-edit-file-appeared-during-the-operation")
            );
        }
        relocate_for_move(&dest, &backup_image, portable)?;
        image_backed = true;
        verify_move_source(&backup_image, expected_target)?;
        if target_side.is_some() {
            relocate_for_move(&target_side_path, &backup_side, portable)?;
            side_backed = true;
            let backed = read_companion(&backup_side)?
                .context(tr("the-destination-edit-file-disappeared"))?;
            ensure!(
                target_side
                    .as_ref()
                    .is_some_and(|old| backed.stamp == old.stamp && backed.bytes == old.bytes),
                tr("the-destination-edit-file-has-changed")
            );
        } else {
            ensure!(
                read_companion(&target_side_path)?.is_none(),
                tr("a-destination-edit-file-appeared-during-the-operation")
            );
        }
        publish_move_copy(image, &dest, portable)?;
        image_published = true;
        if let Some((tmp, bytes)) = side_copy.take() {
            let stamp = crate::crop::source_identity(&tmp)?;
            publish_move_copy(tmp, &target_side_path, portable)?;
            side_published = Some((stamp, bytes));
        }
        relocate_for_move(path, &source_image, portable)?;
        source_backed = true;
        verify_move_source(&source_image, expected_source)?;
        verify_move_source(&dest, &published_identity)?;
        if let Some(side) = &source_side {
            relocate_for_move(&source_side_path, &source_side_backup, portable)?;
            source_side_backed = true;
            let backed = read_companion(&source_side_backup)?
                .context(tr("the-source-edit-file-disappeared"))?;
            ensure!(
                backed.stamp == side.stamp && backed.bytes == side.bytes,
                tr("the-source-edit-file-has-changed")
            );
        } else {
            ensure!(
                read_companion(&source_side_path)?.is_none(),
                tr("a-source-edit-file-appeared-during-the-operation")
            );
        }
        verify_move_source(&backup_image, expected_target)?;
        if let Some(side) = &target_side {
            let backed = read_companion(&backup_side)?
                .context(tr("the-destination-edit-file-disappeared"))?;
            ensure!(
                backed.stamp == side.stamp && backed.bytes == side.bytes,
                tr("the-destination-edit-file-has-changed")
            );
        }
        if let Some(recovery) = &mut recovery {
            recovery.commit()?;
        }
        Ok(())
    });
    if let Err(error) = result {
        // Never overwrite a concurrent writer during recovery. Retain backups if
        // any recovery step cannot be completed.
        let mut restored = true;
        if source_side_backed {
            restored &= relocate_for_move(&source_side_backup, &source_side_path, portable).is_ok();
        }
        if source_backed {
            restored &= relocate_for_move(&source_image, path, portable).is_ok();
        }
        if let Some((stamp, bytes)) = side_published {
            restored &= read_companion(&target_side_path)
                .ok()
                .flatten()
                .is_some_and(|side| side.stamp == stamp && side.bytes == bytes)
                && fs::remove_file(&target_side_path).is_ok();
        }
        if image_published {
            restored &= crate::crop::source_identity(&dest).ok().as_ref()
                == Some(&published_identity)
                && same_file_contents(path, &dest)
                && fs::remove_file(&dest).is_ok();
        }
        if side_backed {
            restored &= relocate_for_move(&backup_side, &target_side_path, portable).is_ok();
        }
        if image_backed {
            restored &= relocate_for_move(&backup_image, &dest, portable).is_ok();
        }
        if !restored {
            if let Some(recovery) = recovery {
                recovery.keep();
            }
            let retained = backup.keep();
            let retained_source = tombstone.keep();
            anyhow::bail!(trf(
                "backups-remain-in-and",
                &[
                    ("error", format!("{:#}", error)),
                    ("a", (retained.display()).to_string()),
                    ("b", (retained_source.display()).to_string())
                ]
            ));
        }
        return Err(error);
    }
    Ok((
        dest,
        published_identity,
        MoveReplacement {
            target_backup: backup,
            source_backup: tombstone,
            recovery,
            portable,
        },
    ))
}

/// Suggest the first available numbered name. The actual move still uses an
/// atomic no-replace operation, because another process can take this name.
pub fn first_available_move_name(path: &Path, folder: &Path) -> Result<String> {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .context(tr("invalid-name"))?;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .context(tr("the-file-extension-is-missing"))?;
    for number in 1..=u32::MAX {
        let name = format!("{stem}({number}).{ext}");
        let candidate = renamed_path(
            &folder.join(path.file_name().context(tr("the-name-is-missing"))?),
            &name,
        )?;
        let sidecar = companion_path(&candidate)?;
        let available = |p: &Path| -> Result<bool> {
            match fs::symlink_metadata(p) {
                Ok(_) => Ok(false),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(true),
                Err(e) => Err(e.into()),
            }
        };
        if available(&candidate)? && available(&sidecar)? {
            return Ok(name);
        }
    }
    anyhow::bail!(tr("could-not-find-an-available-name"))
}

fn verify_move_source(path: &Path, expected: &crate::crop::SourceIdentity) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        meta.is_file()
            && !meta.file_type().is_symlink()
            && crate::crop::SourceIdentity::from_metadata(&meta) == *expected,
        tr("the-source-photo-changed-the-operation-was-cancelled")
    );
    Ok(())
}
pub(crate) fn move_photo_checked(
    path: &Path,
    folder: &Path,
    name: Option<&str>,
    policy: &SharedPolicy,
    expected: Option<&crate::crop::SourceIdentity>,
) -> Result<(PathBuf, crate::crop::SourceIdentity)> {
    let dest = folder.join(path.file_name().context(tr("the-name-is-missing"))?);
    let dest = if let Some(name) = name {
        renamed_path(&dest, name)?
    } else {
        dest
    };
    move_photo_to_checked(path, folder, dest, policy, expected)
}

fn move_photo_to_checked(
    path: &Path,
    folder: &Path,
    dest: PathBuf,
    policy: &SharedPolicy,
    expected: Option<&crate::crop::SourceIdentity>,
) -> Result<(PathBuf, crate::crop::SourceIdentity)> {
    authorize(policy, &[path, &dest])?;
    ensure!(folder.is_dir(), tr("the-destination-folder-does-not-exist"));
    if let Some(expected) = expected {
        verify_move_source(path, expected)?;
    }
    if dest == path || (dest.exists() && fs::canonicalize(path)? == fs::canonicalize(&dest)?) {
        let identity = crate::crop::SourceIdentity::from_metadata(&fs::symlink_metadata(path)?);
        return Ok((dest, identity));
    }
    ensure!(!dest.exists(), tr("the-destination-file-already-exists-2"));
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        meta.is_file() && !meta.file_type().is_symlink(),
        tr("cannot-move-a-link-or-folder")
    );
    // Try the constant-time same-volume operation first. It never copies data.
    let fast = with_companion_authorized(path, &dest, policy, |_| {
        if let Some(expected) = expected {
            verify_move_source(path, expected)?;
        }
        rename_no_replace(path, &dest).map_err(Into::into)
    });
    match fast {
        Ok(()) => return Ok((dest, crate::crop::SourceIdentity::from_metadata(&meta))),
        Err(error)
            if error.downcast_ref::<std::io::Error>().is_some_and(|error| {
                #[cfg(target_os = "macos")]
                if macos_volume_rejects_exclusive_rename(error) {
                    return true;
                }
                error.raw_os_error() == Some(if cfg!(windows) { 17 } else { 18 })
            }) => {}
        Err(error) => return Err(error),
    }
    // A lock or collision aborts before creating a potentially large staging copy.
    authorize(policy, &[path, &dest])?;
    ensure!(!dest.exists(), tr("the-destination-file-already-exists-2"));
    let identity = move_photo_copy(path, &dest, folder, &meta, policy, || {})?;
    Ok((dest, identity))
}
fn prepare_photo_copy(
    source: &Path,
    folder: &Path,
    metadata: &fs::Metadata,
) -> Result<tempfile::TempPath> {
    let mut copy = tempfile::NamedTempFile::new_in(folder)?;
    std::io::copy(&mut fs::File::open(source)?, &mut copy)?;
    finish_staged_copy(copy, metadata.modified()?)
}

fn finish_staged_copy(
    copy: tempfile::NamedTempFile,
    modified: std::time::SystemTime,
) -> Result<tempfile::TempPath> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

        // Some SMB clients update mtime on the last write-handle close.
        // Reopen only the verified regular file, after every handle has closed.
        let original = copy.as_file().metadata()?;
        let path = copy.into_temp_path();
        let file = fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&path)?;
        let current = file.metadata()?;
        let same_identity =
            current.is_file() && (current.dev(), current.ino()) == (original.dev(), original.ino());
        #[cfg(test)]
        if !same_identity {
            eprintln!(
                "staged copy identity before handle close: {original:?}; reopened: {current:?}"
            );
        }
        ensure!(
            same_identity,
            tr("the-source-changed-the-original-file-was-kept")
        );
        file.set_times(fs::FileTimes::new().set_modified(modified))?;
        #[cfg(target_os = "macos")]
        sync_photo_copy(&file)?;
        #[cfg(target_os = "linux")]
        file.sync_all()?;
        drop(file);
        Ok(path)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        copy.as_file()
            .set_times(fs::FileTimes::new().set_modified(modified))?;
        copy.as_file().sync_all()?;
        Ok(copy.into_temp_path())
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn macos_volume_needs_copy(path: &Path) -> std::io::Result<bool> {
    use std::{ffi::CString, mem::MaybeUninit, os::unix::ffi::OsStrExt};

    let path = CString::new(path.as_os_str().as_bytes())?;
    let mut info = MaybeUninit::<libc::statfs>::uninit();
    // statfs only writes to the aligned storage supplied here.
    if unsafe { libc::statfs(path.as_ptr(), info.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let info = unsafe { info.assume_init() };
    let kind: Vec<u8> = info
        .f_fstypename
        .into_iter()
        .take_while(|&byte| byte != 0)
        .map(|byte| byte as u8)
        .collect();
    Ok(matches!(
        kind.as_slice(),
        // Some SMB servers reject exclusive rename and hard links.
        b"msdos" | b"exfat" | b"msdos_fskit" | b"exfat_fskit" | b"smbfs"
    ))
}

fn publish_move_copy(
    staged: tempfile::TempPath,
    destination: &Path,
    portable: bool,
) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    if !portable {
        // This path must preserve the staged file identity used by the move receipt.
        let mut staged = staged;
        rename_no_replace(&staged, destination)?;
        staged.disable_cleanup(true);
        return Ok(());
    }
    if portable {
        persist_staged_file(staged, destination)
    } else {
        staged
            .persist_noclobber(destination)
            .map_err(|error| error.error)
    }
}

pub(crate) fn relocate_for_move(from: &Path, to: &Path, portable: bool) -> std::io::Result<()> {
    #[cfg(not(target_os = "macos"))]
    let _ = portable;
    match rename_no_replace(from, to) {
        Ok(()) => Ok(()),
        #[cfg(target_os = "macos")]
        Err(error) if portable && macos_volume_rejects_exclusive_rename(&error) => {
            use std::{io, os::unix::fs::MetadataExt};
            let before = fs::symlink_metadata(from)?;
            copy_staged_file_exclusively(from, to)?;
            if !same_file_contents(from, to) {
                return Err(io::Error::other("the source and backup no longer match"));
            }
            let after = fs::symlink_metadata(from)?;
            if !after.is_file()
                || (after.dev(), after.ino(), after.len())
                    != (before.dev(), before.ino(), before.len())
                || after.modified()? != before.modified()?
            {
                return Err(io::Error::other(
                    "the source changed while making its backup",
                ));
            }
            // Keep both copies on an uncertain result. Nothing may remove an
            // original until the completed copy exists under the new name.
            fs::remove_file(from)
        }
        Err(error) => Err(error),
    }
}

pub(crate) fn persist_staged_file(
    staged: tempfile::TempPath,
    destination: &Path,
) -> std::io::Result<()> {
    match staged.persist_noclobber(destination) {
        Ok(()) => Ok(()),
        #[cfg(target_os = "macos")]
        Err(error) if macos_volume_rejects_exclusive_rename(&error.error) => {
            copy_staged_file_exclusively(&error.path, destination)
        }
        Err(error) => Err(error.error),
    }
}

#[cfg(target_os = "macos")]
fn macos_volume_rejects_exclusive_rename(error: &std::io::Error) -> bool {
    matches!(error.raw_os_error(), Some(libc::ENOTSUP | libc::EOPNOTSUPP))
}

#[cfg(target_os = "macos")]
fn copy_staged_file_exclusively(staged: &Path, destination: &Path) -> std::io::Result<()> {
    use std::{
        io,
        os::unix::fs::{MetadataExt, OpenOptionsExt},
    };

    // exFAT and some SMB servers lack exclusive rename and hard links. Reserve the destination
    // with O_EXCL and keep the original until the finished copy is verified.
    let mut source = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(staged)?;
    let source_metadata = source.metadata()?;
    if !source_metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "staged path is not a file",
        ));
    }
    let modified = source_metadata.modified()?;
    let mut target = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(destination)?;
    let mut created = target.metadata()?;
    let our_target = |metadata: &fs::Metadata, created: &fs::Metadata| {
        metadata.is_file() && (metadata.dev(), metadata.ino()) == (created.dev(), created.ino())
    };
    let result = (|| {
        if io::copy(&mut source, &mut target)? != source_metadata.len() {
            return Err(io::Error::other("staged file length changed"));
        }
        // exFAT can assign a different inode when the first write allocates
        // storage. Record the identity through the original exclusive handle.
        created = target.metadata()?;
        // SMB may update mtime when the data-writing handle closes. Set it
        // through a separate handle and verify the actual published entry.
        drop(target);
        let target = fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(destination)?;
        if !our_target(&target.metadata()?, &created) {
            return Err(io::Error::other("the published copy was replaced"));
        }
        target.set_times(fs::FileTimes::new().set_modified(modified))?;
        sync_photo_copy(&target)?;
        drop(target);
        let current = fs::symlink_metadata(destination)?;
        if !our_target(&current, &created)
            || current.len() != source_metadata.len()
            || current.modified()? != modified
        {
            return Err(io::Error::other(
                "the published copy changed during the operation",
            ));
        }
        Ok(())
    })();
    if result.is_err()
        && fs::symlink_metadata(destination).is_ok_and(|meta| our_target(&meta, &created))
    {
        let _ = fs::remove_file(destination);
    }
    result
}

#[cfg(target_os = "macos")]
pub(crate) fn sync_photo_copy(file: &fs::File) -> std::io::Result<()> {
    use std::{io, os::fd::AsRawFd};

    match file.sync_all() {
        Ok(()) => return Ok(()),
        Err(error) if macos_volume_rejects_exclusive_rename(&error) => {}
        Err(error) => return Err(error),
    }
    // Some volumes lack F_FULLFSYNC. Retain the filesystem flush and
    // propagate any other write failure.
    loop {
        // The descriptor is borrowed from the file throughout the flush.
        if unsafe { libc::fsync(file.as_raw_fd()) } == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

fn move_photo_copy(
    path: &Path,
    dest: &Path,
    folder: &Path,
    meta: &fs::Metadata,
    policy: &SharedPolicy,
    before_commit: impl FnOnce(),
) -> Result<crate::crop::SourceIdentity> {
    let tmp = prepare_photo_copy(path, folder, meta)?;
    let staged = crate::crop::source_identity(&tmp)?;
    with_companion_prepared(
        path,
        dest,
        policy,
        Some(&staged),
        || {
            let current = fs::metadata(path)?;
            let same_metadata =
                current.len() == meta.len() && current.modified()? == meta.modified()?;
            #[cfg(test)]
            if !same_metadata {
                eprintln!("move source before staging: {meta:?}; after staging: {current:?}");
            }
            ensure!(
                same_metadata,
                tr("the-source-changed-the-original-file-was-kept")
            );
            before_commit();
            Ok(())
        },
        |_| {
            let expected = crate::crop::SourceIdentity::from_metadata(meta);
            verify_move_source(path, &expected)?;
            persist_staged_file(tmp, dest)?;
            // Publication may copy the whole file again on SMB. If the
            // source changed meanwhile, keep both files and report the error.
            verify_move_source(path, &expected)
                .context(tr("the-copy-was-saved-but-the-original-could"))?;
            fs::remove_file(path).context(tr("the-copy-was-saved-but-the-original-could"))?;
            Ok(())
        },
    )?;
    Ok(staged)
}
fn unrestricted() -> SharedPolicy {
    Arc::new(RwLock::new(crate::privacy::PrivacySnapshot {
        canonical_locations: Default::default(),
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
    Ok(sidecar_metadata(path)?.0)
}
pub(crate) fn sidecar_metadata(source: &Path) -> Result<(PathBuf, std::io::Result<fs::Metadata>)> {
    let current = path_with_suffix(
        source,
        &format!(".{}.json", crate::identity::PHOTO_FILE_NAMESPACE),
    )?;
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
pub(crate) fn path_with_suffix(path: &Path, suffix: &str) -> Result<PathBuf> {
    let mut name = path
        .file_name()
        .context(tr("the-source-has-no-name"))?
        .to_os_string();
    name.push(suffix);
    Ok(path.with_file_name(name))
}
#[derive(serde::Deserialize, serde::Serialize)]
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
        tr("the-edit-file-is-too-large-or-is")
    );
    let stamp = crate::crop::SourceIdentity::from_metadata(&meta);
    ensure!(
        stamp.modified_ns.is_some(),
        tr("could-not-verify-the-edit-file")
    );
    let mut file = fs::File::open(path)?;
    ensure!(
        crate::crop::SourceIdentity::from_metadata(&file.metadata()?) == stamp,
        tr("the-edit-file-has-changed")
    );
    let mut bytes = Vec::new();
    (&mut file).take(64 * 1024 + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= 64 * 1024
            && crate::crop::SourceIdentity::from_metadata(&file.metadata()?) == stamp,
        tr("the-edit-file-has-changed")
    );
    let now = fs::symlink_metadata(path)?;
    ensure!(
        now.is_file()
            && !now.file_type().is_symlink()
            && crate::crop::SourceIdentity::from_metadata(&now) == stamp,
        tr("the-edit-file-has-changed")
    );
    let json: serde_json::Value =
        serde_json::from_slice(&bytes).context(tr("the-edit-file-is-invalid"))?;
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
        tr("the-edit-file-contains-unknown-fields")
    );
    let edit: OwnedSidecar =
        serde_json::from_value(json).context(tr("the-edit-file-is-invalid"))?;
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
        tr("the-edit-file-is-invalid-or-belongs-to")
    );
    Ok(Some(Companion {
        path: path.to_owned(),
        bytes,
        stamp,
    }))
}
fn companion_bytes_for(
    side: &Companion,
    identity: &crate::crop::SourceIdentity,
) -> Result<Vec<u8>> {
    let mut edit: OwnedSidecar = serde_json::from_slice(&side.bytes)?;
    if edit.source_identity == *identity {
        return Ok(side.bytes.clone());
    }
    ensure!(
        edit.source_identity.len == identity.len && identity.modified_ns.is_some(),
        tr("could-not-verify-the-edit-file")
    );
    // The target may round modification times, even for an exact byte copy.
    // Bind only the copied edit to the target's observed file identity.
    edit.source_identity = identity.clone();
    Ok(serde_json::to_vec(&edit)?)
}

fn unchanged_companion(c: &Companion) -> bool {
    read_companion(&c.path)
        .ok()
        .flatten()
        .is_some_and(|now| now.stamp == c.stamp && now.bytes == c.bytes)
}
fn same_file_contents(a: &Path, b: &Path) -> bool {
    compare_file_contents(a, b).is_ok_and(|identical| identical)
}

pub(crate) fn compare_file_contents(a: &Path, b: &Path) -> Result<bool, std::io::Error> {
    use std::io::Read;
    for path in [a, b] {
        if !fs::symlink_metadata(path)?.is_file() {
            return Err(std::io::Error::other(tr(
                "the-path-does-not-point-to-a-regular",
            )));
        }
    }
    let mut a = fs::File::open(a)?;
    let mut b = fs::File::open(b)?;
    let am = a.metadata()?;
    let bm = b.metadata()?;
    if !am.is_file() || !bm.is_file() {
        return Err(std::io::Error::other(tr(
            "the-path-does-not-point-to-a-regular",
        )));
    }
    if am.len() != bm.len() {
        return Ok(false);
    }
    let mut x = [0; 65536];
    let mut y = [0; 65536];
    let mut remaining = am.len();
    while remaining > 0 {
        let n = remaining.min(x.len() as u64) as usize;
        a.read_exact(&mut x[..n])?;
        b.read_exact(&mut y[..n])?;
        if x[..n] != y[..n] {
            return Ok(false);
        }
        remaining -= n as u64;
    }
    Ok(a.read(&mut x[..1])? == 0 && b.read(&mut y[..1])? == 0)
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
    with_companion_prepared(source, dest, policy, None, || Ok(()), operation)
}
fn with_companion_prepared<F>(
    source: &Path,
    dest: &Path,
    policy: &SharedPolicy,
    copied_identity: Option<&crate::crop::SourceIdentity>,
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
        tr("the-destination-edit-file-already-exists-or-is")
    );
    let source_image = crate::crop::source_identity(source)?;
    let destination_image = copied_identity.unwrap_or(&source_image);
    let old = read_companion(&old_path)?;
    let new = if let Some(ref old) = old {
        let edit: OwnedSidecar = serde_json::from_slice(&old.bytes)?;
        ensure!(
            edit.source_identity == source_image,
            tr("the-edit-file-does-not-belong-to-this")
        );
        let mut tmp = tempfile::NamedTempFile::new_in(
            dest.parent()
                .context(tr("the-destination-folder-is-missing"))?,
        )?;
        let bytes = companion_bytes_for(old, destination_image)?;
        tmp.write_all(&bytes)?;
        let tmp = finish_staged_copy(tmp, fs::metadata(&old.path)?.modified()?)?;
        ensure!(
            unchanged_companion(old) && crate::crop::source_identity(source)? == source_image,
            tr("the-source-photo-or-edit-file-has-changed")
        );
        Some((tmp, bytes))
    } else {
        None
    };
    before_commit()?;
    let mut published = None;
    let result = authorized_commit(policy, &[source, dest], || {
        if let Some((tmp, bytes)) = new {
            let stamp = crate::crop::source_identity(&tmp)?;
            persist_staged_file(tmp, &new_path)?;
            published = Some((stamp, bytes));
        }
        operation(old.is_some())
    });
    let new = if published.is_some() {
        match read_companion(&new_path) {
            Ok(new) => new,
            Err(_) if result.is_ok() => {
                // The photo has already moved. Leave both edits for recovery
                // and report the successful photo operation to the catalog.
                #[cfg(feature = "gui")]
                crate::support_log::record(crate::support_log::Level::Warn, "Files", || {
                    "Moved image companion could not be verified".into()
                });
                None
            }
            Err(_) => return result,
        }
    } else {
        None
    };
    match result {
        Ok(()) => {
            // If an external process has changed either side, retain both copies.
            if let (Some(old), Some(new)) = (&old, &new)
                && published
                    .as_ref()
                    .is_some_and(|(stamp, bytes)| stamp == &new.stamp && bytes == &new.bytes)
                && unchanged_companion(old)
                && unchanged_companion(new)
                && authorized_commit(policy, &[source, dest], || {
                    fs::remove_file(&old.path)?;
                    Ok(())
                })
                .is_err()
            {
                #[cfg(feature = "gui")]
                crate::support_log::record(crate::support_log::Level::Warn, "Files", || {
                    "Source image companion could not be cleaned up".into()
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
                && crate::crop::source_identity(dest).ok().as_ref() == Some(destination_image);
            if !both_images_match
                && let Some(new) = &new
                && published
                    .as_ref()
                    .is_some_and(|(stamp, bytes)| stamp == &new.stamp && bytes == &new.bytes)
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
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn rename_no_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::{ffi::CString, io, os::unix::ffi::OsStrExt};

    let from_name = CString::new(from.as_os_str().as_bytes())?;
    let to_name = CString::new(to.as_os_str().as_bytes())?;
    // The paths are NUL-terminated and valid for the duration of the call.
    #[cfg(target_os = "linux")]
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from_name.as_ptr(),
            libc::AT_FDCWD,
            to_name.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    #[cfg(target_os = "macos")]
    let result =
        unsafe { libc::renamex_np(from_name.as_ptr(), to_name.as_ptr(), libc::RENAME_EXCL) };
    if result == 0 {
        return Ok(());
    }

    let error = io::Error::last_os_error();
    let unsupported = matches!(
        error.raw_os_error(),
        Some(libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP)
    );
    #[cfg(target_os = "macos")]
    let unsupported = unsupported || macos_volume_rejects_exclusive_rename(&error);
    if !unsupported {
        return Err(error);
    }

    // NFS on macOS reports ENOTSUP even when hard links work. An ordinary
    // rename could overwrite an existing destination.
    let linked = fs::hard_link(from, to);
    #[cfg(target_os = "macos")]
    let linked = linked.map_err(|link_error| {
        if macos_volume_rejects_exclusive_rename(&error)
            && (macos_volume_rejects_exclusive_rename(&link_error)
                || matches!(link_error.raw_os_error(), Some(libc::EPERM | libc::ENOSYS)))
        {
            // Preserve the capability error so callers on portable volumes
            // can use their existing checked copy fallback.
            error
        } else {
            link_error
        }
    });
    linked?;
    fs::remove_file(from)
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub fn rename_no_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::hard_link(from, to)?;
    fs::remove_file(from)
}

#[cfg(test)]
mod tests {
    #[test]
    fn recognizes_jfif_and_icon_as_builtin_aliases() {
        let dir = tempfile::tempdir().unwrap();
        for (extension, format) in [
            ("jfif", image::ImageFormat::Jpeg),
            ("icon", image::ImageFormat::Ico),
        ] {
            let path = dir.path().join(format!("photo.{extension}"));
            let fixture = if format == image::ImageFormat::Ico {
                image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
                    8,
                    8,
                    image::Rgba([40, 100, 160, 255]),
                ))
            } else {
                image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
                    8,
                    8,
                    image::Rgb([40, 100, 160]),
                ))
            };
            fixture.save_with_format(&path, format).unwrap();
            assert!(super::is_builtin_extension(extension));
            let reader = image::ImageReader::open(&path)
                .unwrap()
                .with_guessed_format()
                .unwrap();
            assert_eq!(reader.format(), Some(format));
            assert_eq!(reader.decode().unwrap().width(), 8);
        }
    }

    #[test]
    fn replace_checks_target_before_replacing() {
        let dir = tempfile::tempdir().unwrap();
        let source_dir = dir.path().join("source");
        let target_dir = dir.path().join("target");
        std::fs::create_dir_all(&source_dir).unwrap();
        std::fs::create_dir_all(&target_dir).unwrap();
        let source = source_dir.join("photo.png");
        let target = target_dir.join("photo.png");
        std::fs::write(&source, b"new photograph").unwrap();
        std::fs::write(&target, b"old photograph").unwrap();
        let source_id = crate::crop::source_identity(&source).unwrap();
        let stale_target_id = crate::crop::source_identity(&target).unwrap();
        std::fs::write(&target, b"changed photograph").unwrap();
        assert!(
            super::move_photo_replace_authorized_expected(
                &source,
                &target_dir,
                &super::unrestricted(),
                &source_id,
                &stale_target_id
            )
            .is_err()
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"changed photograph");
        assert!(source.exists());
        let target_id = crate::crop::source_identity(&target).unwrap();
        super::move_photo_replace_authorized_expected(
            &source,
            &target_dir,
            &super::unrestricted(),
            &source_id,
            &target_id,
        )
        .unwrap();
        assert!(!source.exists());
        assert_eq!(std::fs::read(&target).unwrap(), b"new photograph");
    }

    #[cfg(unix)]
    #[test]
    fn undo_move_restores_native_name_and_edit_without_overwriting() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("target");
        fs::create_dir(&folder).unwrap();
        let policy = unrestricted();
        for new_name in [None, Some("alternate.jpg")] {
            let original = temp.path().join("12:34.jpg");
            let edit = fixture(&original);
            assert!(renamed_path(&original, "12:34.jpg").is_err());
            let (destination, identity) =
                move_photo_checked(&original, &folder, new_name, &policy, None).unwrap();
            let mut receipt = MoveReceipt {
                original: original.clone(),
                destination,
                identity,
                replacement: None,
            };
            fs::write(&original, b"another photo").unwrap();
            assert!(receipt.undo(&policy).is_err());
            assert_eq!(fs::read(&original).unwrap(), b"another photo");
            fs::remove_file(&original).unwrap();
            receipt.undo(&policy).unwrap();
            assert_eq!(fs::read(&original).unwrap(), b"original photo bytes");
            assert_eq!(fs::read(companion_path(&original).unwrap()).unwrap(), edit);
            assert!(!receipt.destination.exists());
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn undo_move_restores_non_unicode_name() {
        use std::os::unix::ffi::OsStrExt;
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("target");
        fs::create_dir(&folder).unwrap();
        let policy = unrestricted();
        let original = temp
            .path()
            .join(std::ffi::OsStr::from_bytes(b"photo-\xff.jpg"));
        fs::write(&original, b"photo").unwrap();
        let (destination, identity) =
            move_photo_checked(&original, &folder, Some("new.jpg"), &policy, None).unwrap();
        let mut receipt = MoveReceipt {
            original: original.clone(),
            destination,
            identity,
            replacement: None,
        };
        receipt.undo(&policy).unwrap();
        assert_eq!(fs::read(&original).unwrap(), b"photo");
        assert!(!receipt.destination.exists());
    }

    #[test]
    fn undo_replacement_preserves_both_photos_and_never_replaces_a_new_source() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("target");
        fs::create_dir(&folder).unwrap();
        let original = temp.path().join("photo.png");
        let destination = folder.join("photo.png");
        fs::write(&original, b"moved content").unwrap();
        fs::write(&destination, b"previous destination").unwrap();
        let policy = unrestricted();
        let (moved, identity, replacement) = move_photo_replace_with_undo(
            &original,
            &folder,
            &policy,
            &crate::crop::source_identity(&original).unwrap(),
            &crate::crop::source_identity(&destination).unwrap(),
            Some(&temp.path().join("profile").join("moves")),
        )
        .unwrap();
        assert!(
            !replacement
                .target_backup
                .path()
                .join("recovery.json")
                .exists()
        );
        assert!(replacement.recovery.is_some());
        assert_eq!(
            fs::read_dir(temp.path().join("profile").join("moves"))
                .unwrap()
                .count(),
            1
        );
        let mut receipt = MoveReceipt {
            original: original.clone(),
            destination: moved,
            identity,
            replacement: Some(replacement),
        };
        fs::write(&original, b"new file").unwrap();
        assert!(receipt.undo(&policy).is_err());
        assert_eq!(fs::read(&original).unwrap(), b"new file");
        assert_eq!(fs::read(&destination).unwrap(), b"moved content");
        fs::remove_file(&original).unwrap();
        receipt.undo(&policy).unwrap();
        assert_eq!(fs::read(&original).unwrap(), b"moved content");
        assert_eq!(fs::read(&destination).unwrap(), b"previous destination");
    }

    #[test]
    fn replace_refuses_foreign_target_sidecar() {
        let dir = tempfile::tempdir().unwrap();
        let source_dir = dir.path().join("source");
        let target_dir = dir.path().join("target");
        std::fs::create_dir_all(&source_dir).unwrap();
        std::fs::create_dir_all(&target_dir).unwrap();
        let source = source_dir.join("photo.png");
        let target = target_dir.join("photo.png");
        std::fs::write(&source, b"new").unwrap();
        std::fs::write(&target, b"old").unwrap();
        let side = super::companion_path(&target).unwrap();
        std::fs::write(&side, b"foreign").unwrap();
        let source_id = crate::crop::source_identity(&source).unwrap();
        let target_id = crate::crop::source_identity(&target).unwrap();
        assert!(
            super::move_photo_replace_authorized_expected(
                &source,
                &target_dir,
                &super::unrestricted(),
                &source_id,
                &target_id
            )
            .is_err()
        );
        assert_eq!(std::fs::read(source).unwrap(), b"new");
        assert_eq!(std::fs::read(target).unwrap(), b"old");
        assert_eq!(std::fs::read(side).unwrap(), b"foreign");
    }
    use super::*;
    #[test]
    fn numbered_move_names_skip_files_and_sidecars_and_never_replace() {
        let root = tempfile::tempdir().unwrap();
        let source_folder = root.path().join("source");
        let destination_folder = root.path().join("destination");
        fs::create_dir(&source_folder).unwrap();
        fs::create_dir(&destination_folder).unwrap();
        let source = source_folder.join("more.jpg");
        fs::write(&source, b"source").unwrap();
        fs::write(destination_folder.join("more(1).jpg"), b"existing").unwrap();
        fs::write(
            destination_folder.join("more(2).jpg.atomviewer.json"),
            b"foreign",
        )
        .unwrap();
        assert_eq!(
            first_available_move_name(&source, &destination_folder).unwrap(),
            "more(3).jpg"
        );
        let identity = crate::crop::source_identity(&source).unwrap();
        assert!(
            move_photo_named_authorized_expected(
                &source,
                &destination_folder,
                "more(1).jpg",
                &unrestricted(),
                &identity
            )
            .is_err()
        );
        assert_eq!(fs::read(&source).unwrap(), b"source");
        assert_eq!(
            fs::read(destination_folder.join("more(1).jpg")).unwrap(),
            b"existing"
        );
        let result = move_photo_named_authorized_expected(
            &source,
            &destination_folder,
            "more(3).jpg",
            &unrestricted(),
            &identity,
        )
        .unwrap();
        assert_eq!(fs::read(result).unwrap(), b"source");
    }

    #[test]
    fn suggested_name_taken_after_preview_is_not_overwritten() {
        let root = tempfile::tempdir().unwrap();
        let destination = root.path().join("destination");
        fs::create_dir(&destination).unwrap();
        let source = root.path().join("more.jpg");
        fs::write(&source, b"source").unwrap();
        let name = first_available_move_name(&source, &destination).unwrap();
        assert_eq!(name, "more(1).jpg");
        let identity = crate::crop::source_identity(&source).unwrap();
        fs::write(destination.join(&name), b"created meanwhile").unwrap();
        assert!(
            move_photo_named_authorized_expected(
                &source,
                &destination,
                &name,
                &unrestricted(),
                &identity
            )
            .is_err()
        );
        assert_eq!(fs::read(&source).unwrap(), b"source");
        assert_eq!(
            fs::read(destination.join(&name)).unwrap(),
            b"created meanwhile"
        );
        assert!(
            move_photo_named_authorized_expected(
                &source,
                &destination,
                "../outside.jpg",
                &unrestricted(),
                &identity
            )
            .is_err()
        );
        assert_eq!(fs::read(source).unwrap(), b"source");
    }

    #[test]
    fn lock_before_commit_preserves_image_and_sidecar() {
        use std::sync::{Arc, Barrier};
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.png");
        let bytes = fixture(&src);
        let dest = d.path().join("b.png");
        let policy = Arc::new(RwLock::new(crate::privacy::PrivacySnapshot {
            canonical_locations: Default::default(),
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
                None,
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
            canonical_locations: Default::default(),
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

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    #[ignore = "requires a disposable mounted volume"]
    fn mounted_volume_move_and_undo_preserve_both_photos() {
        use std::os::unix::fs::MetadataExt;

        let mount = PathBuf::from(std::env::var_os("ATOMIMAGEVIEWER_TEST_MOVE_VOLUME").unwrap());
        assert_ne!(
            mount.metadata().unwrap().dev(),
            mount.parent().unwrap().metadata().unwrap().dev()
        );
        let network = tempfile::tempdir_in(&mount).unwrap();
        let local = tempfile::tempdir().unwrap();
        if std::env::var_os("ATOMIMAGEVIEWER_TEST_NETWORK_VOLUME").is_some() {
            let mount = mount.canonicalize().unwrap();
            let alias = local.path().canonicalize().unwrap().join("network alias");
            std::os::unix::fs::symlink(&mount, &alias).unwrap();
            let mut mounts = crate::network_mounts::Mounts::read();
            assert!(mounts.is_network(&mount));
            assert!(mounts.is_network(&alias.join("unopened photo.jpg")));
        }
        let folder = network.path().join("another album");
        fs::create_dir(&folder).unwrap();
        let policy = unrestricted();
        let modified = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
        let set_modified = |path: &Path, time| {
            fs::OpenOptions::new()
                .write(true)
                .open(path)
                .unwrap()
                .set_times(fs::FileTimes::new().set_modified(time))
                .unwrap();
        };

        #[cfg(target_os = "macos")]
        {
            let from = network.path().join("source without replacement.jpg");
            fs::write(&from, b"photo for the mounted volume").unwrap();
            // The test represents an existing photo, after SMB has finished
            // updating timestamps from the writer that created the fixture.
            set_modified(&from, modified);
            let renamed =
                rename_photo(&from, "renamed image.jpg").expect("rename on the mounted volume");
            let (moved, identity) = move_photo_checked(&renamed, &folder, None, &policy, None)
                .expect("move to a free name on the mounted volume");
            assert!(!from.exists() && !renamed.exists());
            let mut receipt = MoveReceipt {
                original: renamed.clone(),
                destination: moved.clone(),
                identity,
                replacement: None,
            };
            receipt
                .undo(&policy)
                .expect("undo move on the mounted volume");
            assert!(!moved.exists());
            assert_eq!(fs::read(&renamed).unwrap(), b"photo for the mounted volume");

            let staged = tempfile::NamedTempFile::new_in(network.path()).unwrap();
            fs::write(staged.path(), b"should not overwrite").unwrap();
            let error = persist_staged_file(staged.into_temp_path(), &renamed).unwrap_err();
            assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
            assert_eq!(fs::read(&renamed).unwrap(), b"photo for the mounted volume");
            eprintln!(
                "Verified mounted volume rename, move to a free name, Undo, and no-clobber publication"
            );
        }

        for source in [network.path(), local.path()] {
            let original = source.join("žlutá fotka.png");
            let destination = folder.join(original.file_name().unwrap());
            fs::write(&original, b"source photo bytes").unwrap();
            fs::write(&destination, b"destination photo bytes").unwrap();
            let source_modified = if source == local.path() {
                modified + std::time::Duration::from_nanos(123_456_789)
            } else {
                modified
            };
            set_modified(&original, source_modified);
            set_modified(&destination, modified);

            let source_identity = crate::crop::source_identity(&original).unwrap();
            let target_identity = crate::crop::source_identity(&destination).unwrap();
            let with_edit = |image: &Path, identity: &crate::crop::SourceIdentity, x| {
                let edit_path = companion_path(image).unwrap();
                let edit = serde_json::json!({
                    "app": "ATomImageViewer", "version": 1, "source_identity": identity,
                    "original": [20, 10], "orientation": 1,
                    "crop": {"x": x, "y": 1, "width": 8, "height": 6}
                });
                let bytes = serde_json::to_vec(&edit).unwrap();
                fs::write(&edit_path, &bytes).unwrap();
                fs::OpenOptions::new()
                    .write(true)
                    .open(edit_path)
                    .unwrap()
                    .set_times(fs::FileTimes::new().set_modified(modified))
                    .unwrap();
                bytes
            };
            let source_edit = with_edit(&original, &source_identity, 2);
            let target_edit = with_edit(&destination, &target_identity, 4);
            let read_edit = |image: &Path| fs::read(companion_path(image).unwrap()).unwrap();
            let assert_edit_matches_photo = |photo: &Path| {
                let edit: OwnedSidecar = serde_json::from_slice(&read_edit(photo)).unwrap();
                assert_eq!(
                    edit.source_identity,
                    crate::crop::source_identity(photo).unwrap()
                );
                assert_eq!(
                    (edit.crop.x, edit.crop.y, edit.crop.width, edit.crop.height),
                    (2, 1, 8, 6)
                );
            };
            assert!(
                move_photo_checked(&original, &folder, None, &policy, Some(&source_identity))
                    .is_err()
            );
            assert_eq!(fs::read(&original).unwrap(), b"source photo bytes");
            assert_eq!(fs::read(&destination).unwrap(), b"destination photo bytes");

            let (moved, identity, replacement) = move_photo_replace_with_undo(
                &original,
                &folder,
                &policy,
                &source_identity,
                &target_identity,
                Some(&local.path().join("recovery")),
            )
            .unwrap();
            assert_eq!(moved, destination);
            if source == local.path()
                && std::env::var_os("ATOMIMAGEVIEWER_TEST_EXPECT_MTIME_ROUNDING").is_some()
            {
                assert_ne!(source_identity.modified_ns, identity.modified_ns);
            }
            assert!(!original.exists());
            assert_eq!(fs::read(&moved).unwrap(), b"source photo bytes");
            assert!(!companion_path(&original).unwrap().exists());
            assert_edit_matches_photo(&moved);
            let mut receipt = MoveReceipt {
                original: original.clone(),
                destination: moved,
                identity,
                replacement: Some(replacement),
            };
            receipt.undo(&policy).unwrap();
            assert_eq!(read_edit(&original), source_edit);
            assert_eq!(read_edit(&destination), target_edit);
            assert_eq!(fs::read(&original).unwrap(), b"source photo bytes");
            assert_eq!(fs::read(&destination).unwrap(), b"destination photo bytes");

            let name = first_available_move_name(&original, &folder).unwrap();
            let (moved, identity) = move_photo_checked(
                &original,
                &folder,
                Some(&name),
                &policy,
                Some(&source_identity),
            )
            .unwrap();
            assert!(!original.exists());
            assert_eq!(fs::read(&moved).unwrap(), b"source photo bytes");
            assert!(!companion_path(&original).unwrap().exists());
            assert_edit_matches_photo(&moved);
            let mut receipt = MoveReceipt {
                original: original.clone(),
                destination: moved.clone(),
                identity,
                replacement: None,
            };
            receipt.undo(&policy).unwrap();
            assert_edit_matches_photo(&original);
            assert_eq!(read_edit(&destination), target_edit);
            assert_eq!(fs::read(&original).unwrap(), b"source photo bytes");
            assert!(!moved.exists());
            assert_eq!(fs::read(&destination).unwrap(), b"destination photo bytes");
        }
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

#[cfg(all(
    test,
    feature = "gui",
    any(windows, target_os = "linux", target_os = "macos")
))]
#[test]
fn discovery_keeps_formats_from_uninstalled_optional_codecs() {
    for plugin in crate::codec_plugins::PLUGINS {
        for extension in plugin.extensions {
            assert!(is_image(Path::new(&format!(
                "sample.{}",
                extension.to_ascii_uppercase()
            ))));
        }
    }
    assert!(!is_image(Path::new("not-a-photo.atomviewer")));
}
