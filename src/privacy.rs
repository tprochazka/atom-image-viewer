use std::{
    io,
    path::{Path, PathBuf},
};

use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PrivacyConfig {
    pub protected_folders: Vec<PathBuf>,
    pub pin_hash: Option<String>,
    pub use_windows_hello: bool,
}

#[derive(Clone, Debug)]
pub struct PrivacySnapshot {
    pub folders: Vec<PathBuf>,
    pub unlocked: bool,
}

pub fn snapshot(config: &PrivacyConfig, unlocked: bool) -> PrivacySnapshot {
    PrivacySnapshot {
        folders: config.protected_folders.clone(),
        unlocked,
    }
}

pub fn set_pin(config: &mut PrivacyConfig, pin: &str) -> anyhow::Result<()> {
    anyhow::ensure!(
        (6..=128).contains(&pin.len()) && pin.bytes().all(|b| b.is_ascii_digit()),
        "PIN musí obsahovat 6 až 128 číslic"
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

fn is_under(path: &Path, root: &Path) -> bool {
    let mut components = path.components();
    root.components().all(|root_component| {
        components.next().is_some_and(|part| {
            if cfg!(windows) {
                part.as_os_str().to_string_lossy().to_lowercase()
                    == root_component.as_os_str().to_string_lossy().to_lowercase()
            } else {
                part == root_component
            }
        })
    })
}

impl PrivacySnapshot {
    pub fn allows(&self, path: &Path) -> bool {
        self.check(path).unwrap_or(false)
    }

    pub(crate) fn check(&self, path: &Path) -> io::Result<bool> {
        if self.unlocked || self.folders.is_empty() {
            return Ok(true);
        }
        let path = resolve(path)?;
        for root in &self.folders {
            if is_under(&path, &root.canonicalize()?) {
                return Ok(false);
            }
        }
        Ok(true)
    }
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
            &HSTRING::from("Odemknout chráněné složky"),
        )?
    };
    Ok(pollster::block_on(operation)? == UserConsentVerificationResult::Verified)
}
