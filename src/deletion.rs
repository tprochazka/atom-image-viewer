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
    Delete { path: PathBuf, permanent: bool },
    Undo(u64),
}
#[derive(Debug)]
pub enum Event {
    Staged {
        id: u64,
        path: PathBuf,
        permanent: bool,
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
pub struct Worker {
    pub tx: Sender<Command>,
    pub rx: Receiver<Event>,
}
#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    id: u64,
    original: PathBuf,
    staged: PathBuf,
    permanent: bool,
}
struct Pending {
    entry: Entry,
    expires: Instant,
}
type Recycler = Box<dyn FnMut(&Path) -> anyhow::Result<()> + Send>;

impl Worker {
    pub fn new(
        ctx: egui::Context,
        policy: Arc<RwLock<PrivacySnapshot>>,
        state_dir: PathBuf,
    ) -> Self {
        Self::start(ctx, policy, state_dir, Box::new(recycle))
    }
    fn start(
        ctx: egui::Context,
        policy: Arc<RwLock<PrivacySnapshot>>,
        state_dir: PathBuf,
        recycler: Recycler,
    ) -> Self {
        let (tx, commands) = mpsc::channel();
        let (events, rx) = mpsc::channel();
        thread::spawn(move || Actor::new(ctx, policy, state_dir, events, recycler).run(commands));
        Self { tx, rx }
    }
}

#[cfg(not(windows))]
fn recycle(_path: &Path) -> anyhow::Result<()> {
    anyhow::bail!("Bezpečné přesunutí do koše není dostupné")
}

#[cfg(windows)]
fn recycle(path: &Path) -> anyhow::Result<()> {
    crate::deletion_windows::recycle(path)
}

struct Actor {
    ctx: egui::Context,
    policy: Arc<RwLock<PrivacySnapshot>>,
    journal: PathBuf,
    entries: Vec<Entry>,
    pending: Vec<Pending>,
    next: u64,
    events: Sender<Event>,
    recycler: Recycler,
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
            journal: dir.join("deletions.json"),
            entries: vec![],
            pending: vec![],
            next: 1,
            events,
            recycler,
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
            .ok_or_else(|| anyhow::anyhow!("Chybí složka záznamu mazání"))?;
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
    fn recover(&mut self) -> anyhow::Result<()> {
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
            if entry.staged.exists() {
                match rename_no_replace(&entry.staged, &entry.original) {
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
            } else if entry.original.exists() {
                if let Err(e) = self.forget(entry.id) {
                    self.error(Some(entry.id), entry.original, e, true);
                }
            } else {
                self.error(
                    Some(entry.id),
                    entry.original,
                    "Obnovovaný soubor nebyl nalezen",
                    false,
                );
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
                Ok(Command::Delete { path, permanent }) => self.stage(path, permanent),
                Ok(Command::Undo(id)) => self.restore(id),
                Err(RecvTimeoutError::Timeout) => {}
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
        self.policy.read().is_ok_and(|p| p.allows(path))
    }
    fn stage(&mut self, path: PathBuf, permanent: bool) {
        if let Err(e) = self.try_stage(&path, permanent) {
            self.error(None, path, e, false);
        }
    }
    fn try_stage(&mut self, path: &Path, permanent: bool) -> anyhow::Result<()> {
        anyhow::ensure!(self.ready, "Záznam mazání nelze načíst");
        let meta = fs::symlink_metadata(path)?;
        anyhow::ensure!(
            meta.is_file() && !meta.file_type().is_symlink(),
            "Nelze smazat odkaz nebo adresář"
        );
        reject_reparse(path)?;
        let original = path.canonicalize()?;
        anyhow::ensure!(
            self.allowed(path) && self.allowed(&original),
            "Soubor je chráněn"
        );
        let parent = original
            .parent()
            .ok_or_else(|| anyhow::anyhow!("Chybí složka souboru"))?;
        let staged = parent.join(format!(
            ".atomimageviewer-delete-{:032x}.pending",
            rand::random::<u128>()
        ));
        let id = self.next;
        self.next = self
            .next
            .checked_add(1)
            .ok_or_else(|| anyhow::anyhow!("Vyčerpána ID mazání"))?;
        let entry = Entry {
            id,
            original: original.clone(),
            staged: staged.clone(),
            permanent,
        };
        self.entries.push(entry.clone());
        if let Err(e) = self.save() {
            self.entries.pop();
            return Err(e);
        }
        if !self.allowed(&original) || !self.allowed(&staged) {
            self.forget(id)?;
            anyhow::bail!("Soubor je chráněn");
        }
        if let Err(e) = rename_no_replace(&original, &staged) {
            self.forget(id)?;
            return Err(e.into());
        }
        if !self.allowed(&original) || !self.allowed(&staged) {
            match rename_no_replace(&staged, &original) {
                Ok(()) => {
                    self.forget(id)?;
                }
                Err(e) => anyhow::bail!("Soubor je chráněn a obnova selhala: {e}"),
            }
            anyhow::bail!("Soubor je chráněn");
        }
        let expires = Instant::now() + Duration::from_secs(10);
        self.pending.push(Pending { entry, expires });
        self.send(Event::Staged {
            id,
            path: original,
            permanent,
            expires,
        });
        Ok(())
    }
    fn restore(&mut self, id: u64) {
        let Some(index) = self.pending.iter().position(|p| p.entry.id == id) else {
            return;
        };
        let entry = self.pending.remove(index).entry;
        match rename_no_replace(&entry.staged, &entry.original) {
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
    fn commit(&mut self, id: u64) {
        let Some(index) = self.pending.iter().position(|p| p.entry.id == id) else {
            return;
        };
        let entry = self.pending.remove(index).entry;
        if !self.allowed(&entry.original) || !self.allowed(&entry.staged) {
            self.pending.push(Pending {
                entry,
                expires: Instant::now(),
            });
            self.restore(id);
            return;
        }
        if entry.permanent {
            match fs::remove_file(&entry.staged) {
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
                    });
                    self.restore(id);
                    let restored = !entry.staged.exists() && entry.original.exists();
                    self.error(Some(id), entry.original, e, restored);
                }
            }
        } else {
            match rename_no_replace(&entry.staged, &entry.original) {
                Err(e) => self.error(Some(id), entry.original, e, false),
                Ok(()) => match (self.recycler)(&entry.original) {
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
                        let restored = entry.original.exists();
                        if restored {
                            if let Err(save) = self.forget(id) {
                                self.error(Some(id), entry.original.clone(), save, true);
                            }
                        }
                        self.error(Some(id), entry.original, e, restored);
                    }
                },
            }
        }
    }
}
fn reject_reparse(path: &Path) -> anyhow::Result<()> {
    for ancestor in path.ancestors().filter(|p| !p.as_os_str().is_empty()) {
        let meta = fs::symlink_metadata(ancestor)?;
        anyhow::ensure!(!meta.file_type().is_symlink(), "Cesta obsahuje odkaz");
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            anyhow::ensure!(
                meta.file_attributes() & 0x400 == 0,
                "Cesta obsahuje reparse point"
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
        actor.recover().unwrap();
        actor.ready = true;
        actor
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
