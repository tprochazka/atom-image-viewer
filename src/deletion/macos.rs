use std::path::Path;

use objc2::rc::autoreleasepool;
use objc2_foundation::{
    NSCocoaErrorDomain, NSError, NSFeatureUnsupportedError, NSFileManager, NSSearchPathDirectory,
    NSSearchPathDomainMask, NSURL,
};

use super::{RecycleUnavailable, tr};

fn is_unsupported(error: &NSError) -> bool {
    // Foundation documents this exact domain and code for volumes without Trash support.
    error.code() == NSFeatureUnsupportedError
        && error
            .domain()
            .isEqualToString(unsafe { NSCocoaErrorDomain })
}

pub(super) fn recycle(path: &Path) -> anyhow::Result<()> {
    autoreleasepool(|_| {
        let url = NSURL::from_file_path(path)
            .ok_or_else(|| anyhow::anyhow!(tr("a-safe-move-to-the-recycle-bin-is")))?;
        NSFileManager::defaultManager()
            .trashItemAtURL_resultingItemURL_error(&url, None)
            .map_err(|error| {
                if is_unsupported(&error) {
                    RecycleUnavailable.into()
                } else {
                    anyhow::anyhow!(tr("a-safe-move-to-the-recycle-bin-is"))
                }
            })
    })
}

pub(super) fn validate_recycle_location(path: &Path) -> anyhow::Result<bool> {
    autoreleasepool(|_| {
        let url = NSURL::from_file_path(path)
            .ok_or_else(|| anyhow::anyhow!(tr("a-safe-move-to-the-recycle-bin-is")))?;
        let result = NSFileManager::defaultManager()
            .URLForDirectory_inDomain_appropriateForURL_create_error(
                NSSearchPathDirectory::TrashDirectory,
                NSSearchPathDomainMask::UserDomainMask,
                Some(&url),
                false,
            );
        // A missing directory or permission error doesn't prove that trashing
        // is unsupported. Attempt the system Trash operation in those cases.
        Ok(!result.as_ref().is_err_and(|error| is_unsupported(error)))
    })
}

#[cfg(test)]
mod tests {
    use objc2_foundation::{NSFileWriteNoPermissionError, NSPOSIXErrorDomain};

    use super::*;

    #[test]
    fn only_foundations_explicit_unsupported_error_activates_the_fallback() {
        autoreleasepool(|_| unsafe {
            let unsupported = NSError::errorWithDomain_code_userInfo(
                NSCocoaErrorDomain,
                NSFeatureUnsupportedError,
                None,
            );
            let denied = NSError::errorWithDomain_code_userInfo(
                NSCocoaErrorDomain,
                NSFileWriteNoPermissionError,
                None,
            );
            let different_domain = NSError::errorWithDomain_code_userInfo(
                NSPOSIXErrorDomain,
                NSFeatureUnsupportedError,
                None,
            );
            assert!(is_unsupported(&unsupported));
            assert!(!is_unsupported(&denied));
            assert!(!is_unsupported(&different_domain));
        });
    }

    #[test]
    #[ignore = "uses the real Trash on the isolated macOS CI runner"]
    fn native_macos_trash_preserves_undo_and_commits_on_close() -> anyhow::Result<()> {
        use crate::{
            deletion::{Command, Event, Worker},
            privacy::PrivacySnapshot,
        };
        use std::{
            fs,
            sync::{Arc, RwLock},
            time::Duration,
        };

        anyhow::ensure!(
            std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true"),
            "Run this test only on the macOS CI runner"
        );
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let kept = root.join(format!(
            "atomviewer-undo-{:032x}.jpg",
            rand::random::<u128>()
        ));
        let discarded = root.join(format!(
            "atomviewer-trash-{:032x}.jpg",
            rand::random::<u128>()
        ));
        let contents = b"synthetic Trash verification fixture";
        fs::write(&kept, contents)?;
        fs::write(&discarded, contents)?;
        let trash = autoreleasepool(|_| {
            let item = NSURL::from_file_path(&discarded).unwrap();
            NSFileManager::defaultManager()
                .URLForDirectory_inDomain_appropriateForURL_create_error(
                    NSSearchPathDirectory::TrashDirectory,
                    NSSearchPathDomainMask::UserDomainMask,
                    Some(&item),
                    true,
                )
                .expect("CI user must have a writable volume Trash")
                .to_file_path()
                .expect("Trash must have a filesystem path")
        });
        let discarded_in_trash = trash.join(discarded.file_name().unwrap());
        let kept_in_trash = trash.join(kept.file_name().unwrap());
        assert!(!discarded_in_trash.exists() && !kept_in_trash.exists());

        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: false,
        }));
        let mut worker = Worker::new(
            eframe::egui::Context::default(),
            policy,
            root.join("profile"),
        );
        let stage = |worker: &Worker, path: &Path| -> anyhow::Result<u64> {
            worker.tx.send(Command::Delete {
                path: path.to_owned(),
                permanent: false,
            })?;
            match worker.rx.recv_timeout(Duration::from_secs(8))? {
                Event::Staged {
                    id,
                    permanent: false,
                    recycle_unavailable: false,
                    ..
                } => Ok(id),
                event => anyhow::bail!("expected a staged system Trash operation: {event:?}"),
            }
        };
        let undo = stage(&worker, &kept)?;
        let commit = stage(&worker, &discarded)?;
        assert!(!kept.exists() && !discarded.exists());
        worker.tx.send(Command::Undo(undo))?;
        assert!(matches!(
            worker.rx.recv_timeout(Duration::from_secs(8))?,
            Event::Restored { id, path } if id == undo && path == kept
        ));
        assert_eq!(fs::read(&kept)?, contents);
        worker.shutdown();
        assert!(matches!(
            worker.rx.recv_timeout(Duration::from_secs(8))?,
            Event::Committed { id, path } if id == commit && path == discarded
        ));
        assert!(!discarded.exists() && !kept_in_trash.exists());
        assert_eq!(fs::read(&discarded_in_trash)?, contents);
        // Only remove the exact uniquely named fixture after checking its contents.
        fs::remove_file(discarded_in_trash)?;
        Ok(())
    }
}
