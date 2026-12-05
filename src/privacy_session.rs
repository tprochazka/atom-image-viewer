//! Remembered unlock uses the operating system's per-user credential protection.
//! Grants expire between launches and are bound to one profile and privacy policy.
use crate::localization::text as tr;
use crate::privacy::PrivacyConfig;
use blake2::{Blake2s256, Digest};
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{SystemTime, UNIX_EPOCH},
};
const GRANT_VERSION: u32 = 2;

#[cfg(any(target_os = "linux", target_os = "macos"))]
const SERVICE: &str = "cz.atomsoft.atomimageviewer.remembered-access";
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as credentials;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as credentials;

pub(crate) const fn available() -> bool {
    cfg!(any(windows, target_os = "linux", target_os = "macos"))
}
pub(crate) const DURATIONS: [(u32, &str); 9] = [
    (2, "2 min"),
    (5, "5 min"),
    (10, "10 min"),
    (30, "30 min"),
    (60, "1 hod"),
    (120, "2 hod"),
    (300, "5 hod"),
    (720, "12 hod"),
    (1440, "24 hod"),
];
fn enabled(config: &PrivacyConfig) -> bool {
    available()
        && config.pin_hash.is_some()
        && DURATIONS.iter().any(|(m, _)| *m == config.session_minutes)
}
fn binding(config: &PrivacyConfig) -> [u8; 32] {
    Blake2s256::digest(serde_json::to_vec(config).expect("privacy serialization")).into()
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
#[derive(Clone, Serialize, Deserialize)]
struct Grant {
    version: u32,
    issued: u64,
    expires: u64,
    profile: PathBuf,
    binding: [u8; 32],
    minutes: u32,
}
impl Grant {
    fn valid(&self, config: &PrivacyConfig, profile: &Path, time: u64) -> bool {
        enabled(config)
            && self.binding == binding(config)
            && self.profile == profile
            && self.minutes == config.session_minutes
            && self.valid_time(time)
    }
    fn valid_time(&self, time: u64) -> bool {
        self.version == GRANT_VERSION
            && DURATIONS.iter().any(|(m, _)| *m == self.minutes)
            && self.issued <= time
            && time < self.expires
            && self.issued.checked_add(u64::from(self.minutes) * 60) == Some(self.expires)
    }
}
enum Work {
    Restore(u64, PrivacyConfig, egui::Context),
    Store(Grant),
    Remove(u64, egui::Context),
}
enum Reply {
    Restored(u64, Option<Grant>),
    Removed(u64, Result<(), String>),
}
struct PendingWorker {
    directory: PathBuf,
    jobs: mpsc::Receiver<Work>,
    results: mpsc::Sender<Reply>,
}
fn run_worker(pending: PendingWorker) {
    let PendingWorker {
        directory,
        jobs,
        results,
    } = pending;

    // Resolution and token I/O stay off the UI/first-photo path.
    let path = directory.join("session");
    for job in jobs {
        match job {
            Work::Restore(revision, config, ctx) => {
                let grant = directory
                    .canonicalize()
                    .ok()
                    .and_then(|profile| load(&path, &profile, &config).ok().flatten());
                let _ = results.send(Reply::Restored(revision, grant));
                ctx.request_repaint();
            }
            Work::Store(mut grant) => {
                let result = (|| -> anyhow::Result<()> {
                    std::fs::create_dir_all(&directory)?;
                    grant.profile = directory.canonicalize()?;
                    store(&path, &grant)
                })();
                if result.is_err() {
                    let _ = std::fs::remove_file(&path);
                    crate::support_log::record(crate::support_log::Level::Warn, "Privacy", || {
                        "Could not save remembered access on close".into()
                    });
                }
            }
            Work::Remove(revision, ctx) => {
                let result = remove(&path)
                    .map_err(|_| tr("could-not-revoke-remembered-access-it-may-remain").to_owned());
                let _ = results.send(Reply::Removed(revision, result));
                ctx.request_repaint();
            }
        }
    }
}
pub(crate) struct Manager {
    tx: mpsc::Sender<Work>,
    rx: mpsc::Receiver<Reply>,
    worker: Option<std::thread::JoinHandle<()>>,
    pending_worker: Option<PendingWorker>,
    config: PrivacyConfig,
    revision: u64,
    restoring: bool,
    can_persist: bool,
    ctx: egui::Context,
    error: Option<String>,
}
impl Manager {
    pub(crate) fn new(settings_path: &Path, config: &PrivacyConfig, ctx: &egui::Context) -> Self {
        let directory = settings_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        let (tx, jobs) = mpsc::channel();
        let (results, rx) = mpsc::channel();

        let restoring = enabled(config);
        let mut manager = Self {
            tx,
            rx,
            worker: None,
            pending_worker: Some(PendingWorker {
                directory,
                jobs,
                results,
            }),
            config: config.clone(),
            revision: 0,
            restoring,
            can_persist: false,
            ctx: ctx.clone(),
            error: None,
        };
        if restoring {
            manager.ensure_worker();
            let _ = manager
                .tx
                .send(Work::Restore(0, config.clone(), ctx.clone()));
        }
        manager
    }
    fn ensure_worker(&mut self) {
        if let Some(pending) = self.pending_worker.take() {
            self.worker = Some(std::thread::spawn(move || run_worker(pending)));
        }
    }
    pub(crate) fn restoring(&self) -> bool {
        self.restoring
    }
    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    /// Only call after successful PIN/Hello verification, never from a checkbox.
    pub(crate) fn authenticated(&mut self, config: &PrivacyConfig) {
        self.revoke();
        self.config = config.clone();
        self.can_persist = true;
    }
    /// The saved grant measures time between launches. A running viewer has no deadline.
    pub(crate) fn remember_at_close(&mut self) {
        if !self.can_persist || !enabled(&self.config) {
            return;
        }
        let issued = now();
        let grant = Grant {
            version: GRANT_VERSION,
            issued,
            expires: issued.saturating_add(u64::from(self.config.session_minutes) * 60),
            profile: PathBuf::new(),
            binding: binding(&self.config),
            minutes: self.config.session_minutes,
        };
        self.ensure_worker();
        let _ = self.tx.send(Work::Store(grant));
    }
    pub(crate) fn configure(&mut self, config: &PrivacyConfig) {
        if self.config != *config {
            // New credentials or folders require fresh verification before persisting again.
            let can_persist = self.can_persist && !self.access_rules_changed(config);
            self.revoke();
            self.config = config.clone();
            self.can_persist = can_persist;
        }
    }
    pub(crate) fn revoke(&mut self) {
        self.ensure_worker();
        self.reset_local();
        let _ = self.tx.send(Work::Remove(self.revision, self.ctx.clone()));
    }
    fn access_rules_changed(&self, config: &PrivacyConfig) -> bool {
        self.config.pin_hash != config.pin_hash
            || self.config.protected_folders != config.protected_folders
            || self.config.use_windows_hello != config.use_windows_hello
            || self.config.use_touch_id != config.use_touch_id
    }
    pub(crate) fn external_config(&mut self, config: &PrivacyConfig) -> bool {
        let access_rules_changed = self.access_rules_changed(config);
        let can_persist = self.can_persist && !access_rules_changed;
        self.config = config.clone();
        // An in-flight restore for the old configuration must not unlock this
        // window. Leave a fresh remembered grant from the other process alone.
        self.reset_local();
        self.can_persist = can_persist;
        access_rules_changed
    }
    fn reset_local(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.restoring = false;
        self.can_persist = false;
        self.error = None;
    }
    /// None = no restore event; Some(true) = verified remembered grant.
    pub(crate) fn poll(&mut self) -> Option<bool> {
        let mut restored = None;
        while let Ok(reply) = self.rx.try_recv() {
            match reply {
                Reply::Restored(revision, grant) if revision == self.revision && self.restoring => {
                    self.restoring = false;
                    self.can_persist = grant.is_some_and(|grant| grant.valid_time(now()));
                    restored = Some(self.can_persist);
                }
                Reply::Removed(revision, result) if revision == self.revision => {
                    self.error = result.err();
                }
                _ => {}
            }
        }
        restored
    }

    pub(crate) fn finish(&mut self) {
        if let Some(worker) = self.worker.take() {
            // Close the channel after queued revocation and write operations.
            let (replacement, _) = mpsc::channel();
            drop(std::mem::replace(&mut self.tx, replacement));
            let _ = worker.join();
        }
    }
}
impl Drop for Manager {
    fn drop(&mut self) {
        self.finish();
    }
}
fn load(path: &Path, profile: &Path, config: &PrivacyConfig) -> anyhow::Result<Option<Grant>> {
    if !enabled(config) {
        return Ok(None);
    }
    let result = (|| {
        let mut marker = Vec::new();
        std::fs::File::open(path)?
            .take(8193)
            .read_to_end(&mut marker)?;
        anyhow::ensure!(marker.len() <= 8192, "Invalid session");
        let mut plain = read_secret(profile, &marker)?;
        let grant = serde_json::from_slice::<Grant>(&plain);
        plain.fill(0);
        let grant = grant?;
        anyhow::ensure!(
            grant.valid(config, profile, now()),
            "Expired or mismatched session"
        );
        Ok(Some(grant))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(path);
    }
    result
}
fn remove(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        result => result?,
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    if let Some(profile) = path.parent().and_then(|path| path.canonicalize().ok()) {
        // Revocation is complete once the local marker is gone. A locked store
        // cannot revive its grant, and doesn't need to be unlocked to remove it.
        let _ = credentials::remove(&account(&profile));
    }
    Ok(())
}

#[cfg(windows)]
fn read_secret(_: &Path, marker: &[u8]) -> anyhow::Result<Vec<u8>> {
    platform::unprotect(marker)
}

#[cfg(windows)]
fn protect_secret(_: &Path, plain: &[u8]) -> anyhow::Result<Vec<u8>> {
    platform::protect(plain)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn account(profile: &Path) -> String {
    use std::fmt::Write as _;
    let digest = Blake2s256::digest(profile.as_os_str().as_encoded_bytes());
    let mut id = String::with_capacity(digest.len() * 2);
    for byte in digest {
        write!(id, "{byte:02x}").expect("writing to a String cannot fail");
    }
    id
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn match_ticket(mut stored: Vec<u8>, marker: &[u8]) -> anyhow::Result<Vec<u8>> {
    if marker.len() == 32 && stored.len() <= 8192 && stored.starts_with(marker) {
        let length = stored.len() - marker.len();
        stored.copy_within(marker.len().., 0);
        stored[length..].fill(0);
        stored.truncate(length);
        Ok(stored)
    } else {
        stored.fill(0);
        anyhow::bail!("Invalid session marker")
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn read_secret(profile: &Path, marker: &[u8]) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(marker.len() == 32, "Invalid session marker");
    let stored = credentials::read(&account(profile))?
        .ok_or_else(|| anyhow::anyhow!("Missing remembered access"))?;
    match_ticket(stored, marker)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn protect_secret(profile: &Path, plain: &[u8]) -> anyhow::Result<Vec<u8>> {
    let marker: [u8; 32] = rand::random();
    anyhow::ensure!(
        plain.len() <= 8192 - marker.len(),
        "Session envelope too large"
    );
    let mut secret = [marker.as_slice(), plain].concat();
    let result = credentials::write(&account(profile), &secret);
    secret.fill(0);
    result?;
    Ok(marker.to_vec())
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn read_secret(_: &Path, _: &[u8]) -> anyhow::Result<Vec<u8>> {
    anyhow::bail!("Remembered access is unavailable")
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn protect_secret(_: &Path, _: &[u8]) -> anyhow::Result<Vec<u8>> {
    anyhow::bail!("Remembered access is unavailable")
}

fn store(path: &Path, grant: &Grant) -> anyhow::Result<()> {
    let mut plain = serde_json::to_vec(grant)?;
    let protected = protect_secret(&grant.profile, &plain);
    plain.fill(0);
    let protected = protected?;
    anyhow::ensure!(protected.len() <= 8192, "Session envelope too large");
    let parent = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Missing session directory"))?;
    std::fs::create_dir_all(parent)?;
    use std::io::Write;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(&protected)?;
    file.as_file().sync_all()?;
    crate::files::persist_replacing(file, path, || Ok(()))?;
    Ok(())
}
#[cfg(windows)]
mod platform {
    use std::ffi::c_void;
    #[repr(C)]
    struct Blob {
        len: u32,
        data: *mut u8,
    }
    #[link(name = "crypt32")]
    unsafe extern "system" {
        fn CryptProtectData(
            input: *const Blob,
            description: *const u16,
            entropy: *const Blob,
            reserved: *const c_void,
            prompt: *const c_void,
            flags: u32,
            output: *mut Blob,
        ) -> i32;
        fn CryptUnprotectData(
            input: *const Blob,
            description: *mut *mut u16,
            entropy: *const Blob,
            reserved: *const c_void,
            prompt: *const c_void,
            flags: u32,
            output: *mut Blob,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
    }
    pub(super) fn protect(bytes: &[u8]) -> anyhow::Result<Vec<u8>> {
        transform(bytes, true)
    }
    pub(super) fn unprotect(bytes: &[u8]) -> anyhow::Result<Vec<u8>> {
        transform(bytes, false)
    }
    fn transform(bytes: &[u8], protect: bool) -> anyhow::Result<Vec<u8>> {
        let input = Blob {
            len: u32::try_from(bytes.len())?,
            data: bytes.as_ptr().cast_mut(),
        };
        let mut output = Blob {
            len: 0,
            data: std::ptr::null_mut(),
        };
        // DPAPI authenticates the envelope and binds it to the current Windows
        // user; UI_FORBIDDEN prevents unexpected OS prompts on the worker.
        let ok = unsafe {
            if protect {
                CryptProtectData(
                    &input,
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    1,
                    &mut output,
                )
            } else {
                CryptUnprotectData(
                    &input,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    1,
                    &mut output,
                )
            }
        };
        anyhow::ensure!(ok != 0, "DPAPI: {}", std::io::Error::last_os_error());
        let valid = !output.data.is_null() && output.len <= 65536;
        let result = if valid {
            Ok(unsafe { std::slice::from_raw_parts(output.data, output.len as usize) }.to_vec())
        } else {
            Err(anyhow::anyhow!("Invalid DPAPI output"))
        };
        if !output.data.is_null() {
            unsafe {
                std::ptr::write_bytes(output.data, 0, output.len as usize);
                LocalFree(output.data.cast());
            }
        }
        result
    }
}
#[cfg(all(test, windows))]
pub(crate) fn save_test_grant(settings: &Path, config: &PrivacyConfig, age_seconds: u64) {
    let profile = settings.parent().unwrap();
    std::fs::create_dir_all(profile).unwrap();
    let profile = profile.canonicalize().unwrap();
    let issued = now() - age_seconds;
    let grant = Grant {
        version: GRANT_VERSION,
        issued,
        expires: issued + u64::from(config.session_minutes) * 60,
        profile: profile.clone(),
        binding: binding(config),
        minutes: config.session_minutes,
    };
    store(&profile.join("session"), &grant).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    use std::time::{Duration, Instant};
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn credential_envelope_requires_the_exact_local_marker() {
        let marker = [17; 32];
        let stored = [marker.as_slice(), b"private grant"].concat();
        assert_eq!(
            match_ticket(stored.clone(), &marker).unwrap(),
            b"private grant"
        );
        assert!(match_ticket(stored.clone(), &[18; 32]).is_err());
        assert!(match_ticket(stored, &marker[..31]).is_err());
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    #[ignore = "requires an isolated, unlocked system credential store"]
    fn native_credential_store_round_trips_revokes_and_rejects_expired_grants() {
        #[cfg(target_os = "linux")]
        let isolation_flag = "ATOMIMAGEVIEWER_TEST_ISOLATED_SECRET_SERVICE";
        #[cfg(target_os = "macos")]
        let isolation_flag = "ATOMIMAGEVIEWER_TEST_ISOLATED_KEYCHAIN";
        assert_eq!(std::env::var(isolation_flag).as_deref(), Ok("1"));
        let temporary = tempfile::tempdir().unwrap();
        let profile = temporary.path().canonicalize().unwrap();
        let config = config(2);
        let path = profile.join("session");
        let issued = now();
        let mut grant = grant(&config, &profile, issued);
        store(&path, &grant).unwrap();
        let marker = std::fs::read(&path).unwrap();
        assert_eq!(marker.len(), 32);
        assert!(load(&path, &profile, &config).unwrap().is_some());
        remove(&path).unwrap();
        assert!(!path.exists());
        assert!(credentials::read(&account(&profile)).unwrap().is_none());

        std::fs::write(&path, &marker).unwrap();
        assert!(load(&path, &profile, &config).is_err());
        assert!(!path.exists());

        grant.issued = issued - 121;
        grant.expires = issued - 1;
        store(&path, &grant).unwrap();
        assert!(load(&path, &profile, &config).is_err());
        assert!(!path.exists());
        credentials::remove(&account(&profile)).unwrap();

        grant.issued = issued;
        grant.expires = issued + 120;
        store(&path, &grant).unwrap();
        let marker = std::fs::read(&path).unwrap();

        #[cfg(target_os = "linux")]
        {
            use secret_service::{EncryptionType, blocking::SecretService};

            let service = SecretService::connect(EncryptionType::Dh).unwrap();
            let collection = service.get_default_collection().unwrap();
            collection.lock().unwrap();
            assert!(collection.is_locked().unwrap());
        }
        #[cfg(target_os = "macos")]
        {
            assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
            let root = PathBuf::from(std::env::var_os("RUNNER_TEMP").unwrap())
                .canonicalize()
                .unwrap();
            let keychain =
                PathBuf::from(std::env::var_os("ATOMIMAGEVIEWER_TEST_KEYCHAIN").unwrap())
                    .canonicalize()
                    .unwrap();
            assert!(keychain.starts_with(root));
            assert_eq!(keychain.file_name().unwrap(), "session.keychain-db");
            eprintln!("Locking the disposable Keychain");
            assert!(
                std::process::Command::new("/usr/bin/security")
                    .arg("lock-keychain")
                    .arg(keychain)
                    .status()
                    .unwrap()
                    .success()
            );
        }

        eprintln!("Reading session grant with the credential store locked");
        assert!(!matches!(
            credentials::read(&account(&profile)),
            Ok(Some(_))
        ));
        assert!(load(&path, &profile, &config).is_err());
        assert!(!path.exists());
        std::fs::write(&path, marker).unwrap();
        eprintln!("Revoking session grant with the credential store locked");
        remove(&path).unwrap();
        assert!(!path.exists());
    }

    fn config(minutes: u32) -> PrivacyConfig {
        PrivacyConfig {
            pin_hash: Some("synthetic-binding-only".into()),
            session_minutes: minutes,
            ..Default::default()
        }
    }
    fn grant(config: &PrivacyConfig, profile: &Path, issued: u64) -> Grant {
        Grant {
            version: GRANT_VERSION,
            issued,
            expires: issued + u64::from(config.session_minutes) * 60,
            profile: profile.to_owned(),
            binding: binding(config),
            minutes: config.session_minutes,
        }
    }
    #[cfg(windows)]
    fn restored(manager: &mut Manager) -> bool {
        let limit = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(value) = manager.poll() {
                return value;
            }
            assert!(Instant::now() < limit, "session worker did not reply");
            std::thread::yield_now();
        }
    }
    #[test]
    fn grant_rejects_expiry_rollback_wrong_profile_policy_and_invalid_durations() {
        let cfg = config(2);
        let profile = Path::new("fixture-profile");
        let token = grant(&cfg, profile, 1000);
        assert!(token.valid(&cfg, profile, 1000));
        assert!(token.valid(&cfg, profile, 1119));
        for time in [999, 1120, u64::MAX] {
            assert!(!token.valid(&cfg, profile, time));
        }
        assert!(!token.valid(&cfg, Path::new("another-profile"), 1000));
        let mut changed = cfg.clone();
        changed.pin_hash = Some("changed".into());
        assert!(!token.valid(&changed, profile, 1000));
        changed = cfg.clone();
        changed.protected_folders.push("another-folder".into());
        assert!(!token.valid(&changed, profile, 1000));
        for minutes in [0, 1, 3, 1441, u32::MAX] {
            assert!(!enabled(&config(minutes)));
        }
        assert!(!enabled(&PrivacyConfig::default()));
        let mut changed = token.clone();
        changed.expires += 1;
        assert!(!changed.valid(&cfg, profile, 1000));
        changed = token.clone();
        changed.version = 1;
        assert!(!changed.valid(&cfg, profile, 1000));
        for (minutes, _) in DURATIONS {
            let cfg = config(minutes);
            assert!(grant(&cfg, profile, 1000).valid(&cfg, profile, 1000));
        }
    }
    #[cfg(windows)]
    #[test]
    fn dpapi_roundtrip_is_opaque_and_rejects_corruption_and_config_changes() {
        let temp = tempfile::tempdir().unwrap();
        let profile = temp.path().canonicalize().unwrap();
        let path = profile.join("session");
        let cfg = config(5);
        let token = grant(&cfg, &profile, now());
        store(&path, &token).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert!(
            !bytes
                .windows(b"synthetic-binding-only".len())
                .any(|w| w == b"synthetic-binding-only")
        );
        assert!(!bytes.windows(b"issued".len()).any(|w| w == b"issued"));
        assert!(load(&path, &profile, &cfg).unwrap().is_some());
        let mut corrupt = bytes;
        let i = corrupt.len() / 2;
        corrupt[i] ^= 0x80;
        std::fs::write(&path, corrupt).unwrap();
        assert!(load(&path, &profile, &cfg).is_err());
        assert!(!path.exists());
        store(&path, &token).unwrap();
        assert!(load(&path, &profile, &config(10)).is_err());
        store(&path, &grant(&cfg, &profile, now() - 301)).unwrap();
        assert!(load(&path, &profile, &cfg).is_err());
        std::fs::write(&path, vec![1; 8193]).unwrap();
        assert!(load(&path, &profile, &cfg).is_err());
        // Many folders no longer inflate the encrypted session envelope.
        let mut many = cfg.clone();
        many.protected_folders = (0..10000)
            .map(|i| PathBuf::from(format!("C:/Synthetic/{i:06}")))
            .collect();
        store(&path, &grant(&many, &profile, now())).unwrap();
        assert!(std::fs::metadata(&path).unwrap().len() < 8192);
        assert!(load(&path, &profile, &many).unwrap().is_some());
    }
    #[cfg(windows)]
    #[test]
    fn manager_creates_and_renews_the_grant_only_at_close() {
        let temp = tempfile::tempdir().unwrap();
        let settings = temp.path().join("new-profile/config/settings.json");
        let ctx = egui::Context::default();
        let cfg = config(10);
        {
            let mut manager = Manager::new(&settings, &cfg, &ctx);
            assert!(!restored(&mut manager));
            manager.authenticated(&cfg);
        }
        let path = settings.parent().unwrap().join("session");
        assert!(!path.exists(), "unlock alone must not create a grant");
        {
            let mut manager = Manager::new(&settings, &cfg, &ctx);
            assert!(!restored(&mut manager));
            manager.authenticated(&cfg);
            manager.remember_at_close();
        } // The worker also creates the directory of a new profile on close.
        let profile = path.parent().unwrap().canonicalize().unwrap();
        assert!(load(&path, &profile, &cfg).unwrap().is_some());
        store(&path, &grant(&cfg, &profile, now() - 300)).unwrap();
        let before_close = now();
        {
            let mut manager = Manager::new(&settings, &cfg, &ctx);
            assert!(restored(&mut manager));
            manager.configure(&config(2));
            manager.remember_at_close();
        }
        let renewed = load(&path, &profile, &config(2)).unwrap().unwrap();
        assert!(renewed.issued >= before_close);
        assert_eq!(renewed.expires, renewed.issued + 120);
        {
            let mut manager = Manager::new(&settings, &config(2), &ctx);
            assert!(restored(&mut manager));
            manager.revoke();
            assert!(!manager.restoring());
            manager.remember_at_close();
        }
        assert!(!path.exists());
        let mut manager = Manager::new(&settings, &config(2), &ctx);
        assert!(!restored(&mut manager));
    }
    #[test]
    fn changing_access_rules_requires_fresh_verification_before_remembering() {
        let temp = tempfile::tempdir().unwrap();
        let settings = temp.path().join("settings.json");
        let ctx = egui::Context::default();
        let cfg = config(10);
        let mut manager = Manager::new(&settings, &PrivacyConfig::default(), &ctx);
        manager.authenticated(&cfg);
        assert!(!manager.external_config(&config(5)));
        assert!(manager.can_persist);
        let mut changed = cfg;
        changed.protected_folders.push("C:/NewPrivate".into());
        manager.configure(&changed);
        assert!(!manager.can_persist);
        changed.session_minutes = 2;
        manager.configure(&changed);
        assert!(!manager.can_persist);
        manager.authenticated(&changed);
        assert!(manager.can_persist);
        assert!(manager.external_config(&config(2)));
        assert!(!manager.can_persist);
    }
    #[cfg(windows)]
    #[test]
    fn revocation_failure_is_reported_and_stale_restore_cannot_unlock() {
        use std::os::windows::fs::OpenOptionsExt;
        let temp = tempfile::tempdir().unwrap();
        let settings = temp.path().join("settings.json");
        let path = temp.path().join("session");
        let cfg = config(2);
        let ctx = egui::Context::default();
        {
            let mut manager = Manager::new(&settings, &cfg, &ctx);
            let _ = restored(&mut manager);
            manager.authenticated(&cfg);
            manager.remember_at_close();
        }
        let locked = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        {
            let mut manager = Manager::new(&settings, &cfg, &ctx);
            manager.revoke();
            let limit = Instant::now() + Duration::from_secs(5);
            while manager.error().is_none() {
                assert_ne!(manager.poll(), Some(true));
                assert!(Instant::now() < limit);
                std::thread::yield_now();
            }
            assert!(!manager.restoring());
        }
        drop(locked);
        {
            let mut manager = Manager::new(&settings, &cfg, &ctx);
            manager.revoke();
        }
        assert!(!path.exists());
    }
}
