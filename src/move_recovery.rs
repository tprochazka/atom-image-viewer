//! Conservative rollback of interrupted move replacements. Never overwrite an
//! occupied name and never remove a photograph as part of startup recovery.
use crate::crop::SourceIdentity;
use crate::localization::text as tr;
#[cfg(feature = "gui")]
use crate::{identity::PHOTO_FILE_NAMESPACE, privacy::PrivacySnapshot};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
#[cfg(feature = "gui")]
use std::{
    io::{self, Read},
    sync::RwLock,
};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Signature {
    stamp: SourceIdentity,
    id: Option<(u64, u64)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    content: Option<[u8; 32]>,
}

impl Signature {
    pub(crate) fn from_file(file: &fs::File) -> Result<Self> {
        let metadata = file.metadata()?;
        ensure!(metadata.is_file(), tr("the-photo-backup-is-not-a-file"));
        let stamp = SourceIdentity::from_metadata(&metadata);
        ensure!(
            stamp.modified_ns.is_some(),
            tr("could-not-verify-the-photo-backup")
        );
        #[cfg(all(windows, feature = "gui"))]
        let id = crate::deletion::stable_file_id(file, &metadata);
        #[cfg(unix)]
        let id = {
            use std::os::unix::fs::MetadataExt;
            Some((metadata.dev(), metadata.ino()))
        };
        #[cfg(not(any(unix, all(windows, feature = "gui"))))]
        let id = None;
        Ok(Self {
            stamp,
            id,
            content: None,
        })
    }

    pub(crate) fn read(path: &Path) -> Result<Self> {
        Self::from_file(&fs::File::open(path)?)
    }

    pub(crate) fn for_move(path: &Path, portable: bool) -> Result<Self> {
        if !portable {
            return Self::read(path);
        }
        use blake2::{Blake2s256, Digest};
        use std::io::Read;
        // A copy to a newly created name gets a new inode on these volumes.
        // Match the exact bytes and timestamp when recovering a copy-based move.
        let mut file = fs::File::open(path)?;
        let before = Self::from_file(&file)?;
        let mut digest = Blake2s256::new();
        let mut buffer = [0; 64 * 1024];
        let mut read = 0;
        loop {
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            read += count as u64;
            ensure!(read <= before.stamp.len, tr("the-backup-has-changed"));
            digest.update(&buffer[..count]);
        }
        ensure!(
            read == before.stamp.len && Self::from_file(&file)? == before,
            tr("the-backup-has-changed")
        );
        Ok(Self {
            stamp: before.stamp,
            id: None,
            content: Some(digest.finalize().into()),
        })
    }

    fn is_portable(&self) -> bool {
        self.content.is_some()
    }
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Versions {
    pub original: Option<Signature>,
    pub destination: Option<Signature>,
    pub published: Option<Signature>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Entry {
    version: u8,
    original: PathBuf,
    destination: PathBuf,
    original_sidecar: PathBuf,
    destination_sidecar: PathBuf,
    source_backup: PathBuf,
    target_backup: PathBuf,
    image: Versions,
    sidecar: Versions,
}

pub(crate) struct Journal {
    file: fs::File,
    path: tempfile::TempPath,
}

impl Journal {
    pub(crate) fn create(
        directory: &Path,
        originals: [&Path; 2],
        sidecars: [&Path; 2],
        backups: [&Path; 2],
        image: Versions,
        sidecar: Versions,
    ) -> Result<Self> {
        fs::create_dir_all(directory)?;
        let mut file = tempfile::Builder::new()
            .prefix("move-")
            .suffix(".json")
            .tempfile_in(directory)?;
        file.as_file().lock()?;
        serde_json::to_writer(
            &mut file,
            &Entry {
                version: 2,
                original: originals[0].to_path_buf(),
                destination: originals[1].to_path_buf(),
                original_sidecar: sidecars[0].to_path_buf(),
                destination_sidecar: sidecars[1].to_path_buf(),
                source_backup: backups[0].to_path_buf(),
                target_backup: backups[1].to_path_buf(),
                image,
                sidecar,
            },
        )?;
        file.write_all(b"\n")?;
        file.as_file().sync_all()?;
        let (file, path) = file.into_parts();
        Ok(Self { file, path })
    }

    pub(crate) fn commit(&mut self) -> Result<()> {
        self.mark(b"committed\n")
    }

    pub(crate) fn begin_undo(&mut self) -> Result<()> {
        self.mark(b"rollback\n")
    }

    fn mark(&mut self, line: &[u8]) -> Result<()> {
        self.file.write_all(line)?;
        self.file.sync_all()?;
        Ok(())
    }

    pub(crate) fn keep(self) {
        let _ = self.path.keep();
        // On Unix a cloned or briefly inherited descriptor can keep a flock
        // alive after this handle closes. Release the completed journal explicitly.
        let _ = self.file.unlock();
    }
}

#[derive(Default)]
#[cfg(feature = "gui")]
pub(crate) struct Outcome {
    pub restored: usize,
    pub retained: usize,
    pub restored_paths: Vec<PathBuf>,
}

#[cfg(feature = "gui")]
enum Recovered {
    Ignored,
    Retained,
    Restored([PathBuf; 2]),
}

#[cfg(feature = "gui")]
pub(crate) fn recover(directory: &Path, policy: &RwLock<PrivacySnapshot>) -> io::Result<Outcome> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Outcome::default()),
        Err(error) => return Err(error),
    };
    let mut outcome = Outcome::default();
    for file in entries {
        let Ok(file) = file else {
            outcome.retained += 1;
            continue;
        };
        let path = file.path();
        if !path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("move-") && name.ends_with(".json"))
        {
            continue;
        }
        match file.file_type() {
            Ok(kind) if kind.is_file() => {}
            Ok(_) => continue,
            Err(_) => {
                outcome.retained += 1;
                continue;
            }
        }
        match recover_one(&path, policy) {
            Ok(Recovered::Restored(paths)) => {
                outcome.restored += 1;
                outcome.restored_paths.extend(paths);
            }
            Ok(Recovered::Retained) | Err(_) => outcome.retained += 1,
            Ok(Recovered::Ignored) => {}
        }
    }
    Ok(outcome)
}

#[cfg(feature = "gui")]
fn recover_one(path: &Path, policy: &RwLock<PrivacySnapshot>) -> Result<Recovered> {
    reject_reparse(path)?;
    let file = fs::OpenOptions::new().read(true).write(true).open(path)?;
    recover_open_file(file, policy)
}

#[cfg(feature = "gui")]
fn recover_open_file(mut file: fs::File, policy: &RwLock<PrivacySnapshot>) -> Result<Recovered> {
    match file.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => return Ok(Recovered::Ignored),
        Err(error) => return Err(error.into()),
    }
    let result = recover_locked_file(&mut file, policy);
    // A briefly inherited Unix descriptor can outlive this handle. Release
    // the lock on every exit so the next viewer can retry retained journals.
    let _ = file.unlock();
    result
}

#[cfg(feature = "gui")]
fn recover_locked_file(file: &mut fs::File, policy: &RwLock<PrivacySnapshot>) -> Result<Recovered> {
    let mut bytes = Vec::new();
    (&mut *file).take(64 * 1024 + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= 64 * 1024, tr("the-move-record-is-too-long"));
    let mut lines = bytes.split(|b| *b == b'\n');
    let entry: Entry = serde_json::from_slice(lines.next().unwrap_or_default())?;
    ensure!(
        entry.version == 2,
        tr("the-old-move-record-needs-manual-review")
    );
    // A crash during the marker write leaves an unknown state. Retain that
    // journal and both copies instead of attempting to infer a user decision.
    ensure!(bytes.ends_with(b"\n"), tr("incomplete-move-record"));
    let mut rollback = true;
    for line in lines {
        match line {
            b"committed" => rollback = false,
            b"rollback" => rollback = true,
            b"restored" => return Ok(Recovered::Ignored),
            b"" => {}
            _ => anyhow::bail!(tr("invalid-move-record-state")),
        }
    }
    if !rollback {
        // The move completed. Keep its undo backups for manual inspection.
        return Ok(Recovered::Retained);
    }
    // A network rename can block while it owns the policy lease. Leave remote
    // journals intact rather than stop a window from applying a privacy change.
    if [&entry.original, &entry.destination]
        .iter()
        .any(|path| crate::library::network_path(path))
    {
        return Ok(Recovered::Retained);
    }
    entry.validate_paths()?;
    let recovery_paths = [
        entry.original.as_path(),
        &entry.destination,
        &entry.original_sidecar,
        &entry.destination_sidecar,
        &entry.source_backup,
        &entry.target_backup,
    ];
    let snapshot = policy
        .read()
        .map_err(|_| anyhow::anyhow!(tr("privacy-protection-is-unavailable")))?
        .clone();
    ensure!(
        recovery_paths.iter().all(|path| snapshot.allows(path)),
        tr("the-backups-are-in-a-locked-folder")
    );
    let moves = entry.rollback_plan()?;
    for (from, to, expected) in moves {
        restore_file(&from, &to, &expected, policy, &snapshot)?;
    }
    // A rollback never deletes a photo. A verified published copy displaced
    // by restoring the original destination stays in the private journal's
    // adjacent backup directory for manual cleanup if needed.
    file.write_all(b"restored\n")?;
    file.sync_all()?;
    let _ = fs::remove_dir(&entry.source_backup);
    let _ = fs::remove_dir(&entry.target_backup);
    Ok(Recovered::Restored([entry.original, entry.destination]))
}

#[cfg(feature = "gui")]
fn restore_file(
    from: &Path,
    to: &Path,
    expected: &Signature,
    policy: &RwLock<PrivacySnapshot>,
    snapshot: &PrivacySnapshot,
) -> Result<()> {
    reject_reparse(to)?;
    #[cfg(all(windows, feature = "gui"))]
    {
        reject_reparse(from)?;
        let file = crate::file_mutation_windows::open(from)?;
        ensure!(
            Signature::from_file(&file)? == *expected,
            tr("the-backup-has-changed")
        );
        let _guard = restore_guard(policy, snapshot)?;
        // Keep the verified source handle across the mutation, so a later
        // lookup of the old backup name cannot move a different image.
        crate::file_mutation_windows::rename_no_replace(file, to)
    }
    #[cfg(not(all(windows, feature = "gui")))]
    {
        ensure!(
            read_signature(from, expected.is_portable())?.as_ref() == Some(expected),
            tr("the-backup-has-changed")
        );
        let _guard = restore_guard(policy, snapshot)?;
        crate::files::relocate_for_move(from, to, expected.is_portable())?;
        Ok(())
    }
}

#[cfg(feature = "gui")]
fn restore_guard<'a>(
    policy: &'a RwLock<PrivacySnapshot>,
    snapshot: &PrivacySnapshot,
) -> Result<std::sync::RwLockReadGuard<'a, PrivacySnapshot>> {
    let guard = policy
        .read()
        .map_err(|_| anyhow::anyhow!(tr("privacy-protection-is-unavailable")))?;
    ensure!(
        crate::privacy::same_policy(snapshot, &guard),
        tr("privacy-settings-have-changed")
    );
    Ok(guard)
}

#[cfg(feature = "gui")]
type Step = (PathBuf, PathBuf, Signature);

#[cfg(feature = "gui")]
impl Entry {
    fn validate_paths(&self) -> Result<()> {
        ensure!(
            self.image.original.is_some()
                && self.image.destination.is_some()
                && self.image.published.is_some()
                && self.sidecar.original.is_some() == self.sidecar.published.is_some(),
            tr("the-move-record-does-not-list-the-expected")
        );
        ensure!(
            self.original != self.destination
                && self.original.file_name() == self.destination.file_name()
                && crate::files::is_image(&self.original)
                && crate::files::is_image(&self.destination),
            tr("invalid-filename-in-the-move-record")
        );
        for (photo, side, backup, role) in [
            (
                &self.original,
                &self.original_sidecar,
                &self.source_backup,
                "source",
            ),
            (
                &self.destination,
                &self.destination_sidecar,
                &self.target_backup,
                "backup",
            ),
        ] {
            let prefix = format!(".{PHOTO_FILE_NAMESPACE}-move-{role}-");
            ensure!(
                photo.is_absolute()
                    && photo.parent() == backup.parent()
                    && backup
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|name| {
                            name.strip_prefix(&prefix).is_some_and(|token| {
                                token.len() == 6 && token.bytes().all(|b| b.is_ascii_alphanumeric())
                            })
                        }),
                tr("the-record-points-outside-the-move-backup-folder")
            );
            let current =
                crate::files::path_with_suffix(photo, &format!(".{PHOTO_FILE_NAMESPACE}.json"))?;
            let legacy = crate::files::path_with_suffix(photo, ".atomimage.json")?;
            ensure!(
                side == &current || side == &legacy,
                tr("invalid-edit-filename-in-the-move-record")
            );
            let alternative = if side == &current { legacy } else { current };
            ensure!(
                fs::symlink_metadata(alternative)
                    .is_err_and(|error| error.kind() == io::ErrorKind::NotFound),
                tr("a-different-version-of-the-edit-file-exists")
            );
            for path in [photo, side, backup] {
                reject_reparse(path)?;
            }
        }
        Ok(())
    }

    fn rollback_plan(&self) -> Result<Vec<Step>> {
        let mut moves = Vec::new();
        for (name, original, destination, versions) in [
            ("image", &self.original, &self.destination, &self.image),
            (
                "sidecar",
                &self.original_sidecar,
                &self.destination_sidecar,
                &self.sidecar,
            ),
        ] {
            let source_backup = self.source_backup.join(name);
            let target_backup = self.target_backup.join(name);
            let displaced = self.target_backup.join(format!("moved-{name}"));
            let portable = self
                .image
                .original
                .as_ref()
                .is_some_and(Signature::is_portable);
            let source = read_signature(original, portable)?;
            let source_old = read_signature(&source_backup, portable)?;
            let target = read_signature(destination, portable)?;
            let target_old = read_signature(&target_backup, portable)?;
            let already_displaced = read_signature(&displaced, portable)?;
            for version in [
                &versions.original,
                &versions.destination,
                &versions.published,
            ]
            .into_iter()
            .flatten()
            {
                ensure!(
                    version.id.is_some() || version.is_portable(),
                    tr("the-volume-does-not-support-verifiable-backup-identity")
                );
            }
            let published = target.is_some() && target == versions.published;
            let existing_old_target = if published { None } else { target.as_ref() };
            ensure!(
                owned_location(&versions.original, source.as_ref(), source_old.as_ref())
                    && owned_location(
                        &versions.destination,
                        existing_old_target,
                        target_old.as_ref()
                    )
                    && already_displaced.as_ref().is_none_or(|copy| {
                        !published && versions.published.as_ref() == Some(copy)
                    }),
                tr("the-move-backups-are-ambiguous")
            );
            if published {
                moves.push((destination.clone(), displaced, target.unwrap()));
            }
            if let Some(expected) = source_old {
                moves.push((source_backup, original.clone(), expected));
            }
            if let Some(expected) = target_old {
                moves.push((target_backup, destination.clone(), expected));
            }
        }
        Ok(moves)
    }
}

#[cfg(feature = "gui")]
fn owned_location(
    expected: &Option<Signature>,
    live: Option<&Signature>,
    backup: Option<&Signature>,
) -> bool {
    match (expected, live, backup) {
        (None, None, None) => true,
        (Some(expected), Some(actual), None) | (Some(expected), None, Some(actual)) => {
            expected == actual
        }
        _ => false,
    }
}

#[cfg(feature = "gui")]
fn read_signature(path: &Path, portable: bool) -> Result<Option<Signature>> {
    reject_reparse(path)?;
    match Signature::for_move(path, portable) {
        Ok(signature) => Ok(Some(signature)),
        Err(error)
            if error
                .downcast_ref::<io::Error>()
                .is_some_and(|error| error.kind() == io::ErrorKind::NotFound) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

#[cfg(feature = "gui")]
fn reject_reparse(path: &Path) -> Result<()> {
    ensure!(
        !path
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir)),
        tr("the-backup-path-contains-a-parent-folder-component")
    );
    for ancestor in path.ancestors().filter(|path| !path.as_os_str().is_empty()) {
        match fs::symlink_metadata(ancestor) {
            Ok(meta) => {
                ensure!(
                    !meta.file_type().is_symlink(),
                    tr("the-backup-path-contains-a-link")
                );
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    ensure!(
                        meta.file_attributes() & 0x400 == 0,
                        tr("the-backup-path-is-redirected")
                    );
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

#[cfg(all(test, feature = "gui", any(unix, windows)))]
mod tests {
    #[test]
    fn portable_signature_matches_verified_copies_and_rejects_changed_bytes() {
        let temp = tempfile::tempdir().unwrap();
        let original = temp.path().join("original.jpg");
        let copy = temp.path().join("copy.jpg");
        let modified = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
        let write = |path: &std::path::Path, bytes: &[u8]| {
            std::fs::write(path, bytes).unwrap();
            std::fs::OpenOptions::new()
                .write(true)
                .open(path)
                .unwrap()
                .set_times(std::fs::FileTimes::new().set_modified(modified))
                .unwrap();
        };
        write(&original, b"photo");
        write(&copy, b"photo");
        let expected = super::Signature::for_move(&original, true).unwrap();
        assert_eq!(
            serde_json::to_value(&expected).unwrap(),
            serde_json::to_value(super::Signature::for_move(&copy, true).unwrap()).unwrap()
        );
        write(&copy, b"other");
        assert!(
            expected != super::Signature::for_move(&copy, true).unwrap(),
            "equal-sized replacements with the same timestamp do not match"
        );
    }

    use super::*;

    struct Fixture {
        _root: tempfile::TempDir,
        journal_dir: PathBuf,
        original: PathBuf,
        target: PathBuf,
        original_side: PathBuf,
        target_side: PathBuf,
        source_backup: PathBuf,
        target_backup: PathBuf,
        copy: PathBuf,
        copy_side: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let source = root.path().join("source");
            let destination = root.path().join("destination");
            fs::create_dir_all(&source).unwrap();
            fs::create_dir_all(&destination).unwrap();
            let result = Self {
                journal_dir: root.path().join("moves"),
                original: source.join("photo.jpg"),
                target: destination.join("photo.jpg"),
                original_side: source.join("photo.jpg.atomviewer.json"),
                target_side: destination.join("photo.jpg.atomimage.json"),
                source_backup: source.join(".atomviewer-move-source-AbCd12"),
                target_backup: destination.join(".atomviewer-move-backup-AbCd34"),
                copy: destination.join("copy"),
                copy_side: destination.join("copy-side"),
                _root: root,
            };
            fs::create_dir(&result.source_backup).unwrap();
            fs::create_dir(&result.target_backup).unwrap();
            for (path, bytes) in [
                (&result.original, "source image"),
                (&result.target, "target image"),
                (&result.original_side, "source sidecar"),
                (&result.target_side, "target sidecar"),
                (&result.copy, "source image"),
                (&result.copy_side, "source sidecar"),
            ] {
                fs::write(path, bytes).unwrap();
            }
            result
        }

        fn journal(&self) -> Journal {
            let signature = |path: &Path| Some(Signature::read(path).unwrap());
            Journal::create(
                &self.journal_dir,
                [&self.original, &self.target],
                [&self.original_side, &self.target_side],
                [&self.source_backup, &self.target_backup],
                Versions {
                    original: signature(&self.original),
                    destination: signature(&self.target),
                    published: signature(&self.copy),
                },
                Versions {
                    original: signature(&self.original_side),
                    destination: signature(&self.target_side),
                    published: signature(&self.copy_side),
                },
            )
            .unwrap()
        }

        fn forward(&self, steps: usize) {
            for (from, to) in [
                (&self.target, self.target_backup.join("image")),
                (&self.target_side, self.target_backup.join("sidecar")),
                (&self.copy, self.target.clone()),
                (&self.copy_side, self.target_side.clone()),
                (&self.original, self.source_backup.join("image")),
                (&self.original_side, self.source_backup.join("sidecar")),
            ]
            .into_iter()
            .take(steps)
            {
                crate::files::rename_no_replace(from, &to).unwrap();
            }
        }

        fn assert_originals(&self) {
            for (path, bytes) in [
                (&self.original, "source image"),
                (&self.target, "target image"),
                (&self.original_side, "source sidecar"),
                (&self.target_side, "target sidecar"),
            ] {
                assert_eq!(fs::read_to_string(path).unwrap(), bytes);
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires a disposable SSHFS mount over a controlled SFTP relay"]
    fn native_move_journal_via_network_alias_waits_for_manual_inspection() {
        let run = PathBuf::from(std::env::var_os("ATOMVIEWER_PROGRESS_SFTP_FIXTURE").unwrap());
        let local = Fixture::new();
        let backing = run.join("remote/blocked-one");
        fs::create_dir(&backing).unwrap();
        let alias = run.join("network-alias");
        std::os::unix::fs::symlink(run.join("mount/blocked-one"), &alias).unwrap();
        let signature = |path: &Path| Some(Signature::read(path).unwrap());
        let record = Journal::create(
            &local.journal_dir,
            [&local.original, &alias.join("photo.jpg")],
            [
                &local.original_side,
                &alias.join("photo.jpg.atomviewer.json"),
            ],
            [
                &local.source_backup,
                &alias.join(".atomviewer-move-backup-AbCd34"),
            ],
            Versions {
                original: signature(&local.original),
                destination: signature(&local.target),
                published: signature(&local.copy),
            },
            Versions {
                original: signature(&local.original_side),
                destination: None,
                published: signature(&local.copy_side),
            },
        )
        .unwrap();
        let path = record.path.to_path_buf();
        record.keep();

        assert!(matches!(
            recover_one(&path, &public()).unwrap(),
            Recovered::Retained
        ));
        assert!(path.exists());
        assert!(
            !run.join("entered").exists(),
            "journal recovery contacted the network share"
        );
    }

    fn public() -> RwLock<PrivacySnapshot> {
        RwLock::new(crate::privacy::snapshot(&Default::default(), false))
    }

    #[test]
    fn all_interrupted_forward_steps_restore_both_originals_and_edits() {
        for steps in 0..=6 {
            let fixture = Fixture::new();
            let journal = fixture.journal();
            fixture.forward(steps);
            journal.keep();
            let outcome = recover(&fixture.journal_dir, &public()).unwrap();
            assert_eq!(
                (outcome.restored, outcome.retained),
                (1, 0),
                "steps {steps}"
            );
            fixture.assert_originals();
            if steps >= 3 {
                assert_eq!(
                    fs::read_to_string(fixture.target_backup.join("moved-image")).unwrap(),
                    "source image"
                );
            }
            assert_eq!(
                recover(&fixture.journal_dir, &public()).unwrap().restored,
                0
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn keeping_a_journal_releases_the_lock_even_with_a_shared_descriptor() {
        let fixture = Fixture::new();
        let mut journal = fixture.journal();
        let duplicate = journal.file.try_clone().unwrap();
        fixture.forward(6);
        journal.commit().unwrap();
        let result = recover(&fixture.journal_dir, &public()).unwrap();
        assert_eq!((result.restored, result.retained), (0, 0));
        journal.keep();

        let result = recover(&fixture.journal_dir, &public()).unwrap();
        assert_eq!((result.restored, result.retained), (0, 1));
        assert_eq!(fs::read_to_string(&fixture.target).unwrap(), "source image");
        drop(duplicate);
    }

    #[cfg(unix)]
    #[test]
    fn retaining_a_journal_releases_the_recovery_lock_with_a_shared_descriptor() {
        let fixture = Fixture::new();
        let mut journal = fixture.journal();
        fixture.forward(6);
        journal.commit().unwrap();
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&journal.path)
            .unwrap();
        let duplicate = file.try_clone().unwrap();
        journal.keep();

        assert!(matches!(
            recover_open_file(file, &public()).unwrap(),
            Recovered::Retained
        ));
        let outcome = recover(&fixture.journal_dir, &public()).unwrap();
        assert_eq!((outcome.restored, outcome.retained), (0, 1));
        drop(duplicate);
    }

    #[test]
    fn completed_or_active_moves_and_external_collisions_remain_intact() {
        let fixture = Fixture::new();
        let mut journal = fixture.journal();
        fixture.forward(6);
        let result = recover(&fixture.journal_dir, &public()).unwrap();
        assert_eq!((result.restored, result.retained), (0, 0));
        journal.commit().unwrap();
        journal.keep();
        assert_eq!(
            recover(&fixture.journal_dir, &public()).unwrap().retained,
            1
        );
        assert!(!fixture.original.exists());
        assert_eq!(fs::read_to_string(&fixture.target).unwrap(), "source image");

        let fixture = Fixture::new();
        let journal = fixture.journal();
        fixture.forward(2);
        fs::write(&fixture.target, "other application").unwrap();
        journal.keep();
        assert_eq!(
            recover(&fixture.journal_dir, &public()).unwrap().retained,
            1
        );
        assert_eq!(
            fs::read_to_string(&fixture.target).unwrap(),
            "other application"
        );
        assert!(fixture.target_backup.join("image").is_file());
        assert!(fixture.target_backup.join("sidecar").is_file());
    }

    #[test]
    fn interrupted_undo_resumes_the_rollback_without_replacing_existing_slots() {
        let fixture = Fixture::new();
        let mut journal = fixture.journal();
        fixture.forward(6);
        journal.commit().unwrap();
        journal.begin_undo().unwrap();
        crate::files::rename_no_replace(
            &fixture.target,
            &fixture.target_backup.join("moved-image"),
        )
        .unwrap();
        journal.keep();
        assert_eq!(
            recover(&fixture.journal_dir, &public()).unwrap().restored,
            1
        );
        fixture.assert_originals();
    }

    #[test]
    fn protected_folders_and_a_new_sidecar_variant_leave_the_journal_untouched() {
        let fixture = Fixture::new();
        let journal = fixture.journal();
        fixture.forward(2);
        journal.keep();
        let config = crate::privacy::PrivacyConfig {
            protected_folders: vec![fixture.original.parent().unwrap().canonicalize().unwrap()],
            ..Default::default()
        };
        let locked = RwLock::new(crate::privacy::snapshot(&config, false));
        assert_eq!(recover(&fixture.journal_dir, &locked).unwrap().retained, 1);
        assert!(!fixture.target.exists());
        assert!(fixture.target_backup.join("image").exists());

        let new_sidecar = fixture.target.with_file_name("photo.jpg.atomviewer.json");
        fs::write(&new_sidecar, b"changed").unwrap();
        assert_eq!(
            recover(&fixture.journal_dir, &public()).unwrap().retained,
            1
        );
        assert_eq!(fs::read_to_string(&new_sidecar).unwrap(), "changed");
        assert!(!fixture.target.exists());
        assert!(fixture.target_backup.join("sidecar").exists());
    }
}
