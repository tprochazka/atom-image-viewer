use crate::localization::{format as trf, text as tr};
use crate::{files::rename_no_replace, privacy::PrivacySnapshot};
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, RwLock,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

pub enum Command {
    Delete {
        path: PathBuf,
        permanent: bool,
    },
    DeleteExpected {
        path: PathBuf,
        permanent: bool,
        expected: crate::crop::SourceIdentity,
    },
    ConfirmPermanent(FallbackRequest),
    Undo(u64),
    Shutdown,
}
#[derive(Debug)]
pub enum Event {
    ConfirmPermanent {
        request: FallbackRequest,
        restored_id: Option<u64>,
    },
    Staged {
        id: u64,
        path: PathBuf,
        permanent: bool,
        recycle_unavailable: bool,
        expires: Instant,
    },
    Restored {
        id: u64,
        path: PathBuf,
    },
    Committed {
        id: u64,
        path: PathBuf,
    },
    Error {
        id: Option<u64>,
        path: PathBuf,
        message: String,
        restored: bool,
    },
}
#[derive(Debug)]
pub struct FallbackRequest {
    pub path: PathBuf,
    pub source: Option<String>,
    fingerprint: Fingerprint,
}

pub struct Worker {
    pub tx: Sender<Command>,
    pub rx: Receiver<Event>,
    thread: Option<thread::JoinHandle<()>>,
}
#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    id: u64,
    original: PathBuf,
    staged: PathBuf,
    permanent: bool,
    #[serde(default)]
    fingerprint: Option<Fingerprint>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Fingerprint {
    len: u64,
    seconds: u64,
    nanos: u32,
    #[serde(default)]
    file_id: Option<(u64, u64)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    content: Option<[u8; 32]>,
}
fn fingerprint(path: &Path, with_content: bool) -> anyhow::Result<Fingerprint> {
    use blake2::{Blake2s256, Digest};
    use std::io::Read;

    let mut file = fs::File::open(path)?;
    let mut identity = fingerprint_of_file(&file)?;
    if with_content {
        let mut digest = Blake2s256::new();
        let mut buffer = [0; 64 * 1024];
        let mut total = 0;
        loop {
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            total += count as u64;
            anyhow::ensure!(total <= identity.len, tr("the-staged-photo-has-changed"));
            digest.update(&buffer[..count]);
        }
        anyhow::ensure!(
            total == identity.len && fingerprint_of_file(&file)? == identity,
            tr("the-staged-photo-has-changed")
        );
        identity.content = Some(digest.finalize().into());
    }
    Ok(identity)
}

fn fingerprint_of_file(file: &fs::File) -> anyhow::Result<Fingerprint> {
    let meta = file.metadata()?;
    let modified = meta.modified()?.duration_since(std::time::UNIX_EPOCH)?;
    Ok(Fingerprint {
        len: meta.len(),
        seconds: modified.as_secs(),
        nanos: modified.subsec_nanos(),
        file_id: stable_file_id(file, &meta),
        content: None,
    })
}

#[cfg(windows)]
pub(crate) fn stable_file_id(file: &fs::File, _: &fs::Metadata) -> Option<(u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::{
        Foundation::HANDLE,
        Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle},
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // The handle remains owned by the open File for the duration of the query.
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }.ok()?;
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    (index != 0).then_some((u64::from(info.dwVolumeSerialNumber), index))
}

#[cfg(unix)]
fn stable_file_id(_: &fs::File, meta: &fs::Metadata) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    Some((meta.dev(), meta.ino()))
}

#[cfg(not(any(windows, unix)))]
fn stable_file_id(_: &fs::File, _: &fs::Metadata) -> Option<(u64, u64)> {
    None
}

impl Fingerprint {
    fn matches(&self, path: &Path) -> bool {
        fingerprint(path, self.content.is_some()).is_ok_and(|current| self.matches_file(&current))
    }

    fn matches_file(&self, current: &Self) -> bool {
        self.len == current.len
            && if let Some(content) = self.content {
                // A server can report a different mtime after remounting.
                // The digest still identifies the actual bytes.
                current.content == Some(content)
            } else {
                self.seconds == current.seconds
                    && self.nanos == current.nanos
                    && self.file_id.is_none_or(|id| current.file_id == Some(id))
            }
    }
}

fn verify_staged(entry: &Entry) -> anyhow::Result<()> {
    // A valid journal path alone does not prove that the queued photo is there.
    anyhow::ensure!(
        entry
            .fingerprint
            .as_ref()
            .is_some_and(|expected| expected.matches(&entry.staged)),
        tr("the-staged-photo-does-not-match-the-deletion")
    );
    Ok(())
}

#[cfg(windows)]
fn verified_staged_file(entry: &Entry) -> anyhow::Result<fs::File> {
    let file = crate::file_mutation_windows::open(&entry.staged)?;
    let current = fingerprint_of_file(&file)?;
    anyhow::ensure!(
        entry
            .fingerprint
            .as_ref()
            .is_some_and(|expected| expected.matches_file(&current)),
        tr("the-staged-photo-has-changed")
    );
    Ok(file)
}

fn rename_for_deletion(entry: &Entry, from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    if entry
        .fingerprint
        .as_ref()
        .is_some_and(|fingerprint| fingerprint.content.is_some())
        && crate::files::macos_volume_needs_copy(from)?
    {
        // The content fingerprint still identifies the staged copy after the
        // volume assigns it a new file ID.
        return crate::files::relocate_for_move(from, to, true);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = entry;
    rename_no_replace(from, to)
}

fn restore_staged(entry: &Entry) -> anyhow::Result<()> {
    #[cfg(windows)]
    {
        // Reuse the checked handle so an intervening path replacement cannot
        // select a different photograph for the same undo operation.
        crate::file_mutation_windows::rename_no_replace(
            verified_staged_file(entry)?,
            &entry.original,
        )
    }
    #[cfg(not(windows))]
    {
        verify_staged(entry)?;
        rename_for_deletion(entry, &entry.staged, &entry.original)?;
        Ok(())
    }
}

#[cfg(windows)]
fn remove_staged(entry: &Entry) -> anyhow::Result<()> {
    crate::file_mutation_windows::remove(verified_staged_file(entry)?)
}

#[cfg(not(windows))]
fn remove_staged(entry: &Entry) -> anyhow::Result<()> {
    verify_staged(entry)?;
    fs::remove_file(&entry.staged)?;
    Ok(())
}
struct Pending {
    entry: Entry,
    recycle_fallback: bool,
    ask_before_fallback: bool,
    expires: Instant,
}
struct FallbackPrompt {
    restored_id: Option<u64>,
}

type LocationValidator = Box<dyn Fn(&Path) -> anyhow::Result<bool> + Send>;
type Recycler = Box<dyn FnMut(&Path) -> anyhow::Result<()> + Send>;

impl Worker {
    pub fn shutdown(&mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = self.tx.send(Command::Shutdown);
            let _ = thread.join();
        }
    }
    pub fn new(
        ctx: egui::Context,
        policy: Arc<RwLock<PrivacySnapshot>>,
        state_dir: PathBuf,
    ) -> Self {
        Self::start(ctx, policy, state_dir, Box::new(recycle))
    }
    pub(crate) fn inactive() -> Self {
        let (tx, _) = mpsc::channel();
        let (_, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            thread: None,
        }
    }

    fn start(
        ctx: egui::Context,
        policy: Arc<RwLock<PrivacySnapshot>>,
        state_dir: PathBuf,
        recycler: Recycler,
    ) -> Self {
        let (tx, commands) = mpsc::channel();
        let (events, rx) = mpsc::channel();
        let thread = thread::spawn(move || {
            Actor::new(ctx, policy, state_dir, events, recycler).run(commands)
        });
        Self {
            tx,
            rx,
            thread: Some(thread),
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn recycle(_path: &Path) -> anyhow::Result<()> {
    anyhow::bail!(tr("a-safe-move-to-the-recycle-bin-is"))
}

#[cfg(windows)]
fn source_key(path: &Path) -> Option<String> {
    crate::deletion_windows::source_key(path)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn source_key(path: &Path) -> Option<String> {
    crate::network_mounts::Mounts::read().deletion_source(path)
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn source_key(_path: &Path) -> Option<String> {
    None
}

#[cfg(windows)]
fn recycle(path: &Path) -> anyhow::Result<()> {
    crate::deletion_windows::recycle(path)
}
#[cfg(windows)]
fn validate_recycle_location(path: &Path) -> anyhow::Result<bool> {
    crate::deletion_windows::validate_location(path)
}
#[derive(Debug)]
struct RecycleUnavailable;

impl std::fmt::Display for RecycleUnavailable {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(tr("a-safe-move-to-the-recycle-bin-is"))
    }
}
impl std::error::Error for RecycleUnavailable {}

pub(crate) const fn available() -> bool {
    cfg!(any(windows, target_os = "linux", target_os = "macos"))
}

#[cfg(target_os = "linux")]
fn recycle(path: &Path) -> anyhow::Result<()> {
    use gio::prelude::*;

    gio::File::for_path(path)
        .trash(None::<&gio::Cancellable>)
        .map_err(|error| {
            if error.matches(gio::IOErrorEnum::NotSupported) {
                RecycleUnavailable.into()
            } else {
                anyhow::anyhow!(tr("a-safe-move-to-the-recycle-bin-is"))
            }
        })
}

#[cfg(target_os = "linux")]
fn validate_recycle_location(path: &Path) -> anyhow::Result<bool> {
    use gio::prelude::*;

    const CAN_TRASH: &str = "access::can-trash";
    let info = gio::File::for_path(path)
        .query_info(
            CAN_TRASH,
            gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
            None::<&gio::Cancellable>,
        )
        .map_err(|_| anyhow::anyhow!(tr("a-safe-move-to-the-recycle-bin-is")))?;
    // Only an explicit result permits a permanent fallback. An unknown
    // attribute or failed query defers deletion rather than losing data.
    anyhow::ensure!(
        info.has_attribute(CAN_TRASH),
        tr("a-safe-move-to-the-recycle-bin-is")
    );
    Ok(info.boolean(CAN_TRASH))
}

#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "macos")]
use macos::{recycle, validate_recycle_location};

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn validate_recycle_location(_path: &Path) -> anyhow::Result<bool> {
    Ok(false)
}

struct Actor {
    ctx: egui::Context,
    policy: Arc<RwLock<PrivacySnapshot>>,
    journal: PathBuf,
    session_dir: PathBuf,
    session_lock: Option<fs::File>,
    entries: Vec<Entry>,
    pending: Vec<Pending>,
    next: u64,
    events: Sender<Event>,
    recycler: Recycler,
    location_validator: LocationValidator,
    ready: bool,
}
impl Actor {
    fn new(
        ctx: egui::Context,
        policy: Arc<RwLock<PrivacySnapshot>>,
        dir: PathBuf,
        events: Sender<Event>,
        recycler: Recycler,
    ) -> Self {
        Self {
            ctx,
            policy,
            journal: PathBuf::new(),
            session_dir: dir.join("deletions"),
            session_lock: None,
            entries: vec![],
            pending: vec![],
            next: 1,
            events,
            recycler,
            location_validator: Box::new(validate_recycle_location),
            ready: false,
        }
    }
    fn send(&self, event: Event) {
        let _ = self.events.send(event);
        self.ctx.request_repaint();
    }
    fn error(&self, id: Option<u64>, path: PathBuf, err: impl std::fmt::Display, restored: bool) {
        self.send(Event::Error {
            id,
            path,
            message: err.to_string(),
            restored,
        });
    }
    fn save(&self) -> anyhow::Result<()> {
        let parent = self
            .journal
            .parent()
            .ok_or_else(|| anyhow::anyhow!(tr("the-deletion-record-folder-is-missing")))?;
        fs::create_dir_all(parent)?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer(&mut tmp, &self.entries)?;
        tmp.flush()?;
        tmp.as_file().sync_all()?;
        tmp.persist(&self.journal).map_err(|e| e.error)?;
        Ok(())
    }
    fn forget(&mut self, id: u64) -> anyhow::Result<()> {
        let old = self.entries.clone();
        self.entries.retain(|e| e.id != id);
        if let Err(e) = self.save() {
            self.entries = old;
            return Err(e);
        }
        Ok(())
    }
    fn ensure_session(&mut self) -> anyhow::Result<()> {
        if self.session_lock.is_some() {
            return Ok(());
        }
        let (journal, session_lock) = loop {
            let name = format!("{:032x}", rand::random::<u128>());
            let lock_path = self.session_dir.join(format!("{name}.lock"));
            match fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(lock_path)
            {
                Ok(file) => {
                    file.try_lock()?;
                    break (self.session_dir.join(format!("{name}.json")), file);
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        };
        self.session_lock = Some(session_lock);
        self.journal = journal;
        Ok(())
    }

    fn recover(&mut self) -> anyhow::Result<()> {
        fs::create_dir_all(&self.session_dir)?;
        for item in fs::read_dir(&self.session_dir)? {
            let path = item?.path();
            if path.extension().and_then(|x| x.to_str()) != Some("json") {
                continue;
            }
            let lock_path = path.with_extension("lock");
            let lock = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(&lock_path);
            let lock = match lock {
                Ok(lock) => lock,
                Err(error) => {
                    self.error(None, path, error, false);
                    continue;
                }
            };
            if lock.try_lock().is_err() {
                continue;
            }
            self.journal = path.clone();
            self.entries.clear();
            // A corrupt old journal must not block other recoveries or be
            // mistaken for an empty one and removed.
            let clear = match self.recover_one() {
                Ok(()) => self.entries.is_empty() && fs::remove_file(&path).is_ok(),
                Err(error) => {
                    self.error(None, path, error, false);
                    false
                }
            };
            let _ = lock.unlock();
            drop(lock);
            if clear {
                let _ = fs::remove_file(lock_path);
            }
        }
        self.journal.clear();
        self.entries.clear();
        Ok(())
    }
    fn recover_one(&mut self) -> anyhow::Result<()> {
        match fs::read(&self.journal) {
            Ok(data) => self.entries = serde_json::from_slice(&data)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        self.next = self
            .entries
            .iter()
            .map(|e| e.id)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        for entry in self.entries.clone() {
            if let Err(e) = validate_entry(&entry) {
                self.error(Some(entry.id), entry.original, e, false);
                continue;
            }
            let staged_exists = match entry.staged.try_exists() {
                Ok(exists) => exists,
                Err(error) => {
                    self.error(Some(entry.id), entry.original, error, false);
                    continue;
                }
            };
            let original_exists = if staged_exists {
                false
            } else {
                match entry.original.try_exists() {
                    Ok(exists) => exists,
                    Err(error) => {
                        self.error(Some(entry.id), entry.original, error, false);
                        continue;
                    }
                }
            };
            if staged_exists {
                if let Err(error) = verify_staged(&entry) {
                    self.error(Some(entry.id), entry.original, error, false);
                    continue;
                }
                match restore_staged(&entry) {
                    Ok(()) => {
                        if let Err(e) = self.forget(entry.id) {
                            self.error(Some(entry.id), entry.original.clone(), e, true);
                        }
                        self.send(Event::Restored {
                            id: entry.id,
                            path: entry.original,
                        });
                    }
                    Err(e) => self.error(Some(entry.id), entry.original, e, false),
                }
            } else if original_exists {
                let matches = entry
                    .fingerprint
                    .as_ref()
                    .is_some_and(|expected| expected.matches(&entry.original));
                if matches {
                    if let Err(e) = self.forget(entry.id) {
                        self.error(Some(entry.id), entry.original.clone(), e, true);
                    }
                    self.send(Event::Restored {
                        id: entry.id,
                        path: entry.original,
                    });
                } else {
                    self.error(
                        Some(entry.id),
                        entry.original,
                        tr("the-original-file-does-not-match-the-deletion"),
                        false,
                    );
                }
            } else if entry
                .fingerprint
                .as_ref()
                .is_none_or(|fingerprint| fingerprint.content.is_none())
            {
                // Both paths being absent on an unplugged or offline volume
                // is not proof of deletion. Keep its journal for the next start.
                if let Err(e) = self.forget(entry.id) {
                    self.error(Some(entry.id), entry.original.clone(), e, false);
                }
                self.send(Event::Committed {
                    id: entry.id,
                    path: entry.original,
                });
            }
        }
        Ok(())
    }
    fn run(mut self, commands: Receiver<Command>) {
        match self.recover() {
            Ok(()) => self.ready = true,
            Err(e) => self.error(None, self.journal.clone(), e, false),
        }
        loop {
            let timeout = self
                .pending
                .iter()
                .map(|p| p.expires.saturating_duration_since(Instant::now()))
                .min()
                .unwrap_or(Duration::from_secs(3600));
            match commands.recv_timeout(timeout) {
                Ok(Command::Delete { path, permanent }) => {
                    if let Err(error) = self.try_stage_with_policy(
                        &path,
                        permanent,
                        None,
                        None,
                        Some(FallbackPrompt { restored_id: None }),
                    ) {
                        self.error(None, path, error, false);
                    }
                }
                Ok(Command::DeleteExpected {
                    path,
                    permanent,
                    expected,
                }) => {
                    crate::support_log::record(crate::support_log::Level::Info, "Delete", || {
                        "delete_worker_stage_started".into()
                    });
                    let _timing = crate::startup_profile::span("delete_worker_stage");
                    if let Err(error) = self.try_stage_with_policy(
                        &path,
                        permanent,
                        None,
                        Some(&expected),
                        Some(FallbackPrompt { restored_id: None }),
                    ) {
                        self.error(None, path, error, false);
                    }
                }
                Ok(Command::ConfirmPermanent(request)) => {
                    let result = if request.source.is_some()
                        && source_key(&request.path) != request.source
                    {
                        Err(anyhow::anyhow!(tr("the-restored-file-has-changed")))
                    } else {
                        self.try_stage_with_policy(
                            &request.path,
                            false,
                            Some(&request.fingerprint),
                            None,
                            None,
                        )
                    };
                    if let Err(error) = result {
                        self.error(None, request.path, error, false);
                    }
                }
                Ok(Command::Undo(id)) => self.undo(id),
                Err(RecvTimeoutError::Timeout) => {}
                Ok(Command::Shutdown) => {
                    // An explicit delete may finish on close. A permanent
                    // fallback still owes the user its full Undo window.
                    let accepted = self
                        .pending
                        .iter()
                        .filter(|p| !p.recycle_fallback || p.expires <= Instant::now())
                        .map(|p| p.entry.id)
                        .collect::<Vec<_>>();
                    for id in accepted {
                        self.commit(id);
                    }
                    // Restore unfinished fallbacks, including those just
                    // restaged by an unsuccessful attempt to use the Trash.
                    for id in self.pending.iter().map(|p| p.entry.id).collect::<Vec<_>>() {
                        self.restore(id);
                    }
                    break;
                }
                Err(RecvTimeoutError::Disconnected) => {
                    for id in self.pending.iter().map(|p| p.entry.id).collect::<Vec<_>>() {
                        self.restore(id);
                    }
                    break;
                }
            }
            for id in self
                .pending
                .iter()
                .filter(|p| p.expires <= Instant::now())
                .map(|p| p.entry.id)
                .collect::<Vec<_>>()
            {
                self.commit(id);
            }
        }
    }
    fn allowed(&self, path: &Path) -> bool {
        crate::privacy::allows_worker(&self.policy, path)
    }
    #[cfg(test)]
    fn try_stage(&mut self, path: &Path, permanent: bool) -> anyhow::Result<()> {
        self.try_stage_with_fallback(path, permanent, None, None)
    }
    #[cfg(test)]
    fn try_stage_with_fallback(
        &mut self,
        path: &Path,
        permanent: bool,
        expected_fingerprint: Option<&Fingerprint>,
        expected_source: Option<&crate::crop::SourceIdentity>,
    ) -> anyhow::Result<()> {
        self.try_stage_with_policy(path, permanent, expected_fingerprint, expected_source, None)
    }
    fn try_stage_with_policy(
        &mut self,
        path: &Path,
        permanent: bool,
        expected_fingerprint: Option<&Fingerprint>,
        expected_source: Option<&crate::crop::SourceIdentity>,
        fallback_prompt: Option<FallbackPrompt>,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(self.ready, tr("could-not-read-the-deletion-record"));
        anyhow::ensure!(self.allowed(path), tr("the-file-is-protected"));
        let meta = fs::symlink_metadata(path)?;
        anyhow::ensure!(
            meta.is_file() && !meta.file_type().is_symlink(),
            tr("cannot-delete-a-link-or-folder")
        );
        if let Some(expected) = expected_source {
            anyhow::ensure!(
                crate::crop::SourceIdentity::from_metadata(&meta) == *expected,
                tr("the-source-photo-has-changed-deletion-was-cancelled")
            );
        }
        reject_reparse(path)?;
        let original = path.canonicalize()?;
        let recycle_unavailable = !permanent
            && (expected_fingerprint.is_some() || !(self.location_validator)(&original)?);
        let permanent = permanent || recycle_unavailable;
        // SSHFS can change an inode when staging a path. Remounting can
        // also change a file ID, so use contents where IDs are not durable.
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let with_content = crate::network_mounts::Mounts::read().needs_content_identity(&original);
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        let with_content = false;
        let fingerprint = fingerprint(&original, with_content)?;
        if let Some(expected) = expected_fingerprint {
            anyhow::ensure!(
                expected.matches(&original),
                tr("the-restored-file-has-changed")
            );
        }
        anyhow::ensure!(
            self.allowed(path) && self.allowed(&original),
            tr("the-file-is-protected")
        );
        if recycle_unavailable && let Some(FallbackPrompt { restored_id }) = &fallback_prompt {
            let source = source_key(&original);
            self.send(Event::ConfirmPermanent {
                request: FallbackRequest {
                    path: original,
                    source,
                    fingerprint,
                },
                restored_id: *restored_id,
            });
            return Ok(());
        }
        let parent = original
            .parent()
            .ok_or_else(|| anyhow::anyhow!(tr("the-file-s-parent-folder-is-missing")))?;
        let staged = parent.join(format!(
            ".{}-delete-{:032x}.pending",
            crate::identity::PHOTO_FILE_NAMESPACE,
            rand::random::<u128>()
        ));
        let id = self.next;
        self.next = self
            .next
            .checked_add(1)
            .ok_or_else(|| anyhow::anyhow!(tr("no-deletion-ids-remain")))?;
        let entry = Entry {
            id,
            original: original.clone(),
            staged: staged.clone(),
            permanent,
            fingerprint: Some(fingerprint),
        };
        // Opening and closing a viewer without deleting anything needs no
        // journal or lock for a new session.
        self.ensure_session()?;
        self.entries.push(entry.clone());
        if let Err(e) = self.save() {
            self.entries.pop();
            return Err(e);
        }
        if !self.allowed(&original) || !self.allowed(&staged) {
            self.forget(id)?;
            anyhow::bail!(tr("the-file-is-protected"));
        }
        if !entry
            .fingerprint
            .as_ref()
            .is_some_and(|expected| expected.matches(&original))
        {
            self.forget(id)?;
            anyhow::bail!(tr("the-source-photo-changed-in-the-meantime"));
        }
        if let Some(expected) = expected_source {
            let current = fs::symlink_metadata(&original).ok();
            if current.as_ref().is_none_or(|meta| {
                !meta.is_file()
                    || meta.file_type().is_symlink()
                    || crate::crop::SourceIdentity::from_metadata(meta) != *expected
            }) {
                self.forget(id)?;
                anyhow::bail!(tr("the-source-photo-has-changed-deletion-was-cancelled"));
            }
        }
        if let Err(e) = rename_for_deletion(&entry, &original, &staged) {
            // If a non-atomic relocation left a copy, retain the receipt so
            // recovery can inspect it without deleting either path.
            #[cfg(target_os = "macos")]
            if entry
                .fingerprint
                .as_ref()
                .is_some_and(|f| f.content.is_some())
                && !matches!(staged.try_exists(), Ok(false))
            {
                return Err(e.into());
            }
            self.forget(id)?;
            return Err(e.into());
        }
        if !self.allowed(&original) || !self.allowed(&staged) {
            match restore_staged(&entry) {
                Ok(()) => {
                    self.forget(id)?;
                }
                Err(e) => anyhow::bail!(trf(
                    "the-file-is-protected-and-could-not-be",
                    &[("e", (e).to_string())]
                )),
            }
            anyhow::bail!(tr("the-file-is-protected"));
        }
        let expires =
            Instant::now() + Duration::from_secs(if recycle_unavailable { 30 } else { 10 });
        self.pending.push(Pending {
            entry,
            expires,
            recycle_fallback: recycle_unavailable,
            ask_before_fallback: fallback_prompt.is_some(),
        });
        self.send(Event::Staged {
            id,
            path: original,
            permanent,
            recycle_unavailable,
            expires,
        });
        Ok(())
    }
    fn undo(&mut self, id: u64) {
        let Some(entry) = self
            .pending
            .iter()
            .find(|p| p.entry.id == id)
            .map(|p| p.entry.clone())
        else {
            return;
        };
        if !self.allowed(&entry.original) || !self.allowed(&entry.staged) {
            self.error(Some(id), entry.original, tr("the-file-is-protected"), false);
            return;
        }
        self.restore(id);
    }
    fn restore(&mut self, id: u64) {
        let Some(index) = self.pending.iter().position(|p| p.entry.id == id) else {
            return;
        };
        let entry = self.pending.remove(index).entry;
        if let Err(e) = validate_entry(&entry).and_then(|()| verify_staged(&entry)) {
            self.error(Some(id), entry.original, e, false);
            return;
        }
        match restore_staged(&entry) {
            Ok(()) => {
                if let Err(e) = self.forget(id) {
                    self.error(Some(id), entry.original.clone(), e, true);
                }
                self.send(Event::Restored {
                    id,
                    path: entry.original,
                });
            }
            Err(e) => self.error(Some(id), entry.original, e, false),
        }
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn prepare_recycle_backup(&mut self, entry: &mut Entry) -> anyhow::Result<()> {
        match fs::hard_link(&entry.original, &entry.staged) {
            Ok(()) => return Ok(()),
            Err(error)
                if !error.raw_os_error().is_some_and(|code| {
                    [libc::EPERM, libc::ENOSYS, libc::ENOTSUP, libc::EOPNOTSUPP].contains(&code)
                }) =>
            {
                return Err(error.into());
            }
            Err(_) => {}
        }

        // The recycler must receive the original name. Preserve a checked copy
        // on filesystems such as FAT, where a second hard link cannot be made.
        let identity = fingerprint(&entry.original, true)?;
        anyhow::ensure!(
            entry
                .fingerprint
                .as_ref()
                .is_some_and(|expected| expected.matches_file(&identity)),
            tr("the-photo-changed-before-it-could-be-moved")
        );
        let mut original = fs::File::open(&entry.original)?;
        let metadata = original.metadata()?;
        let parent = entry
            .original
            .parent()
            .ok_or_else(|| anyhow::anyhow!(tr("the-file-s-parent-folder-is-missing")))?;
        let mut copy = tempfile::NamedTempFile::new_in(parent)?;
        io::copy(&mut original, &mut copy)?;
        copy.as_file()
            .set_times(fs::FileTimes::new().set_modified(metadata.modified()?))?;
        copy.as_file().set_permissions(metadata.permissions())?;
        #[cfg(target_os = "macos")]
        crate::files::sync_photo_copy(copy.as_file())?;
        #[cfg(target_os = "linux")]
        copy.as_file().sync_all()?;
        anyhow::ensure!(
            identity.matches(copy.path()),
            tr("the-photo-changed-before-it-could-be-moved")
        );

        // Save the content identity before publishing the copy, so reopening
        // the journal can validate it independently of the original inode.
        let index = self
            .entries
            .iter()
            .position(|saved| saved.id == entry.id)
            .ok_or_else(|| anyhow::anyhow!(tr("could-not-read-the-deletion-record")))?;
        let previous = self.entries[index].fingerprint.replace(identity.clone());
        if let Err(error) = self.save() {
            self.entries[index].fingerprint = previous;
            return Err(error);
        }
        entry.fingerprint = Some(identity);
        #[cfg(target_os = "macos")]
        crate::files::persist_staged_file(copy.into_temp_path(), &entry.staged)?;
        #[cfg(target_os = "linux")]
        rename_no_replace(copy.path(), &entry.staged)?;
        Ok(())
    }

    fn commit(&mut self, id: u64) {
        let Some(index) = self.pending.iter().position(|p| p.entry.id == id) else {
            return;
        };
        let pending = self.pending.remove(index);
        let ask_before_fallback = pending.ask_before_fallback;
        let entry = pending.entry;
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let mut entry = entry;
        if let Err(e) = validate_entry(&entry).and_then(|()| verify_staged(&entry)) {
            self.error(Some(id), entry.original, e, false);
            return;
        }
        if !self.allowed(&entry.original) || !self.allowed(&entry.staged) {
            self.pending.push(Pending {
                entry,
                expires: Instant::now(),
                recycle_fallback: false,
                ask_before_fallback,
            });
            self.restore(id);
            return;
        }
        if entry.permanent {
            match remove_staged(&entry) {
                Ok(()) => {
                    if let Err(e) = self.forget(id) {
                        self.error(Some(id), entry.original.clone(), e, false);
                    }
                    self.send(Event::Committed {
                        id,
                        path: entry.original,
                    });
                }
                Err(e) => {
                    self.pending.push(Pending {
                        entry: entry.clone(),
                        expires: Instant::now(),
                        recycle_fallback: false,
                        ask_before_fallback,
                    });
                    self.restore(id);
                    let restored = !entry.staged.exists() && entry.original.exists();
                    self.error(Some(id), entry.original, e, restored);
                }
            }
        } else {
            if let Err(e) = restore_staged(&entry) {
                self.error(Some(id), entry.original, e, false);
                return;
            }
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            let backup = self.prepare_recycle_backup(&mut entry);
            #[cfg(not(any(target_os = "linux", target_os = "macos")))]
            let backup = fs::hard_link(&entry.original, &entry.staged).map_err(anyhow::Error::from);
            if let Err(e) = backup {
                if let Err(save) = self.forget(id) {
                    self.error(Some(id), entry.original.clone(), save, true);
                }
                self.error(Some(id), entry.original, e, true);
                return;
            }
            if !entry
                .fingerprint
                .as_ref()
                .is_some_and(|expected| expected.matches(&entry.original))
                || verify_staged(&entry).is_err()
            {
                self.error(
                    Some(id),
                    entry.original,
                    tr("the-photo-changed-before-it-could-be-moved"),
                    false,
                );
                return;
            }
            let result = if self.allowed(&entry.original) && self.allowed(&entry.staged) {
                (self.recycler)(&entry.original)
            } else {
                Err(anyhow::anyhow!(tr("the-file-is-protected")))
            };
            match result {
                Ok(()) => {
                    if let Err(e) = remove_staged(&entry) {
                        self.error(Some(id), entry.original, e, false);
                        return;
                    }
                    if let Err(e) = self.forget(id) {
                        self.error(Some(id), entry.original.clone(), e, false);
                    }
                    self.send(Event::Committed {
                        id,
                        path: entry.original,
                    });
                }
                Err(e) => {
                    let restored = if !entry.original.exists() {
                        restore_staged(&entry).is_ok()
                    } else {
                        let matches = entry
                            .fingerprint
                            .as_ref()
                            .is_some_and(|expected| expected.matches(&entry.original));
                        matches && remove_staged(&entry).is_ok()
                    };
                    // Some filesystems only report missing Trash support when trying
                    // the operation. Only an explicit result earns a fresh Undo window.
                    if restored
                        && (e.is::<RecycleUnavailable>()
                            || matches!((self.location_validator)(&entry.original), Ok(false)))
                    {
                        if let Err(save) = self.forget(id) {
                            self.error(Some(id), entry.original, save, true);
                            return;
                        }
                        // Only restage the same recovered file; unknown identity is not safe.
                        let result = match entry.fingerprint.as_ref() {
                            Some(expected) => self.try_stage_with_policy(
                                &entry.original,
                                false,
                                Some(expected),
                                None,
                                ask_before_fallback.then_some(FallbackPrompt {
                                    restored_id: Some(id),
                                }),
                            ),
                            None => {
                                Err(anyhow::anyhow!(tr("the-restored-file-identity-is-missing")))
                            }
                        };
                        if let Err(stage_error) = result {
                            let still_restored = entry
                                .fingerprint
                                .as_ref()
                                .is_some_and(|expected| expected.matches(&entry.original));
                            self.error(Some(id), entry.original, stage_error, still_restored);
                        }
                    } else {
                        if restored && let Err(save) = self.forget(id) {
                            self.error(Some(id), entry.original.clone(), save, true);
                        }
                        self.error(Some(id), entry.original, e, restored);
                    }
                }
            }
        }
    }
}
impl Drop for Actor {
    fn drop(&mut self) {
        let Some(lock) = self.session_lock.take() else {
            return;
        };
        let remove_lock = self.entries.is_empty()
            && match fs::remove_file(&self.journal) {
                Ok(()) => true,
                Err(error) => error.kind() == io::ErrorKind::NotFound,
            };
        // On Unix, fork can keep the same locked file description alive until exec.
        // Release ownership now so the next viewer can recover a pending journal.
        let _ = lock.unlock();
        drop(lock);
        if remove_lock {
            let _ = fs::remove_file(self.journal.with_extension("lock"));
        }
    }
}

fn validate_entry(entry: &Entry) -> anyhow::Result<()> {
    anyhow::ensure!(
        entry.original.is_absolute() && entry.staged.is_absolute(),
        tr("invalid-deletion-record")
    );
    anyhow::ensure!(
        entry.original.parent() == entry.staged.parent(),
        tr("invalid-backup-folder")
    );
    let name = entry
        .staged
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| anyhow::anyhow!(tr("invalid-backup-name")))?;
    let prefix = format!(".{}-delete-", crate::identity::PHOTO_FILE_NAMESPACE);
    let token = name
        .strip_prefix(&prefix)
        .or_else(|| name.strip_prefix(".atomimageviewer-delete-"))
        .and_then(|s| s.strip_suffix(".pending"))
        .ok_or_else(|| anyhow::anyhow!(tr("invalid-backup-name")))?;
    anyhow::ensure!(
        token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit()),
        tr("invalid-backup-name")
    );
    for path in [&entry.original, &entry.staged] {
        match fs::symlink_metadata(path) {
            Ok(meta) => {
                anyhow::ensure!(
                    meta.is_file() && !meta.file_type().is_symlink(),
                    tr("the-record-points-to-a-link-or-folder")
                );
                reject_reparse(path)?;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if let Some(parent) = path.parent() {
                    reject_reparse(parent)?;
                }
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}
fn reject_reparse(path: &Path) -> anyhow::Result<()> {
    for ancestor in path.ancestors().filter(|p| !p.as_os_str().is_empty()) {
        let meta = fs::symlink_metadata(ancestor)?;
        anyhow::ensure!(
            !meta.file_type().is_symlink(),
            tr("the-path-contains-a-symbolic-link")
        );
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            anyhow::ensure!(
                meta.file_attributes() & 0x400 == 0,
                tr("the-path-contains-a-reparse-point")
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn actor(dir: &Path, recycler: Recycler) -> Actor {
        let (tx, _rx) = mpsc::channel();
        let policy = PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: true,
        };
        let mut actor = Actor::new(
            egui::Context::default(),
            Arc::new(RwLock::new(policy)),
            dir.join("state"),
            tx,
            recycler,
        );
        actor.location_validator = Box::new(|_| Ok(true));
        actor.recover().unwrap();
        actor.ready = true;
        actor
    }
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "requires a disposable mounted exFAT volume"]
    fn macos_exfat_deletion_preserves_undo_and_recycle_backup() {
        let mount = PathBuf::from(std::env::var_os("ATOMIMAGEVIEWER_TEST_MOVE_VOLUME").unwrap());
        let fixture = tempfile::tempdir_in(mount).unwrap();
        let profile = tempfile::tempdir().unwrap();
        let photo = fixture.path().join("photo with spaces.png");
        let bytes = b"synthetic photo bytes";
        fs::write(&photo, bytes).unwrap();

        // Simulate the shell discovering that Trash is unsupported only
        // after removing the original name. The backup must preserve Undo.
        let mut actor = actor(
            profile.path(),
            Box::new(|original| {
                fs::remove_file(original)?;
                Err(RecycleUnavailable.into())
            }),
        );
        let (events, received) = mpsc::channel();
        actor.events = events;
        actor.try_stage(&photo, false).unwrap();
        let staged = &actor.pending[0].entry;
        assert!(staged.fingerprint.as_ref().unwrap().content.is_some());
        assert_eq!(fs::read(&staged.staged).unwrap(), bytes);
        assert!(!photo.exists());
        assert!(matches!(received.try_recv().unwrap(), Event::Staged { .. }));

        actor.commit(staged.id);
        let event = received.try_recv().unwrap();
        assert!(
            matches!(
                event,
                Event::Staged {
                    permanent: true,
                    recycle_unavailable: true,
                    ..
                }
            ),
            "{event:?}"
        );
        actor.undo(actor.pending[0].entry.id);
        assert!(matches!(
            received.try_recv().unwrap(),
            Event::Restored { .. }
        ));
        assert_eq!(fs::read(&photo).unwrap(), bytes);
        assert!(actor.entries.is_empty() && actor.pending.is_empty());

        actor.try_stage(&photo, true).unwrap();
        assert!(matches!(received.try_recv().unwrap(), Event::Staged { .. }));
        actor.commit(actor.pending[0].entry.id);
        assert!(matches!(
            received.try_recv().unwrap(),
            Event::Committed { .. }
        ));
        assert!(!photo.exists());
        assert!(actor.entries.is_empty() && actor.pending.is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_trash_preserves_the_name_and_bytes_after_undo_expires() {
        const CHILD: &str = "ATOMIMAGEVIEWER_TRASH_TEST_DIR";
        let Some(root) = std::env::var_os(CHILD).map(PathBuf::from) else {
            let temporary = tempfile::tempdir().unwrap();
            let root = temporary.path().canonicalize().unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "deletion::tests::linux_trash_preserves_the_name_and_bytes_after_undo_expires",
                ])
                .env(CHILD, &root)
                .env("XDG_DATA_HOME", root.join("data"))
                .env("GIO_USE_VFS", "local")
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            return;
        };
        fs::create_dir(root.join("data")).unwrap();
        let path = root.join("photo with spaces.png");
        fs::write(&path, b"photo bytes").unwrap();
        let mut actor = actor(&root, Box::new(recycle));
        actor.location_validator = Box::new(validate_recycle_location);
        actor.try_stage(&path, false).unwrap();
        let id = actor.pending[0].entry.id;
        assert!(!actor.pending[0].entry.permanent);
        assert!(!path.exists());
        actor.undo(id);
        assert_eq!(fs::read(&path).unwrap(), b"photo bytes");
        actor.try_stage(&path, false).unwrap();
        let id = actor.pending[0].entry.id;
        actor.commit(id);
        assert!(!path.exists());
        assert!(actor.entries.is_empty());
        assert_eq!(
            fs::read(root.join("data/Trash/files/photo with spaces.png")).unwrap(),
            b"photo bytes",
        );
        let info = fs::read_to_string(root.join("data/Trash/info/photo with spaces.png.trashinfo"))
            .unwrap();
        assert!(info.contains("photo%20with%20spaces.png"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires a disposable mounted volume with no GIO Trash"]
    fn linux_trashless_volume_stages_thirty_seconds_and_restores_bytes() {
        use std::os::unix::fs::MetadataExt;

        assert_eq!(std::env::var("GIO_USE_VFS").as_deref(), Ok("local"));
        let mount =
            PathBuf::from(std::env::var_os("ATOMIMAGEVIEWER_TEST_TRASHLESS_MOUNT").unwrap())
                .canonicalize()
                .unwrap();
        assert_ne!(
            mount.metadata().unwrap().dev(),
            mount.parent().unwrap().metadata().unwrap().dev(),
            "Use a separate disposable mount",
        );
        let temporary = tempfile::tempdir_in(&mount).unwrap();
        let root = temporary.path();
        let path = root.join("photo with spaces.png");
        let bytes = b"synthetic photo bytes";
        fs::write(&path, bytes).unwrap();
        assert!(!validate_recycle_location(&path).unwrap());

        let mut actor = actor(root, Box::new(recycle));
        let (tx, rx) = mpsc::channel();
        actor.events = tx;
        actor.location_validator = Box::new(validate_recycle_location);
        let before = Instant::now();
        actor.try_stage(&path, false).unwrap();
        let Event::Staged {
            id,
            permanent: true,
            recycle_unavailable: true,
            expires,
            ..
        } = rx.try_recv().unwrap()
        else {
            panic!("GIO should have selected permanent staging with Undo");
        };
        assert!(expires.duration_since(before) >= Duration::from_secs(30));
        assert!(!path.exists());
        actor.undo(id);
        assert!(matches!(rx.try_recv().unwrap(), Event::Restored { .. }));
        assert_eq!(fs::read(&path).unwrap(), bytes);

        // Recreate a positive preflight result followed by a real GIO refusal.
        actor.location_validator = Box::new(|_| Ok(true));
        actor.try_stage(&path, false).unwrap();
        let original_id = actor.pending[0].entry.id;
        assert!(matches!(
            rx.try_recv().unwrap(),
            Event::Staged {
                permanent: false,
                ..
            }
        ));
        actor.location_validator = Box::new(validate_recycle_location);
        let before = Instant::now();
        actor.commit(original_id);
        let Event::Staged {
            id,
            permanent: true,
            recycle_unavailable: true,
            expires,
            ..
        } = rx.try_recv().unwrap()
        else {
            panic!("A late GIO refusal should start a fresh Undo period");
        };
        assert_ne!(id, original_id);
        assert!(expires.duration_since(before) >= Duration::from_secs(30));
        actor.undo(id);
        assert!(matches!(rx.try_recv().unwrap(), Event::Restored { .. }));
        assert_eq!(fs::read(&path).unwrap(), bytes);

        actor.try_stage(&path, false).unwrap();
        let id = actor.pending[0].entry.id;
        let staged = actor.pending[0].entry.staged.clone();
        assert!(staged.exists());
        actor.commit(id);
        assert!(matches!(rx.try_recv().unwrap(), Event::Staged { .. }));
        assert!(matches!(rx.try_recv().unwrap(), Event::Committed { .. }));
        assert!(!path.exists() && !staged.exists());
        assert!(actor.pending.is_empty() && actor.entries.is_empty());
    }

    #[test]
    fn content_fingerprint_rejects_modified_bytes_with_original_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        fs::write(&path, b"before").unwrap();
        let modified = path.metadata().unwrap().modified().unwrap();
        let local = fingerprint(&path, false).unwrap();
        let network = fingerprint(&path, true).unwrap();

        fs::write(&path, b"after!").unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(modified))
            .unwrap();

        assert!(local.matches(&path));
        assert!(!network.matches(&path));

        fs::write(&path, b"before").unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(modified + Duration::from_secs(10)))
            .unwrap();
        assert!(!local.matches(&path));
        assert!(network.matches(&path));
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires a disposable SSHFS mount over SFTP"]
    fn linux_sshfs_volume_preserves_undo_across_inode_changes() {
        use std::os::unix::fs::MetadataExt;

        assert_eq!(std::env::var("GIO_USE_VFS").as_deref(), Ok("local"));
        let mount = PathBuf::from(std::env::var_os("ATOMIMAGEVIEWER_TEST_SSHFS_MOUNT").unwrap())
            .canonicalize()
            .unwrap();
        assert_ne!(
            mount.metadata().unwrap().dev(),
            mount.parent().unwrap().metadata().unwrap().dev()
        );
        assert!(crate::network_mounts::Mounts::read().is_network(&mount));
        let fixture = tempfile::tempdir_in(&mount).unwrap();
        let path = fixture.path().join("photo with spaces.png");
        let bytes = b"synthetic photo bytes";
        fs::write(&path, bytes).unwrap();
        let mut actor = actor(fixture.path(), Box::new(recycle));
        actor.location_validator = Box::new(validate_recycle_location);

        let original_inode = path.metadata().unwrap().ino();
        actor.try_stage(&path, false).unwrap();
        let pending = &actor.pending[0].entry;
        assert_ne!(original_inode, pending.staged.metadata().unwrap().ino());
        let id = pending.id;
        actor.undo(id);
        assert_eq!(fs::read(&path).unwrap(), bytes);

        actor.try_stage(&path, false).unwrap();
        actor.commit(actor.pending[0].entry.id);
        if let Some(second) = actor.pending.first() {
            assert!(second.entry.permanent);
            actor.commit(second.entry.id);
        }
        assert!(!path.exists());
        assert!(actor.entries.is_empty() && actor.pending.is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires a disposable mounted volume without hard links"]
    fn linux_volume_without_hard_links_preserves_photos_and_undo() {
        let mount =
            PathBuf::from(std::env::var_os("ATOMIMAGEVIEWER_TEST_NO_HARD_LINK_MOUNT").unwrap());
        let fixture = tempfile::tempdir_in(&mount).unwrap();
        let path = fixture.path().join("photo with spaces.png");
        let target = fixture.path().join("target.png");
        let bytes = b"synthetic photo bytes";
        fs::write(&path, bytes).unwrap();
        let error = fs::hard_link(&path, &target).unwrap_err();
        assert!(matches!(
            error.raw_os_error(),
            Some(libc::EPERM | libc::EOPNOTSUPP)
        ));

        fs::write(&target, b"existing target").unwrap();
        let error = rename_no_replace(&path, &target).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(fs::read(&target).unwrap(), b"existing target");
        fs::remove_file(&target).unwrap();
        rename_no_replace(&path, &target).unwrap();
        assert!(!path.exists());
        assert_eq!(fs::read(&target).unwrap(), bytes);
        rename_no_replace(&target, &path).unwrap();

        let profile = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel();
        let mut actor = actor(profile.path(), Box::new(recycle));
        actor.events = tx;
        actor.location_validator = Box::new(validate_recycle_location);

        actor.try_stage(&path, true).unwrap();
        assert!(matches!(rx.try_recv().unwrap(), Event::Staged { .. }));
        actor.undo(actor.pending[0].entry.id);
        let event = rx.try_recv().unwrap();
        assert!(matches!(event, Event::Restored { .. }), "{event:?}");
        assert_eq!(fs::read(&path).unwrap(), bytes);

        actor.try_stage(&path, true).unwrap();
        assert!(matches!(rx.try_recv().unwrap(), Event::Staged { .. }));
        actor.commit(actor.pending[0].entry.id);
        let event = rx.try_recv().unwrap();
        assert!(matches!(event, Event::Committed { .. }), "{event:?}");
        assert!(!path.exists());
        assert!(actor.entries.is_empty() && actor.pending.is_empty());

        fs::write(&path, bytes).unwrap();
        assert!(validate_recycle_location(&path).unwrap());
        actor.try_stage(&path, false).unwrap();
        assert!(matches!(
            rx.try_recv().unwrap(),
            Event::Staged {
                permanent: false,
                ..
            }
        ));
        actor.commit(actor.pending[0].entry.id);
        let event = rx.try_recv().unwrap();
        assert!(matches!(event, Event::Committed { .. }), "{event:?}");
        assert!(!path.exists());
        assert!(actor.entries.is_empty() && actor.pending.is_empty());

        let trash = mount.join(format!(".Trash-{}/files", unsafe { libc::geteuid() }));
        let trashed: Vec<_> = fs::read_dir(trash).unwrap().collect();
        assert_eq!(trashed.len(), 1);
        let trashed = trashed.into_iter().next().unwrap().unwrap().path();
        assert_eq!(trashed.file_name(), path.file_name());
        assert_eq!(fs::read(trashed).unwrap(), bytes);

        // A failure after the recycler removed the original name must still
        // restore the checked copy rather than losing the photo.
        actor.recycler = Box::new(|path| {
            fs::remove_file(path)?;
            anyhow::bail!("synthetic recycler failure after removing the path")
        });
        fs::write(&path, bytes).unwrap();
        actor.try_stage(&path, false).unwrap();
        assert!(matches!(rx.try_recv().unwrap(), Event::Staged { .. }));
        actor.commit(actor.pending[0].entry.id);
        let event = rx.try_recv().unwrap();
        assert!(
            matches!(event, Event::Error { restored: true, .. }),
            "{event:?}"
        );
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert!(actor.entries.is_empty() && actor.pending.is_empty());
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    #[ignore = "requires a disposable mounted volume and a separate local profile"]
    fn unix_recovers_pending_photo_after_volume_remount() {
        use std::os::unix::fs::MetadataExt;

        fn file_id(path: &Path) -> String {
            let metadata = path.metadata().unwrap();
            format!("{}:{}", metadata.dev(), metadata.ino())
        }

        let mount = PathBuf::from(std::env::var_os("ATOMIMAGEVIEWER_TEST_REMOUNT_VOLUME").unwrap());
        let profile =
            PathBuf::from(std::env::var_os("ATOMIMAGEVIEWER_TEST_REMOUNT_PROFILE").unwrap());
        let phase = std::env::var("ATOMIMAGEVIEWER_TEST_REMOUNT_PHASE").unwrap();
        let original = mount.join("photo.png");
        let bytes = b"synthetic photo preserved after unplugging a disk";
        match phase.as_str() {
            "stage" => {
                fs::write(mount.join("first.txt"), b"first").unwrap();
                fs::write(&original, bytes).unwrap();
                fs::write(mount.join("last.txt"), b"last").unwrap();
                // Model an existing photo whose server-side write time has settled.
                let time = std::time::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
                fs::OpenOptions::new()
                    .write(true)
                    .open(&original)
                    .unwrap()
                    .set_times(fs::FileTimes::new().set_modified(time))
                    .unwrap();
                let mut first = actor(&profile, Box::new(|_| Ok(())));
                first.try_stage(&original, true).unwrap();
                let pending = &first.pending[0].entry;
                assert!(pending.fingerprint.as_ref().unwrap().content.is_some());
                fs::write(profile.join("file-id"), file_id(&pending.staged)).unwrap();
                assert!(!original.exists());
            }
            "unmounted" => {
                let _ = actor(&profile, Box::new(|_| Ok(())));
                assert!(!original.exists());
                let records = profile.join("state/deletions");
                assert!(fs::read_dir(records).unwrap().any(|entry| {
                    entry
                        .unwrap()
                        .path()
                        .extension()
                        .is_some_and(|ext| ext == "json")
                }));
            }
            "remounted" => {
                fs::metadata(mount.join("last.txt")).unwrap();
                fs::metadata(mount.join("first.txt")).unwrap();
                let staged = fs::read_dir(&mount)
                    .unwrap()
                    .find_map(|file| {
                        let path = file.unwrap().path();
                        (path.extension().is_some_and(|ext| ext == "pending")).then_some(path)
                    })
                    .unwrap();
                let before = fs::read_to_string(profile.join("file-id")).unwrap();
                // Linux fixtures deliberately force new file IDs. macOS may
                // reuse the whole SMB session even after unmounting the share.
                #[cfg(target_os = "linux")]
                assert_ne!(before, file_id(&staged));
                #[cfg(target_os = "macos")]
                eprintln!("SMB file ID across mount: {before} -> {}", file_id(&staged));
                let _ = actor(&profile, Box::new(|_| Ok(())));
                assert_eq!(fs::read(&original).unwrap(), bytes);
                assert!(!staged.exists());
                assert_eq!(
                    fs::read_dir(profile.join("state/deletions"))
                        .unwrap()
                        .count(),
                    0
                );
            }
            _ => panic!("Unknown test phase: {phase}"),
        }
    }

    #[test]
    fn expected_delete_rejects_replaced_source_without_staging() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        fs::write(&path, b"original").unwrap();
        let expected = crate::crop::source_identity(&path).unwrap();
        fs::write(&path, b"different replacement").unwrap();
        let mut actor = actor(dir.path(), Box::new(|_| Ok(())));
        let result = actor.try_stage_with_fallback(&path, true, None, Some(&expected));
        assert!(result.is_err());
        assert_eq!(fs::read(&path).unwrap(), b"different replacement");
        assert!(actor.entries.is_empty() && actor.pending.is_empty());
    }

    #[test]
    fn unavailable_bin_stages_thirty_seconds_and_can_undo_or_commit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        fs::write(&path, b"pixels").unwrap();
        let (tx, rx) = mpsc::channel();
        let mut a = actor(dir.path(), Box::new(|_| Ok(())));
        a.events = tx;
        a.location_validator = Box::new(|_| Ok(false));
        let before = Instant::now();
        a.try_stage(&path, false).unwrap();
        let id = match rx.try_recv().unwrap() {
            Event::Staged {
                id,
                permanent: true,
                recycle_unavailable: true,
                expires,
                ..
            } => {
                assert!(expires.duration_since(before) >= Duration::from_secs(30));
                id
            }
            event => panic!("Unexpected event: {event:?}"),
        };
        assert!(a.entries[0].permanent);
        a.undo(id);
        assert_eq!(fs::read(&path).unwrap(), b"pixels");
        a.try_stage(&path, false).unwrap();
        let id = a.pending[0].entry.id;
        a.pending[0].expires = Instant::now();
        a.commit(id);
        let events: Vec<_> = rx.try_iter().collect();
        assert!(!path.exists(), "{events:?}");
        assert!(a.entries.is_empty(), "{events:?}");
    }
    #[test]
    fn normal_and_explicit_permanent_use_ten_seconds_and_errors_do_not_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        fs::write(&path, b"pixels").unwrap();
        let mut a = actor(dir.path(), Box::new(|_| Ok(())));
        for permanent in [false, true] {
            let before = Instant::now();
            a.try_stage(&path, permanent).unwrap();
            let p = &a.pending[0];
            assert!(p.expires.duration_since(before) >= Duration::from_secs(10));
            assert!(p.expires.duration_since(before) < Duration::from_secs(20));
            let id = p.entry.id;
            a.undo(id);
        }
        a.location_validator = Box::new(|_| anyhow::bail!("unknown disk"));
        assert!(a.try_stage(&path, false).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"pixels");
        *a.policy.write().unwrap() = PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![dir.path().to_path_buf()],
            unlocked: false,
        };
        assert!(a.try_stage(&path, false).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"pixels");
    }
    #[test]
    fn bin_becoming_unavailable_gets_fresh_fallback_window() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        fs::write(&path, b"pixels").unwrap();
        let available = Arc::new(AtomicBool::new(true));
        let changed = available.clone();
        let mut a = actor(
            dir.path(),
            Box::new(move |_| {
                changed.store(false, Ordering::SeqCst);
                anyhow::bail!("unavailable")
            }),
        );
        let check = available.clone();
        a.location_validator = Box::new(move |_| Ok(check.load(Ordering::SeqCst)));
        let (tx, rx) = mpsc::channel();
        a.events = tx;
        a.try_stage(&path, false).unwrap();
        let id = a.pending[0].entry.id;
        rx.try_recv().unwrap();
        let before = Instant::now();
        a.commit(id);
        assert!(
            matches!(rx.try_recv().unwrap(), Event::Staged { permanent: true, recycle_unavailable: true, expires, .. } if expires.duration_since(before) >= Duration::from_secs(30))
        );
        let fallback_id = a.pending[0].entry.id;
        a.undo(fallback_id);
        assert_eq!(fs::read(path).unwrap(), b"pixels");
    }
    #[test]
    fn native_trash_unsupported_starts_fresh_undo_with_an_inconclusive_probe() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        fs::write(&path, b"pixels").unwrap();
        let mut a = actor(dir.path(), Box::new(|_| Err(RecycleUnavailable.into())));
        let (tx, rx) = mpsc::channel();
        a.events = tx;
        a.try_stage(&path, false).unwrap();
        let id = a.pending[0].entry.id;
        rx.try_recv().unwrap();
        let before = Instant::now();
        a.commit(id);
        let event = rx.try_recv().unwrap();
        let Event::Staged {
            id: fallback,
            permanent: true,
            recycle_unavailable: true,
            expires,
            ..
        } = event
        else {
            panic!("expected permanent staging with Undo, got {event:?}");
        };
        assert_ne!(id, fallback);
        assert!(expires.duration_since(before) >= Duration::from_secs(30));
        a.undo(fallback);
        assert_eq!(fs::read(path).unwrap(), b"pixels");
        assert!(a.pending.is_empty() && a.entries.is_empty());
    }

    #[test]
    fn late_fallback_failure_reports_restored_file() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        fs::write(&path, b"pixels").unwrap();
        let mut a = actor(dir.path(), Box::new(|_| anyhow::bail!("unavailable")));
        let policy = a.policy.clone();
        let folder = dir.path().to_path_buf();
        let calls = AtomicUsize::new(0);
        a.location_validator = Box::new(move |_| {
            if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                Ok(true)
            } else {
                *policy.write().unwrap() = PrivacySnapshot {
                    canonical_locations: Default::default(),
                    epoch: 0,
                    folders: vec![folder.clone()],
                    unlocked: false,
                };
                Ok(false)
            }
        });
        let (tx, rx) = mpsc::channel();
        a.events = tx;
        a.try_stage(&path, false).unwrap();
        let id = a.pending[0].entry.id;
        rx.try_recv().unwrap();
        a.commit(id);
        assert!(
            matches!(rx.try_recv().unwrap(), Event::Error { id: Some(n), restored: true, .. } if n == id)
        );
        assert_eq!(fs::read(path).unwrap(), b"pixels");
        assert!(a.pending.is_empty());
        assert!(a.entries.is_empty());
    }
    #[test]
    fn late_fallback_rejects_changed_restored_file() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        fs::write(&path, b"pixels").unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let check_count = count.clone();
        let mut a = actor(dir.path(), Box::new(|_| anyhow::bail!("unavailable")));
        a.location_validator = Box::new(move |p| {
            if check_count.fetch_add(1, Ordering::SeqCst) == 0 {
                Ok(true)
            } else {
                fs::write(p, b"replacement with changed bytes")?;
                Ok(false)
            }
        });
        let (tx, rx) = mpsc::channel();
        a.events = tx;
        a.try_stage(&path, false).unwrap();
        let id = a.pending[0].entry.id;
        rx.try_recv().unwrap();
        a.commit(id);
        assert!(
            matches!(rx.try_recv().unwrap(), Event::Error { id: Some(n), restored: false, .. } if n == id)
        );
        assert!(a.pending.is_empty());
        assert_eq!(fs::read(path).unwrap(), b"replacement with changed bytes");
    }
    #[test]
    fn unavailable_fallback_recovers_after_interruption() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        fs::write(&path, b"pixels").unwrap();
        let mut a = actor(dir.path(), Box::new(|_| Ok(())));
        a.location_validator = Box::new(|_| Ok(false));
        a.try_stage(&path, false).unwrap();
        drop(a);
        let _b = actor(dir.path(), Box::new(|_| Ok(())));
        assert_eq!(fs::read(path).unwrap(), b"pixels");
    }
    #[test]
    fn stage_undo_preserves_bytes_and_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        fs::write(&path, b"pixels").unwrap();
        let mut a = actor(dir.path(), Box::new(|_| Ok(())));
        a.try_stage(&path, true).unwrap();
        assert!(!path.exists());
        let id = a.pending[0].entry.id;
        let backup = a.pending[0].entry.staged.clone();
        fs::write(&path, b"new").unwrap();
        a.restore(id);
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(fs::read(&backup).unwrap(), b"pixels");
        fs::remove_file(&path).unwrap();
        drop(a);
        let b = actor(dir.path(), Box::new(|_| Ok(())));
        assert_eq!(fs::read(&path).unwrap(), b"pixels");
        assert!(b.entries.is_empty());
    }
    #[test]
    fn permanent_and_recycle_failure() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        fs::write(&path, b"pixels").unwrap();
        let mut a = actor(dir.path(), Box::new(|_| anyhow::bail!("synthetic failure")));
        a.try_stage(&path, false).unwrap();
        let id = a.pending[0].entry.id;
        a.commit(id);
        assert_eq!(fs::read(&path).unwrap(), b"pixels");
        assert!(a.entries.is_empty());
        a.try_stage(&path, true).unwrap();
        let id = a.pending[0].entry.id;
        a.commit(id);
        assert!(!path.exists());
        assert!(a.entries.is_empty());
    }
    #[test]
    fn replacement_at_pending_name_is_neither_removed_nor_restored() {
        for undo in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let original = dir.path().join("photo.jpg");
            fs::write(&original, b"photo").unwrap();
            let mut worker = actor(dir.path(), Box::new(|_| Ok(())));
            worker.try_stage(&original, true).unwrap();
            let entry = worker.entries[0].clone();
            let retained = dir.path().join("retained");
            fs::rename(&entry.staged, &retained).unwrap();
            fs::write(&entry.staged, b"replacement").unwrap();
            if undo {
                worker.undo(entry.id)
            } else {
                worker.commit(entry.id)
            }
            assert!(!original.exists());
            assert_eq!(fs::read(&entry.staged).unwrap(), b"replacement");
            assert_eq!(worker.entries.len(), 1);
            drop(worker);
            let recovered = actor(dir.path(), Box::new(|_| Ok(())));
            assert!(recovered.ready);
            assert!(!original.exists());
            assert_eq!(fs::read(&entry.staged).unwrap(), b"replacement");
            assert_eq!(fs::read(&retained).unwrap(), b"photo");
        }
    }

    #[test]
    fn corrupt_journal_does_not_block_other_recovery_or_allocate_idle_lock() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("photo.jpg");
        fs::write(&original, b"photo").unwrap();
        let mut old = actor(dir.path(), Box::new(|_| Ok(())));
        assert_eq!(fs::read_dir(&old.session_dir).unwrap().count(), 0);
        let invalid = old.session_dir.join("invalid.json");
        fs::write(&invalid, b"{").unwrap();
        old.try_stage(&original, true).unwrap();
        drop(old);
        let mut recovered = actor(dir.path(), Box::new(|_| Ok(())));
        assert_eq!(fs::read(&original).unwrap(), b"photo");
        assert_eq!(fs::read(invalid).unwrap(), b"{");
        recovered.try_stage(&original, true).unwrap();
    }

    #[test]
    fn legacy_pending_name_can_still_be_recovered() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("photo.jpg");
        fs::write(&original, b"pixels").unwrap();
        let mut first = actor(dir.path(), Box::new(|_| Ok(())));
        first.try_stage(&original, true).unwrap();
        let staged = &first.entries[0].staged;
        assert!(
            staged
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with(".atomviewer-delete-")
        );
        let legacy = staged
            .with_file_name(".atomimageviewer-delete-00000000000000000000000000000042.pending");
        rename_no_replace(staged, &legacy).unwrap();
        first.entries[0].staged = legacy.clone();
        first.save().unwrap();
        drop(first);
        let _recovered = actor(dir.path(), Box::new(|_| Ok(())));
        assert_eq!(fs::read(original).unwrap(), b"pixels");
        assert!(!legacy.exists());
    }
    #[test]
    fn active_session_is_not_recovered_by_another_instance() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        fs::write(&path, b"pixels").unwrap();
        let mut first = actor(dir.path(), Box::new(|_| Ok(())));
        first.try_stage(&path, true).unwrap();
        let backup = first.pending[0].entry.staged.clone();
        let second = actor(dir.path(), Box::new(|_| Ok(())));
        assert!(!path.exists());
        assert_eq!(fs::read(&backup).unwrap(), b"pixels");
        // A child before exec can still own a duplicate of the actor's descriptor.
        #[cfg(unix)]
        let inherited_lock = first.session_lock.as_ref().unwrap().try_clone().unwrap();
        drop(second);
        drop(first);
        let third = actor(dir.path(), Box::new(|_| Ok(())));
        assert_eq!(fs::read(&path).unwrap(), b"pixels");
        assert!(third.entries.is_empty());
        #[cfg(unix)]
        drop(inherited_lock);
    }
    #[test]
    fn worker_drop_commits_pending_even_with_sender_clone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        fs::write(&path, b"pixels").unwrap();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: true,
        }));
        let worker = Worker::start(
            egui::Context::default(),
            policy,
            dir.path().join("state"),
            Box::new(|_| Ok(())),
        );
        let sender = worker.tx.clone();
        sender
            .send(Command::Delete {
                path: path.clone(),
                permanent: true,
            })
            .unwrap();
        assert!(matches!(
            worker.rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Staged { .. }
        ));
        drop(worker);
        assert!(!path.exists());
        drop(sender);
    }
    #[test]
    fn shutdown_preserves_queued_undo_and_commits_other_pending_files() {
        let dir = tempfile::tempdir().unwrap();
        let paths: Vec<_> = (0..3)
            .map(|i| dir.path().join(format!("{i}.jpg")))
            .collect();
        for path in &paths {
            fs::write(path, b"pixels").unwrap();
        }
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: true,
        }));
        let mut worker = Worker::start(
            egui::Context::default(),
            policy,
            dir.path().join("state"),
            Box::new(|_| Ok(())),
        );
        let mut ids = Vec::new();
        for path in &paths {
            worker
                .tx
                .send(Command::Delete {
                    path: path.clone(),
                    permanent: true,
                })
                .unwrap();
            match worker.rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                Event::Staged { id, expires, .. } => {
                    assert!(expires > Instant::now());
                    ids.push(id);
                }
                event => panic!("unexpected event: {event:?}"),
            }
        }
        worker.tx.send(Command::Undo(ids[1])).unwrap();
        worker.shutdown();
        assert!(!paths[0].exists());
        assert_eq!(fs::read(&paths[1]).unwrap(), b"pixels");
        assert!(!paths[2].exists());
        let events: Vec<_> = worker.rx.try_iter().collect();
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::Restored { id, .. } if *id == ids[1]))
        );
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, Event::Committed { .. }))
                .count(),
            2
        );
    }

    #[test]
    fn shutdown_waits_for_blocked_recycler_on_worker_thread() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        fs::write(&path, b"pixels").unwrap();
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (commands_tx, commands_rx) = mpsc::channel();
        let (events_tx, events_rx) = mpsc::channel();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: true,
        }));
        let mut actor = Actor::new(
            egui::Context::default(),
            policy,
            dir.path().join("state"),
            events_tx,
            Box::new(move |path| {
                entered_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                fs::remove_file(path)?;
                Ok(())
            }),
        );
        actor.location_validator = Box::new(|_| Ok(true));
        let thread = thread::spawn(move || actor.run(commands_rx));
        commands_tx
            .send(Command::Delete {
                path: path.clone(),
                permanent: false,
            })
            .unwrap();
        assert!(matches!(
            events_rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Staged {
                permanent: false,
                ..
            }
        ));
        commands_tx.send(Command::Shutdown).unwrap();
        entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(!thread.is_finished(), "worker must wait for the recycler");
        release_tx.send(()).unwrap();
        thread.join().unwrap();
        assert!(matches!(
            events_rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Committed { .. }
        ));
        assert!(!path.exists());
    }
    #[test]
    fn unavailable_recycle_keeps_original_until_confirmed_and_supports_undo() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        fs::write(&path, b"pixels").unwrap();
        let (commands_tx, commands_rx) = mpsc::channel();
        let (events_tx, events_rx) = mpsc::channel();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: true,
        }));
        let mut actor = Actor::new(
            egui::Context::default(),
            policy,
            dir.path().join("state"),
            events_tx,
            Box::new(|_| panic!("known unavailable recycle must not be used")),
        );
        actor.location_validator = Box::new(|_| Ok(false));
        let thread = thread::spawn(move || actor.run(commands_rx));
        let request = || {
            commands_tx
                .send(Command::Delete {
                    path: path.clone(),
                    permanent: false,
                })
                .unwrap();
            let Event::ConfirmPermanent {
                request,
                restored_id: None,
            } = events_rx.recv_timeout(Duration::from_secs(5)).unwrap()
            else {
                panic!("expected confirmation before staging")
            };
            assert_eq!(fs::read(&path).unwrap(), b"pixels");
            request
        };
        // Ignoring the request has no file-system side effect.
        drop(request());
        let approved = request();
        commands_tx
            .send(Command::ConfirmPermanent(approved))
            .unwrap();
        let Event::Staged {
            id,
            permanent: true,
            recycle_unavailable: true,
            ..
        } = events_rx.recv_timeout(Duration::from_secs(5)).unwrap()
        else {
            panic!("expected a staged permanent deletion with Undo")
        };
        assert!(!path.exists());
        commands_tx.send(Command::Undo(id)).unwrap();
        assert!(matches!(
            events_rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Restored { .. }
        ));
        let stale = request();
        fs::write(&path, b"replacement photo").unwrap();
        commands_tx.send(Command::ConfirmPermanent(stale)).unwrap();
        assert!(matches!(
            events_rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Error { .. }
        ));
        commands_tx.send(Command::Shutdown).unwrap();
        thread.join().unwrap();
        assert_eq!(fs::read(path).unwrap(), b"replacement photo");
    }

    #[test]
    fn shutdown_restores_file_and_reports_unavailable_recycle_without_deleting() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        fs::write(&path, b"pixels").unwrap();
        let (commands_tx, commands_rx) = mpsc::channel();
        let (events_tx, events_rx) = mpsc::channel();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: true,
        }));
        let mut actor = Actor::new(
            egui::Context::default(),
            policy,
            dir.path().join("state"),
            events_tx,
            Box::new(|_| anyhow::bail!("bin became unavailable")),
        );
        let first = Arc::new(std::sync::atomic::AtomicBool::new(true));
        actor.location_validator =
            Box::new(move |_| Ok(first.swap(false, std::sync::atomic::Ordering::SeqCst)));
        let thread = thread::spawn(move || actor.run(commands_rx));
        commands_tx
            .send(Command::Delete {
                path: path.clone(),
                permanent: false,
            })
            .unwrap();
        assert!(matches!(
            events_rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Staged {
                permanent: false,
                ..
            }
        ));
        commands_tx.send(Command::Shutdown).unwrap();
        thread.join().unwrap();
        let events: Vec<_> = events_rx.try_iter().collect();
        assert!(events.iter().any(|e| matches!(
            e,
            Event::ConfirmPermanent {
                restored_id: Some(_),
                ..
            }
        )));
        assert!(!events.iter().any(|e| matches!(e, Event::Committed { .. })));
        assert_eq!(fs::read(path).unwrap(), b"pixels");
    }
    #[cfg(windows)]
    #[test]
    #[ignore = "Moves only a generated fixture into the real Recycle Bin"]
    fn actor_recycles_canonical_fixture() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("atom-viewer-actor-fixture.txt");
        fs::write(&path, b"synthetic fixture").unwrap();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: true,
        }));
        let worker = Worker::new(egui::Context::default(), policy, dir.path().join("state"));
        worker
            .tx
            .send(Command::Delete {
                path: path.clone(),
                permanent: false,
            })
            .unwrap();
        match worker.rx.recv_timeout(Duration::from_secs(5)).unwrap() {
            Event::Staged { path, .. } => assert!(path.to_string_lossy().starts_with(r"\\?\")),
            event => panic!("Unexpected event: {event:?}"),
        }
        assert!(matches!(
            worker.rx.recv_timeout(Duration::from_secs(15)).unwrap(),
            Event::Committed { .. }
        ));
        assert!(!path.exists());
    }
    #[test]
    fn malformed_journal_entry_cannot_move_unowned_file() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("original.jpg");
        let unrelated = dir.path().join("unrelated.jpg");
        fs::write(&unrelated, b"unrelated").unwrap();
        let mut first = actor(dir.path(), Box::new(|_| Ok(())));
        first.entries.push(Entry {
            id: 1,
            original: original.clone(),
            staged: unrelated.clone(),
            permanent: true,
            fingerprint: None,
        });
        first.ensure_session().unwrap();
        first.save().unwrap();
        drop(first);
        let _second = actor(dir.path(), Box::new(|_| Ok(())));
        assert!(!original.exists());
        assert_eq!(fs::read(unrelated).unwrap(), b"unrelated");
    }
    #[test]
    fn undo_respects_locked_privacy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        fs::write(&path, b"pixels").unwrap();
        let mut a = actor(dir.path(), Box::new(|_| Ok(())));
        a.try_stage(&path, true).unwrap();
        let id = a.pending[0].entry.id;
        *a.policy.write().unwrap() = PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![dir.path().to_path_buf()],
            unlocked: false,
        };
        a.undo(id);
        assert!(!path.exists());
        assert_eq!(a.pending.len(), 1);
        a.restore(id);
        assert_eq!(fs::read(path).unwrap(), b"pixels");
    }
    #[test]
    fn recovery_emits_restored_when_undo_renamed_before_crash() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        fs::write(&path, b"pixels").unwrap();
        let mut first = actor(dir.path(), Box::new(|_| Ok(())));
        first.try_stage(&path, true).unwrap();
        let entry = first.pending[0].entry.clone();
        rename_no_replace(&entry.staged, &entry.original).unwrap();
        drop(first);
        let (tx, rx) = mpsc::channel();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: true,
        }));
        let mut second = Actor::new(
            egui::Context::default(),
            policy,
            dir.path().join("state"),
            tx,
            Box::new(|_| Ok(())),
        );
        second.recover().unwrap();
        assert!(matches!(rx.try_recv().unwrap(), Event::Restored { id, .. } if id == entry.id));
    }
    #[test]
    fn recovery_emits_committed_if_completed_delete_journal_remains() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        fs::write(&path, b"pixels").unwrap();
        let mut first = actor(dir.path(), Box::new(|_| Ok(())));
        first.try_stage(&path, true).unwrap();
        let entry = first.pending[0].entry.clone();
        fs::remove_file(&entry.staged).unwrap();
        drop(first);
        let (tx, rx) = mpsc::channel();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: true,
        }));
        let mut second = Actor::new(
            egui::Context::default(),
            policy,
            dir.path().join("state"),
            tx,
            Box::new(|_| Ok(())),
        );
        second.recover().unwrap();
        assert!(matches!(rx.try_recv().unwrap(), Event::Committed { id, .. } if id == entry.id));
    }
    #[test]
    fn recovery_preserves_ambiguous_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        fs::write(&path, b"pixels").unwrap();
        let mut first = actor(dir.path(), Box::new(|_| Ok(())));
        first.try_stage(&path, true).unwrap();
        let entry = first.pending[0].entry.clone();
        fs::remove_file(&entry.staged).unwrap();
        fs::write(&path, b"different replacement").unwrap();
        let old_journal = first.journal.clone();
        drop(first);
        let (tx, rx) = mpsc::channel();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: true,
        }));
        let mut second = Actor::new(
            egui::Context::default(),
            policy,
            dir.path().join("state"),
            tx,
            Box::new(|_| Ok(())),
        );
        second.recover().unwrap();
        assert!(matches!(
            rx.try_recv().unwrap(),
            Event::Error {
                restored: false,
                ..
            }
        ));
        assert!(old_journal.exists());
        assert_eq!(fs::read(path).unwrap(), b"different replacement");
    }
    #[test]
    fn recycle_failure_after_original_disappears_restores_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        fs::write(&path, b"pixels").unwrap();
        let mut a = actor(
            dir.path(),
            Box::new(|path| {
                fs::remove_file(path)?;
                anyhow::bail!("synthetic recycler lost original")
            }),
        );
        a.try_stage(&path, false).unwrap();
        let id = a.pending[0].entry.id;
        a.commit(id);
        assert_eq!(fs::read(path).unwrap(), b"pixels");
        assert!(a.entries.is_empty());
    }
    #[test]
    fn interrupted_stage_recovers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        fs::write(&path, b"pixels").unwrap();
        let mut a = actor(dir.path(), Box::new(|_| Ok(())));
        a.try_stage(&path, true).unwrap();
        drop(a);
        let b = actor(dir.path(), Box::new(|_| Ok(())));
        assert_eq!(fs::read(path).unwrap(), b"pixels");
        assert!(b.entries.is_empty());
    }
}
