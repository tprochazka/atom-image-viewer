//! Mixed slideshow scheduling. All catalog and filesystem operations belong on the library worker.
use crate::{
    catalog::{Catalog, CatalogOrder},
    privacy::PrivacySnapshot,
    settings::Settings,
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

fn cursor_path(root: &Path) -> PathBuf {
    let mut h = DefaultHasher::new();
    root.hash(&mut h);
    Settings::path()
        .parent()
        .unwrap()
        .join(format!("cursor-{:016x}.json", h.finish()))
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
            let Ok(root) = root.canonicalize() else {
                continue;
            };
            if !root.is_dir()
                || !allowed(policy, &root)
                || requested.iter().any(|(p, _)| *p == root)
            {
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
        let usable = requested.iter().any(|(root, _)| {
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
        if len == 0 || !source.root.is_dir() || !allowed(policy, &source.root) {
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
        let mut candidates = Vec::new();
        for (i, s) in self.sources.iter().enumerate() {
            if let Ok(Some((pos, path))) = Self::candidate(s, policy) {
                candidates.push((i, pos, path));
            }
        }
        if candidates.is_empty() {
            bail!("Žádná dostupná složka neobsahuje odemčené fotografie")
        }
        let sum: i64 = candidates
            .iter()
            .map(|(i, _, _)| self.sources[*i].weight as i64)
            .sum();
        for (i, _, _) in &candidates {
            self.sources[*i].score += self.sources[*i].weight as i64;
        }
        let winner = candidates
            .iter()
            .enumerate()
            .max_by(|(a, (i, _, _)), (b, (j, _, _))| {
                self.sources[*i]
                    .score
                    .cmp(&self.sources[*j].score)
                    .then_with(|| b.cmp(a))
            })
            .unwrap()
            .0;
        let (i, pos, path) = candidates.swap_remove(winner);
        let source = &mut self.sources[i];
        save_cursor(&source.root, pos)?;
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
    pub fn relocate(&mut self, old: &Path, new: &Path) -> Result<()> {
        for source in &mut self.sources {
            if old.starts_with(&source.root) {
                source.db.relocate(old, new)?;
                source.last = source
                    .last
                    .map(|p| p.min(source.db.len().saturating_sub(1)));
            }
        }
        for photo in &mut self.history {
            if photo.path == old {
                photo.path = new.to_path_buf();
            }
        }
        self.history
            .retain(|p| p.path != new || new.starts_with(&p.root));
        self.index = self.index.min(self.history.len().saturating_sub(1));
        Ok(())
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
}
