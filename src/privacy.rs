use crate::localization::text as tr;

#[cfg(all(target_os = "macos", feature = "gui"))]
mod macos;
#[cfg(all(target_os = "macos", feature = "gui"))]
pub(crate) use macos::touch_id_verify;
use std::{
    collections::HashSet,
    ffi::OsString,
    io,
    path::{Path, PathBuf},
};

use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrivacyConfig {
    pub protected_folders: Vec<PathBuf>,
    /// Roots validated as locations when selected or rechecked by the app.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub canonical_locations: Vec<PathBuf>,
    pub pin_hash: Option<String>,
    pub use_windows_hello: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub use_touch_id: bool,
    /// Zero disables remembered unlock. Only the predefined durations are accepted.
    pub session_minutes: u32,
}

#[derive(Clone, Debug)]
pub struct PrivacySnapshot {
    /// Unique policy revision; UI proofs never survive a new snapshot.
    pub epoch: u64,
    pub folders: Vec<PathBuf>,
    pub canonical_locations: HashSet<OsString>,
    pub unlocked: bool,
}

pub fn snapshot(config: &PrivacyConfig, unlocked: bool) -> PrivacySnapshot {
    static EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    PrivacySnapshot {
        canonical_locations: config.confirmed_locations(),
        epoch: EPOCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        folders: config.protected_folders.clone(),
        unlocked,
    }
}

pub fn set_pin(config: &mut PrivacyConfig, pin: &str) -> anyhow::Result<()> {
    anyhow::ensure!(
        (4..=128).contains(&pin.len()) && pin.bytes().all(|b| b.is_ascii_digit()),
        tr("the-pin-must-contain-4-to-128-digits")
    );
    let hash = Argon2::default()
        .hash_password(pin.as_bytes())
        .map_err(|e| anyhow::anyhow!(e.to_string()))?;
    config.pin_hash = Some(hash.to_string());
    Ok(())
}

pub fn verify_pin(config: &PrivacyConfig, pin: &str) -> bool {
    if pin.len() > 128 {
        return false;
    }
    config
        .pin_hash
        .as_deref()
        .and_then(|s| PasswordHash::new(s).ok())
        .is_some_and(|hash| {
            Argon2::default()
                .verify_password(pin.as_bytes(), &hash)
                .is_ok()
        })
}

pub fn validate_directory(path: &Path) -> io::Result<PathBuf> {
    let canonical = path.canonicalize()?;
    if !canonical.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Not a directory",
        ));
    }
    Ok(canonical)
}

impl PrivacyConfig {
    pub(crate) fn confirmed_locations(&self) -> HashSet<OsString> {
        self.canonical_locations
            .iter()
            .filter(|root| normalized_absolute(root))
            .map(|path| path.as_os_str().to_owned())
            .collect()
    }

    /// Call with the result of validate_directory, never with raw input.
    pub fn add_validated_directory(&mut self, location: PathBuf) -> bool {
        let added = !contains_exact_path(&self.protected_folders, &location);
        if added {
            self.protected_folders.push(location.clone());
        }
        self.mark_canonical_location(location) || added
    }

    pub(crate) fn mark_canonical_location(&mut self, location: PathBuf) -> bool {
        if !contains_exact_path(&self.protected_folders, &location)
            || contains_exact_path(&self.canonical_locations, &location)
        {
            return false;
        }
        self.canonical_locations.push(location);
        true
    }

    #[cfg(all(unix, feature = "gui"))]
    pub(crate) fn unconfirmed_locations(&self) -> Vec<PathBuf> {
        self.protected_folders
            .iter()
            .filter(|path| !contains_exact_path(&self.canonical_locations, path))
            .cloned()
            .collect()
    }
}

fn contains_exact_path(paths: &[PathBuf], path: &Path) -> bool {
    paths
        .iter()
        .any(|entry| entry.as_os_str() == path.as_os_str())
}

fn normalized_absolute(root: &Path) -> bool {
    root.is_absolute()
        && !root
            .components()
            .any(|c| c == std::path::Component::ParentDir)
        && root.components().collect::<PathBuf>().as_os_str() == root.as_os_str()
}

// Canonicalize the nearest existing ancestor, allowing a not-yet-created target.
// Other errors must not be mistaken for a harmless missing path.
fn resolve(path: &Path) -> io::Result<PathBuf> {
    match path.canonicalize() {
        Ok(path) => Ok(path),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Unresolved parent component",
                ));
            }
            let name = path.file_name().ok_or(e)?;
            let parent = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "Cannot resolve path")
                })?;
            Ok(resolve(parent)?.join(name))
        }
        Err(e) => Err(e),
    }
}

pub(crate) fn is_under(path: &Path, root: &Path) -> bool {
    let mut components = path.components();
    root.components().all(|root_component| {
        components.next().is_some_and(|part| {
            #[cfg(windows)]
            if let (std::path::Component::Prefix(a), std::path::Component::Prefix(b)) =
                (part, root_component)
            {
                use std::path::Prefix::{Disk, UNC, VerbatimDisk, VerbatimUNC};
                match (a.kind(), b.kind()) {
                    (Disk(a) | VerbatimDisk(a), Disk(b) | VerbatimDisk(b)) => {
                        return a.eq_ignore_ascii_case(&b);
                    }
                    (
                        UNC(a_host, a_share) | VerbatimUNC(a_host, a_share),
                        UNC(b_host, b_share) | VerbatimUNC(b_host, b_share),
                    ) => {
                        return a_host.to_string_lossy().to_lowercase()
                            == b_host.to_string_lossy().to_lowercase()
                            && a_share.to_string_lossy().to_lowercase()
                                == b_share.to_string_lossy().to_lowercase();
                    }
                    _ => {}
                }
            }
            if cfg!(windows) {
                part.as_os_str().to_string_lossy().to_lowercase()
                    == root_component.as_os_str().to_string_lossy().to_lowercase()
            } else {
                part == root_component
            }
        })
    })
}

fn saved_canonical_root(root: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        root.is_absolute()
            && matches!(root.components().next(), Some(Component::Prefix(prefix))
                if matches!(prefix.kind(), Prefix::VerbatimDisk(_) | Prefix::VerbatimUNC(_, _)))
            && !root
                .components()
                .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
    }
    #[cfg(not(windows))]
    {
        let _ = root;
        false
    }
}

// Unix has no distinct verbatim path prefix. A missing location can still be
// protected by its absolute path, but only when its existing ancestors resolve
// exactly as saved. Do not treat dangling aliases as missing directories.
#[cfg(unix)]
fn missing_root_is_unambiguous(root: &Path) -> bool {
    if !normalized_absolute(root) {
        return false;
    }
    for ancestor in root.ancestors() {
        match ancestor.symlink_metadata() {
            Ok(metadata) => {
                return ancestor != root
                    && metadata.is_dir()
                    && ancestor.canonicalize().is_ok_and(|path| path == ancestor);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return false,
        }
    }
    false
}

impl PrivacySnapshot {
    #[cfg(feature = "gui")]
    pub(crate) fn has_removed_locations(&self, config: &PrivacyConfig) -> bool {
        self.canonical_locations
            .iter()
            .any(|path| !contains_exact_path(&config.canonical_locations, Path::new(path)))
    }

    pub(crate) fn locked_root_for(&self, path: &Path) -> Option<&Path> {
        if self.unlocked {
            return None;
        }
        self.folders
            .iter()
            .filter(|root| is_under(path, root))
            .min_by_key(|root| root.components().count())
            .map(PathBuf::as_path)
    }

    pub fn allows(&self, path: &Path) -> bool {
        let allowed = self.check(path).unwrap_or(false);
        #[cfg(feature = "gui")]
        if !self.unlocked && !self.folders.is_empty() {
            crate::privacy_ui::record(self, path, allowed);
        }
        allowed
    }

    pub(crate) fn check(&self, path: &Path) -> io::Result<bool> {
        if self.unlocked {
            return Ok(true);
        }
        self.check_public(path)
    }

    pub(crate) fn check_public(&self, path: &Path) -> io::Result<bool> {
        if self.folders.is_empty() {
            return Ok(true);
        }
        let resolved = resolve(path)?;
        self.check_resolved(path, &resolved)
    }

    fn check_resolved(&self, requested: &Path, resolved: &Path) -> io::Result<bool> {
        for root in &self.folders {
            if is_under(requested, root) || is_under(resolved, root) {
                return Ok(false);
            }
        }
        for root in &self.folders {
            // A confirmed location is already compared against the resolved
            // candidate. Looking it up again would touch unrelated mounts.
            if saved_canonical_root(root) || self.canonical_locations.contains(root.as_os_str()) {
                continue;
            }
            let current = match root.canonicalize() {
                Ok(path) => path,
                #[cfg(unix)]
                Err(error)
                    if error.kind() == io::ErrorKind::NotFound
                        && missing_root_is_unambiguous(root) =>
                {
                    continue;
                }
                Err(error) => return Err(error),
            };
            if is_under(resolved, &current) {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

#[cfg(feature = "gui")]
pub(crate) fn allows_resolved_worker(
    policy: &std::sync::RwLock<PrivacySnapshot>,
    requested: &Path,
    resolved: &Path,
) -> bool {
    let Ok(snapshot) = policy.read().map(|current| current.clone()) else {
        return false;
    };
    let allowed = snapshot.unlocked
        || snapshot
            .check_resolved(requested, resolved)
            .unwrap_or(false);
    if !snapshot.unlocked && !snapshot.folders.is_empty() {
        crate::privacy_ui::record(&snapshot, resolved, allowed);
    }
    allowed
        && policy
            .read()
            .is_ok_and(|current| same_policy(&snapshot, &current))
}

#[cfg(all(windows, feature = "gui"))]
pub fn hello_verify(hwnd: isize) -> anyhow::Result<bool> {
    use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
    // This function runs on a dedicated worker thread, which needs its own WinRT apartment.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }?;
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { RoUninitialize() }
        }
    }
    let _apartment = Apartment;
    use windows::{
        Security::Credentials::UI::{UserConsentVerificationResult, UserConsentVerifier},
        Win32::{Foundation::HWND, System::WinRT::IUserConsentVerifierInterop},
        core::{HSTRING, factory},
    };
    use windows_future::IAsyncOperation;
    anyhow::ensure!(hwnd != 0, "Missing owner window");
    let interop: IUserConsentVerifierInterop =
        factory::<UserConsentVerifier, IUserConsentVerifierInterop>()?;
    // The caller supplies a live owner HWND for the duration of the request.
    let operation: IAsyncOperation<UserConsentVerificationResult> = unsafe {
        interop.RequestVerificationForWindowAsync(
            HWND(hwnd as *mut _),
            &HSTRING::from(tr("unlock-protected-folders")),
        )?
    };
    let result = pollster::block_on(operation)?;
    crate::support_log::record(crate::support_log::Level::Info, "Privacy", || {
        format!("Windows Hello verification result: {result:?}")
    });
    Ok(result == UserConsentVerificationResult::Verified)
}

/// Worker-issued proof for one path. It permits UI display, never filesystem access.
#[cfg(feature = "gui")]
#[derive(Clone, Debug)]
pub struct Authorization {
    snapshot: PrivacySnapshot,
    path: PathBuf,
}

/// Fresh canonical authorization without retaining the policy lock during I/O.
#[cfg(feature = "gui")]
pub fn authorize_worker(
    policy: &std::sync::RwLock<PrivacySnapshot>,
    path: &Path,
) -> Option<Authorization> {
    authorized_snapshot(policy, path).map(|snapshot| Authorization {
        snapshot,
        path: path.to_owned(),
    })
}
fn authorized_snapshot(
    policy: &std::sync::RwLock<PrivacySnapshot>,
    path: &Path,
) -> Option<PrivacySnapshot> {
    let snapshot = policy.read().ok()?.clone();
    let allowed = snapshot.allows(path);
    if allowed
        && policy
            .read()
            .is_ok_and(|current| same_policy(&snapshot, &current))
    {
        Some(snapshot)
    } else {
        None
    }
}
pub fn allows_worker(policy: &std::sync::RwLock<PrivacySnapshot>, path: &Path) -> bool {
    authorized_snapshot(policy, path).is_some()
}

/// Repin a worker proof when accepting an artifact, even if scanning evicted its cache entry.
#[cfg(feature = "gui")]
pub fn accept_authorized(
    policy: &std::sync::RwLock<PrivacySnapshot>,
    proof: &Authorization,
    path: &Path,
) -> bool {
    let Ok(current) = policy.read() else {
        return false;
    };
    if proof.path != path || !same_policy(&current, &proof.snapshot) {
        return false;
    }
    if !current.unlocked && !current.folders.is_empty() {
        crate::privacy_ui::record(&proof.snapshot, &proof.path, true);
    }
    true
}

pub fn same_policy(a: &PrivacySnapshot, b: &PrivacySnapshot) -> bool {
    a.epoch == b.epoch
        && a.unlocked == b.unlocked
        && a.folders == b.folders
        && a.canonical_locations == b.canonical_locations
}

/// Display/choice permission only. Never use this proof for filesystem access.
#[cfg(feature = "gui")]
pub fn allows_ui(
    policy: &std::sync::RwLock<PrivacySnapshot>,
    path: &Path,
    ctx: &eframe::egui::Context,
) -> bool {
    crate::privacy_ui::allows(policy, path, ctx)
}

/// Canonical checks run before acquiring the short publication lease. Callers
/// must stage/copy/validate contents before this lease, then only commit.
pub(crate) fn commit_guard<'a>(
    policy: &'a std::sync::RwLock<PrivacySnapshot>,
    paths: &[&Path],
) -> anyhow::Result<std::sync::RwLockReadGuard<'a, PrivacySnapshot>> {
    let expected = policy
        .read()
        .map_err(|_| anyhow::anyhow!(tr("privacy-protection-is-unavailable")))?
        .clone();
    anyhow::ensure!(
        paths.iter().all(|path| expected.allows(path)),
        tr("access-is-blocked-by-privacy-protection")
    );
    let guard = policy
        .read()
        .map_err(|_| anyhow::anyhow!(tr("privacy-protection-is-unavailable")))?;
    anyhow::ensure!(
        same_policy(&expected, &guard),
        tr("privacy-settings-have-changed")
    );
    Ok(guard)
}

#[cfg(test)]
mod pin_tests {
    use super::*;

    #[test]
    fn four_digit_pins_and_existing_six_digit_pins_are_verified() {
        let mut config = PrivacyConfig::default();
        assert!(set_pin(&mut config, "123").is_err());
        assert!(set_pin(&mut config, "12a4").is_err());
        set_pin(&mut config, "1234").unwrap();
        assert!(verify_pin(&config, "1234"));
        assert!(!verify_pin(&config, "1235"));
        set_pin(&mut config, "123456").unwrap();
        assert!(verify_pin(&config, "123456"));
        assert!(!verify_pin(&config, "1234"));
    }
}
