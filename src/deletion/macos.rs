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
}
