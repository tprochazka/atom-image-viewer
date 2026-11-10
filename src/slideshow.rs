//! Mixed slideshow scheduling. All catalog and filesystem operations belong on the library worker.
use crate::{
    catalog::{Catalog, CatalogOrder},
    privacy::PrivacySnapshot,
};
use anyhow::{Context, Result, bail};
use std::{
    collections::{VecDeque, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    io::Write,
    path::{Path, PathBuf},
    sync::{
        RwLock,
        atomic::{AtomicBool, Ordering},
    },
};

#[cfg(not(test))]
fn cursor_directory() -> PathBuf {
    crate::settings::Settings::path()
        .parent()
        .unwrap()
        .to_path_buf()
}
#[cfg(test)]
thread_local! {
    static TEST_CURSOR_DIR: tempfile::TempDir = tempfile::tempdir().unwrap();
}
#[cfg(test)]
fn cursor_directory() -> PathBuf {
    TEST_CURSOR_DIR.with(|dir| dir.path().to_path_buf())
}
fn cursor_path(root: &Path) -> PathBuf {
    let mut h = DefaultHasher::new();
    root.hash(&mut h);
    cursor_directory().join(format!("cursor-{:016x}.json", h.finish()))
}
pub fn load_cursor(root: &Path) -> Option<u64> {
    serde_json::from_slice(&std::fs::read(cursor_path(root)).ok()?).ok()
}
pub fn save_cursor(root: &Path, pos: u64) -> Result<()> {
    let path = cursor_path(root);
    let dir = path.parent().context("Cursor needs a parent directory")?;
    std::fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(&serde_json::to_vec(&pos)?)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|e| e.error)?;
    Ok(())
}
fn clear_cursor(root: &Path) -> Result<()> {
    match std::fs::remove_file(cursor_path(root)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}
fn allowed(policy: &RwLock<PrivacySnapshot>, path: &Path) -> bool {
    policy.read().is_ok_and(|p| p.allows(path))
}
struct Source {
    root: PathBuf,
    db: Catalog,
    weight: u32,
    score: i64,
    last: Option<u64>,
}
#[derive(Clone)]
struct Photo {
    root: PathBuf,
    path: PathBuf,
    position: u64,
}
pub struct MixedView {
    pub path: Option<PathBuf>,
    pub next: Vec<PathBuf>,
    pub total: u64,
    pub position: u64,
    pub root: PathBuf,
}
pub struct MixedSlideshow {
    sources: Vec<Source>,
    history: VecDeque<Photo>,
    index: usize,
}
impl MixedSlideshow {
    pub fn open(
        sources: Vec<(PathBuf, u32)>,
        exif: bool,
        favorites: &[PathBuf],
        policy: &RwLock<PrivacySnapshot>,
        cancel: &AtomicBool,
        progress: impl Fn(u64),
    ) -> Result<Self> {
        let mut mix = Self {
            sources: vec![],
            history: VecDeque::new(),
            index: 0,
        };
        mix.update_sources(sources, exif, favorites, policy, cancel, progress)?;
        Ok(mix)
    }
    pub fn update_sources(
        &mut self,
        sources: Vec<(PathBuf, u32)>,
        exif: bool,
        favorites: &[PathBuf],
        policy: &RwLock<PrivacySnapshot>,
        cancel: &AtomicBool,
        progress: impl Fn(u64),
    ) -> Result<()> {
        if !sources.iter().any(|(_, w)| *w > 0) {
            bail!("Žádná složka nemá nenulovou váhu")
        }
        let mut requested = Vec::new();
        for (root, weight) in sources {
            if weight == 0 || !allowed(policy, &root) {
                continue;
            }
            // Live weight edits reuse known canonical roots and their open databases.
            // In particular, do not make an SMB metadata request for every slider tick.
            let root = if self.sources.iter().any(|source| source.root == root) {
                root
            } else {
                let Ok(root) = root.canonicalize() else {
                    continue;
                };
                if !root.is_dir() {
                    continue;
                }
                root
            };
            if !allowed(policy, &root) || requested.iter().any(|(p, _)| *p == root) {
                continue;
            }
            requested.push((root, weight.min(10_000)));
        }
        // Prepare new connections before changing the existing session.
        let mut added = Vec::new();
        for (root, weight) in &requested {
            if cancel.load(Ordering::Relaxed) {
                bail!("Catalog scan cancelled")
            }
            if self.sources.iter().any(|s| s.root == *root) {
                continue;
            }
            let result = (|| -> Result<Source> {
                if !root.join(".lumenview.sqlite").exists() {
                    Catalog::build_filtered(root, exif, &progress, cancel, |p| allowed(policy, p))?;
                }
                let mut db = Catalog::open(root)?;
                db.set_favorites(favorites)?;
                Ok(Source {
                    root: root.clone(),
                    db,
                    weight: *weight,
                    score: 0,
                    last: load_cursor(root),
                })
            })();
            if cancel.load(Ordering::Relaxed) {
                bail!("Catalog scan cancelled")
            }
            if let Ok(s) = result {
                added.push(s);
            }
        }
        let keep_current = self.history.get(self.index).is_some_and(|photo| {
            requested.iter().any(|(root, _)| *root == photo.root)
                && allowed(policy, &photo.root)
                && allowed(policy, &photo.path)
        });
        let usable = keep_current
            || requested.iter().any(|(root, _)| {
                self.sources
                    .iter()
                    .chain(added.iter())
                    .any(|s| s.root == *root && Self::candidate(s, policy).ok().flatten().is_some())
            });
        if !usable {
            bail!("Žádná dostupná složka neobsahuje odemčené fotografie")
        }
        self.sources
            .retain(|s| requested.iter().any(|(p, _)| *p == s.root));
        self.sources.extend(added);
        // Keep requested order as the stable tie breaker.
        self.sources
            .sort_by_key(|s| requested.iter().position(|(p, _)| *p == s.root).unwrap());
        for source in &mut self.sources {
            source.weight = requested.iter().find(|(p, _)| *p == source.root).unwrap().1;
            source.score = 0;
        }
        let current = self.history.get(self.index).cloned();
        self.history
            .retain(|p| self.sources.iter().any(|s| s.root == p.root));
        if let Some(current) = current.and_then(|p| {
            self.history
                .iter()
                .position(|x| x.root == p.root && x.path == p.path && x.position == p.position)
        }) {
            self.index = current;
        } else {
            self.history.clear();
            self.index = 0;
            self.consume(policy)?;
        }
        Ok(())
    }
    fn candidate(
        source: &Source,
        policy: &RwLock<PrivacySnapshot>,
    ) -> Result<Option<(u64, PathBuf)>> {
        let len = source.db.len();
        if len == 0 || !allowed(policy, &source.root) {
            return Ok(None);
        }
        let start = source.last.map(|n| (n % len + 1) % len).unwrap_or(0);
        for n in 0..len {
            let pos = (start + n) % len;
            if let Some(path) = source.db.get(pos)?
                && allowed(policy, &path)
                && path.is_file()
            {
                return Ok(Some((pos, path)));
            }
        }
        Ok(None)
    }
    fn consume(&mut self, policy: &RwLock<PrivacySnapshot>) -> Result<()> {
        let mut eligible: Vec<usize> = self
            .sources
            .iter()
            .enumerate()
            .filter(|(_, s)| s.weight > 0 && !s.db.is_empty() && allowed(policy, &s.root))
            .map(|(i, _)| i)
            .collect();
        let (i, pos, path) = loop {
            let Some(&winner) = eligible.iter().max_by(|&&a, &&b| {
                let sa = &self.sources[a];
                let sb = &self.sources[b];
                (sa.score + sa.weight as i64)
                    .cmp(&(sb.score + sb.weight as i64))
                    .then_with(|| b.cmp(&a))
            }) else {
                bail!("Žádná dostupná složka neobsahuje odemčené fotografie")
            };
            match Self::candidate(&self.sources[winner], policy) {
                Ok(Some((pos, path))) => break (winner, pos, path),
                _ => eligible.retain(|i| *i != winner),
            }
        };
        // A failed source receives no credit, and does not affect this round's sum.
        let sum: i64 = eligible
            .iter()
            .map(|i| self.sources[*i].weight as i64)
            .sum();
        save_cursor(&self.sources[i].root, pos)?;
        for index in eligible {
            let source = &mut self.sources[index];
            source.score += source.weight as i64;
        }
        let source = &mut self.sources[i];
        source.score -= sum;
        source.last = Some(pos);
        self.history.truncate(self.index.saturating_add(1));
        self.history.push_back(Photo {
            root: source.root.clone(),
            path,
            position: pos,
        });
        if self.history.len() > 512 {
            self.history.pop_front();
        }
        self.index = self.history.len() - 1;
        Ok(())
    }
    pub fn step(&mut self, delta: i64, policy: &RwLock<PrivacySnapshot>) -> Result<()> {
        for _ in 0..delta.unsigned_abs() {
            if delta < 0 {
                while self.index > 0 {
                    self.index -= 1;
                    let p = &self.history[self.index];
                    if allowed(policy, &p.root) && allowed(policy, &p.path) && p.path.is_file() {
                        break;
                    }
                }
            } else {
                let mut found = false;
                while self.index + 1 < self.history.len() {
                    self.index += 1;
                    let p = &self.history[self.index];
                    if allowed(policy, &p.root) && allowed(policy, &p.path) && p.path.is_file() {
                        found = true;
                        break;
                    }
                }
                if !found {
                    self.consume(policy)?;
                }
            }
        }
        Ok(())
    }
    pub fn view(&self, policy: &RwLock<PrivacySnapshot>) -> Result<MixedView> {
        let Some(p) = self.history.get(self.index) else {
            bail!("Prezentace neobsahuje fotografie")
        };
        let source = self
            .sources
            .iter()
            .find(|s| s.root == p.root)
            .context("Složka již není dostupná")?;
        let path = (allowed(policy, &p.root) && allowed(policy, &p.path) && p.path.is_file())
            .then(|| p.path.clone());
        let next = [self.index.checked_add(1), self.index.checked_sub(1)]
            .into_iter()
            .flatten()
            .filter_map(|i| self.history.get(i))
            .filter(|n| allowed(policy, &n.root) && allowed(policy, &n.path) && n.path.is_file())
            .map(|n| n.path.clone())
            .collect();
        Ok(MixedView {
            path,
            next,
            total: source.db.len(),
            position: p.position,
            root: p.root.clone(),
        })
    }
    pub fn jump(&mut self, value: u64, policy: &RwLock<PrivacySnapshot>) -> Result<()> {
        let current = self
            .history
            .get(self.index)
            .context("Prezentace neobsahuje fotografie")?;
        let source = self
            .sources
            .iter_mut()
            .find(|s| s.root == current.root)
            .context("Složka již není dostupná")?;
        let len = source.db.len();
        if len == 0 {
            bail!("Složka je prázdná")
        }
        let start = value.min(len - 1);
        let mut selected = None;
        for n in 0..len {
            let pos = (start + n) % len;
            if let Some(path) = source.db.get(pos)?
                && allowed(policy, &source.root)
                && allowed(policy, &path)
                && path.is_file()
            {
                selected = Some((pos, path));
                break;
            }
        }
        let (pos, path) = selected.context("Složka neobsahuje odemčené fotografie")?;
        save_cursor(&source.root, pos)?;
        source.last = Some(pos);
        self.history.truncate(self.index + 1);
        self.history.push_back(Photo {
            root: source.root.clone(),
            path,
            position: pos,
        });
        if self.history.len() > 512 {
            self.history.pop_front();
        }
        self.index = self.history.len() - 1;
        Ok(())
    }
    pub fn reorder(
        &mut self,
        order: CatalogOrder,
        descending: bool,
        policy: &RwLock<PrivacySnapshot>,
    ) -> Result<()> {
        for source in &mut self.sources {
            source.db.reorder(order, descending)?;
            clear_cursor(&source.root)?;
            source.last = None;
            source.score = 0;
        }
        self.history.clear();
        self.index = 0;
        self.consume(policy)
    }
    pub fn star(&mut self, path: &Path, value: bool) -> Result<()> {
        for source in &mut self.sources {
            if path.starts_with(&source.root) {
                source.db.set_favorite(path, value)?;
            }
        }
        Ok(())
    }
    pub fn relocate(
        &mut self,
        old: &Path,
        new: &Path,
        policy: &RwLock<PrivacySnapshot>,
    ) -> Result<()> {
        let current = self.history.get(self.index).cloned();
        for source in &mut self.sources {
            if old.starts_with(&source.root) {
                let removed_position = source.db.position_of(old)?;
                source.db.relocate(old, new)?;
                if !new.starts_with(&source.root) {
                    // Preserve the last-consumed boundary when ordering positions shift.
                    source.last = match (source.last, removed_position, source.db.len()) {
                        (_, _, 0) => None,
                        (Some(last), Some(removed), len) if removed <= last => {
                            last.checked_sub(1).map(|p| p.min(len - 1))
                        }
                        (Some(last), _, len) => Some(last.min(len - 1)),
                        (None, _, _) => None,
                    };
                    match source.last {
                        Some(position) => save_cursor(&source.root, position)?,
                        None => clear_cursor(&source.root)?,
                    }
                }
            }
        }
        self.history.clear();
        self.index = 0;
        if let Some(current) = current {
            let path = if current.path == old {
                new.to_path_buf()
            } else {
                current.path
            };
            if let Some(source) = self.sources.iter().find(|s| s.root == current.root)
                && allowed(policy, &source.root)
                && allowed(policy, &path)
                && path.is_file()
                && let Some(position) = source.db.position_of(&path)?
            {
                self.history.push_back(Photo {
                    root: source.root.clone(),
                    path,
                    position,
                });
                return Ok(());
            }
        }
        self.consume(policy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn policy() -> RwLock<PrivacySnapshot> {
        RwLock::new(PrivacySnapshot {
            folders: vec![],
            unlocked: false,
        })
    }
    fn fixture() -> (tempfile::TempDir, Vec<PathBuf>) {
        let dir = tempfile::tempdir().unwrap();
        let roots: Vec<_> = ["a", "b"]
            .iter()
            .map(|n| {
                let root = dir.path().join(n);
                std::fs::create_dir(&root).unwrap();
                for i in 0..4 {
                    std::fs::write(root.join(format!("{i}.jpg")), b"image").unwrap();
                }
                root.canonicalize().unwrap()
            })
            .collect();
        (dir, roots)
    }
    fn cleanup(roots: &[PathBuf]) {
        for root in roots {
            let _ = std::fs::remove_file(cursor_path(root));
        }
    }
    fn open(
        roots: &[PathBuf],
        weights: [u32; 2],
        policy: &RwLock<PrivacySnapshot>,
    ) -> MixedSlideshow {
        MixedSlideshow::open(
            roots.iter().cloned().zip(weights).collect(),
            false,
            &[],
            policy,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap()
    }
    #[test]
    fn weighted_schedule_and_history_replay() {
        let (_dir, roots) = fixture();
        let policy = policy();
        let mut mix = open(&roots, [1, 1], &policy);
        let mut sequence = vec![mix.view(&policy).unwrap().root];
        for _ in 0..7 {
            mix.step(1, &policy).unwrap();
            sequence.push(mix.view(&policy).unwrap().root);
        }
        assert!(sequence.windows(2).all(|x| x[0] != x[1]));
        let last = roots.iter().map(|r| load_cursor(r)).collect::<Vec<_>>();
        let previous = mix.history[mix.index - 1].path.clone();
        mix.step(-1, &policy).unwrap();
        assert_eq!(mix.view(&policy).unwrap().path.unwrap(), previous);
        mix.step(1, &policy).unwrap();
        assert_eq!(
            roots.iter().map(|r| load_cursor(r)).collect::<Vec<_>>(),
            last
        );
        let current = mix.view(&policy).unwrap().path;
        mix.update_sources(
            vec![(roots[0].clone(), 2), (roots[1].clone(), 1)],
            false,
            &[],
            &policy,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        assert_eq!(mix.view(&policy).unwrap().path, current);
        let mut counts = [0, 0];
        for _ in 0..30 {
            mix.step(1, &policy).unwrap();
            let root = mix.view(&policy).unwrap().root;
            counts[usize::from(root == roots[1])] += 1;
        }
        assert_eq!(counts, [20, 10]);
        cleanup(&roots);
    }
    #[test]
    fn cursors_resume_and_locked_sources_are_skipped() {
        let (_dir, roots) = fixture();
        let policy = policy();
        let mut mix = open(&roots, [1, 1], &policy);
        assert_eq!(load_cursor(&roots[0]), Some(0));
        assert_eq!(load_cursor(&roots[1]), None);
        mix.step(1, &policy).unwrap();
        assert_eq!(load_cursor(&roots[1]), Some(0));
        drop(mix);
        let mix = open(&roots, [1, 1], &policy);
        assert_eq!(mix.view(&policy).unwrap().position, 1);
        drop(mix);
        *policy.write().unwrap() = PrivacySnapshot {
            folders: vec![roots[0].clone()],
            unlocked: false,
        };
        let mix = open(&roots, [1, 1], &policy);
        assert_eq!(mix.view(&policy).unwrap().root, roots[1]);
        drop(mix);
        *policy.write().unwrap() = PrivacySnapshot {
            folders: roots.clone(),
            unlocked: false,
        };
        assert!(
            MixedSlideshow::open(
                roots.iter().cloned().map(|p| (p, 1)).collect(),
                false,
                &[],
                &policy,
                &AtomicBool::new(false),
                |_| {}
            )
            .is_err()
        );
        cleanup(&roots);
    }
    #[test]
    fn unavailable_sources_and_weight_changes_do_not_advance_cursors() {
        let (_dir, roots) = fixture();
        let policy = policy();
        let mut mix = open(&roots, [1, 1], &policy);
        let before: Vec<_> = roots.iter().map(|r| load_cursor(r)).collect();
        let current = mix.view(&policy).unwrap().path;
        mix.update_sources(
            vec![(roots[0].clone(), 7), (roots[1].clone(), 2)],
            false,
            &[],
            &policy,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        assert_eq!(
            before,
            roots.iter().map(|r| load_cursor(r)).collect::<Vec<_>>()
        );
        assert_eq!(current, mix.view(&policy).unwrap().path);
        assert!(
            mix.update_sources(
                vec![(roots[0].clone(), 0), (roots[1].clone(), 0)],
                false,
                &[],
                &policy,
                &AtomicBool::new(false),
                |_| {}
            )
            .is_err()
        );
        assert_eq!(current, mix.view(&policy).unwrap().path);
        // An existing catalog whose files disappear is skipped without blocking the mix.
        for i in 0..4 {
            std::fs::remove_file(roots[1].join(format!("{i}.jpg"))).unwrap();
        }
        for _ in 0..5 {
            mix.step(1, &policy).unwrap();
            assert_eq!(mix.view(&policy).unwrap().root, roots[0]);
        }
    }
    #[test]
    fn reorder_clears_other_persisted_cursors() {
        let (_dir, roots) = fixture();
        let policy = policy();
        let mut mix = open(&roots, [1, 1], &policy);
        for _ in 0..3 {
            mix.step(1, &policy).unwrap();
        }
        mix.reorder(CatalogOrder::Name, true, &policy).unwrap();
        let selected = mix.view(&policy).unwrap().root;
        let other = roots.iter().find(|r| **r != selected).unwrap();
        assert_eq!(load_cursor(other), None);
        drop(mix);
        let reopened = open(&roots, [1, 1], &policy);
        assert!(
            reopened
                .sources
                .iter()
                .find(|s| s.root == *other)
                .unwrap()
                .last
                .is_none()
                || reopened.view(&policy).unwrap().root == *other
                    && reopened.view(&policy).unwrap().position == 0
        );
    }
    #[test]
    fn relocation_discards_stale_history_and_selects_valid_index() {
        let (dir, roots) = fixture();
        let policy = policy();
        let mut mix = open(&roots, [1, 1], &policy);
        mix.step(1, &policy).unwrap();
        mix.step(1, &policy).unwrap();
        let old = mix.view(&policy).unwrap().path.unwrap();
        let destination = dir.path().join("moved.jpg");
        std::fs::rename(&old, &destination).unwrap();
        mix.relocate(&old, &destination, &policy).unwrap();
        let view = mix.view(&policy).unwrap();
        assert!(view.path.unwrap().is_file());
        assert!(view.position < view.total);
        assert_eq!(mix.history.len(), 1);
    }
    #[test]
    fn relocation_preserves_consumed_boundary_after_removal() {
        let (dir, roots) = fixture();
        let policy = policy();
        let mut mix = MixedSlideshow::open(
            vec![(roots[0].clone(), 1)],
            false,
            &[],
            &policy,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        mix.step(1, &policy).unwrap();
        mix.step(1, &policy).unwrap();
        assert_eq!(mix.view(&policy).unwrap().position, 2);
        let old = roots[0].join("0.jpg");
        let dest = dir.path().join("removed.jpg");
        std::fs::rename(&old, &dest).unwrap();
        mix.relocate(&old, &dest, &policy).unwrap();
        assert_eq!(load_cursor(&roots[0]), Some(1));
        assert_eq!(
            mix.view(&policy)
                .unwrap()
                .path
                .unwrap()
                .file_name()
                .unwrap(),
            "2.jpg"
        );
        mix.step(1, &policy).unwrap();
        assert_eq!(
            mix.view(&policy)
                .unwrap()
                .path
                .unwrap()
                .file_name()
                .unwrap(),
            "3.jpg"
        );

        let old = mix.view(&policy).unwrap().path.unwrap();
        let dest = dir.path().join("removed-current.jpg");
        std::fs::rename(&old, &dest).unwrap();
        mix.relocate(&old, &dest, &policy).unwrap();
        // The removed item was last in the folder, so the next item wraps.
        assert_eq!(
            mix.view(&policy)
                .unwrap()
                .path
                .unwrap()
                .file_name()
                .unwrap(),
            "1.jpg"
        );
    }
}
