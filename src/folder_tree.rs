use crate::privacy::PrivacySnapshot;
use eframe::egui;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, RwLock, mpsc},
};

type Job = (u64, PathBuf);
#[derive(Default)]
struct Queue {
    jobs: VecDeque<Job>,
    shutdown: bool,
}
struct Reply {
    generation: u64,
    path: PathBuf,
    children: Vec<PathBuf>,
    allowed: bool,
    truncated: bool,
    failed: bool,
}

pub struct FolderTree {
    pub open: bool,
    root: Option<PathBuf>,
    current: Option<PathBuf>,
    denied: HashSet<PathBuf>,
    failed: HashSet<PathBuf>,
    truncated: HashSet<PathBuf>,
    expanded: HashSet<PathBuf>,
    children: HashMap<PathBuf, Vec<PathBuf>>,
    pending: HashSet<PathBuf>,
    generation: u64,
    identity: Option<(bool, Vec<PathBuf>)>,
    slot: Arc<(Mutex<Queue>, Condvar)>,
    rx: mpsc::Receiver<Reply>,
    choice: Option<PathBuf>,
}
impl FolderTree {
    pub fn new(ctx: egui::Context, policy: Arc<RwLock<PrivacySnapshot>>) -> Self {
        ctx.animate_bool_with_time(egui::Id::unique("folder-drawer-animation"), false, 0.0);
        let slot: Arc<(Mutex<Queue>, Condvar)> =
            Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let work = slot.clone();
        let (tx, rx) = mpsc::sync_channel(8);
        std::thread::spawn(move || {
            loop {
                let (lock, cv) = &*work;
                let mut job = lock.lock().unwrap();
                while job.jobs.is_empty() && !job.shutdown {
                    job = cv.wait(job).unwrap();
                }
                if job.shutdown {
                    break;
                }
                let (generation, path) = job.jobs.pop_front().unwrap();
                drop(job);
                let mut children = Vec::new();
                let mut truncated = false;
                let mut failed = false;
                let allowed = policy.read().is_ok_and(|p| p.allows(&path));
                let entries = if allowed {
                    match std::fs::read_dir(&path) {
                        Ok(entries) => Some(entries),
                        Err(_) => {
                            failed = true;
                            None
                        }
                    }
                } else {
                    None
                };
                if let Some(entries) = entries {
                    for (index, entry) in entries.flatten().enumerate() {
                        if index == 4096 {
                            truncated = true;
                            break;
                        }
                        let child = entry.path();
                        if entry
                            .file_type()
                            .is_ok_and(|t| t.is_dir() && !t.is_symlink())
                            && policy.read().is_ok_and(|p| p.allows(&child))
                        {
                            children.push(child);
                        }
                    }
                }
                children.sort_by_key(|p| {
                    p.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_lowercase()
                });
                if tx
                    .send(Reply {
                        generation,
                        path,
                        children,
                        allowed,
                        truncated,
                        failed,
                    })
                    .is_err()
                {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self {
            open: false,
            root: None,
            current: None,
            denied: HashSet::new(),
            failed: HashSet::new(),
            truncated: HashSet::new(),
            expanded: HashSet::new(),
            children: HashMap::new(),
            pending: HashSet::new(),
            generation: 0,
            identity: None,
            slot,
            rx,
            choice: None,
        }
    }
    fn request(&mut self, path: PathBuf) {
        if self.children.contains_key(&path)
            || self.pending.contains(&path)
            || self.denied.contains(&path)
            || self.failed.contains(&path)
        {
            return;
        }
        let (lock, cv) = &*self.slot;
        let mut slot = lock.lock().unwrap();
        if slot.jobs.len() >= 64 {
            return;
        }
        slot.jobs.push_back((self.generation, path.clone()));
        self.pending.insert(path);
        cv.notify_one();
    }
    fn reset(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.children.clear();
        self.pending.clear();
        self.denied.clear();
        self.failed.clear();
        self.truncated.clear();
        if let Ok(mut queue) = self.slot.0.lock() {
            queue.jobs.clear();
        }
    }
    pub fn take_choice(&mut self) -> Option<PathBuf> {
        self.choice.take()
    }
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        policy: &Arc<RwLock<PrivacySnapshot>>,
        current: Option<&Path>,
        bounds: egui::Rect,
        reduce_motion: bool,
    ) {
        let animation_id = egui::Id::unique("folder-drawer-animation");
        if !self.open {
            ctx.animate_bool_with_time(animation_id, false, 0.0);
            return;
        }
        let identity = policy.read().ok().map(|p| (p.unlocked, p.folders.clone()));
        if self.identity != identity {
            self.identity = identity;
            self.reset();
        }
        if self.current.as_deref() != current {
            self.current = current.map(Path::to_path_buf);
            self.root = self.current.clone();
            self.expanded.clear();
            self.reset();
            if let Some(root) = &self.root {
                self.expanded.insert(root.clone());
            }
        }
        while let Ok(reply) = self.rx.try_recv() {
            if reply.generation == self.generation {
                self.pending.remove(&reply.path);
                if reply.failed {
                    self.failed.insert(reply.path);
                } else if reply.allowed {
                    if reply.truncated {
                        self.truncated.insert(reply.path.clone());
                    }
                    self.children.insert(reply.path, reply.children);
                } else {
                    self.denied.insert(reply.path);
                }
            }
        }
        let root = self.root.clone();
        if let Some(root) = &root {
            self.request(root.clone());
        }
        let animation = if reduce_motion {
            ctx.animate_bool_with_time(animation_id, true, 0.0)
        } else {
            ctx.animate_bool_with_time(animation_id, true, 0.24)
        };
        if animation < 1.0 {
            ctx.request_repaint();
        }
        let width = 270.0_f32.min(bounds.width());
        egui::Area::new(egui::Id::unique("folder-drawer"))
            .order(egui::Order::Foreground)
            .fixed_pos(bounds.left_top() + egui::vec2(-width * (1.0 - animation), 0.0))
            .constrain(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(29, 35, 38))
                    .inner_margin(8)
                    .show(ui, |ui| {
                        ui.set_min_size(egui::vec2(width, bounds.height()));
                        ui.set_max_size(egui::vec2(width, bounds.height()));
                        ui.horizontal(|ui| {
                            ui.strong("Složky");
                            if ui.button("Obnovit").clicked() {
                                self.reset();
                            }
                            if ui.button("×").clicked() {
                                self.open = false;
                            }
                        });
                        match root.as_ref() {
                            None => {
                                ui.label("Není vybrána žádná složka.");
                            }
                            Some(root) if self.denied.contains(root) => {
                                ui.label("Složka není přístupná.");
                            }
                            Some(root) if self.failed.contains(root) => {
                                ui.label("Složku se nepodařilo načíst. Zkuste ji obnovit.");
                            }
                            Some(root) if !self.children.contains_key(root) => {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label("Načítám složky…");
                                });
                            }
                            Some(root) => {
                                if let Some(parent) =
                                    root.parent().filter(|p| !p.as_os_str().is_empty())
                                    && ui.button("↑ Nadřazená složka").clicked()
                                {
                                    self.root = Some(parent.to_path_buf());
                                    self.expanded.insert(parent.to_path_buf());
                                }
                                egui::ScrollArea::vertical().show(ui, |ui| {
                                    self.node(ui, root.clone(), 0);
                                });
                            }
                        }
                    });
            });
    }
    fn node(&mut self, ui: &mut egui::Ui, path: PathBuf, depth: usize) {
        let expanded = self.expanded.contains(&path);
        ui.horizontal(|ui| {
            ui.add_space((depth.min(12) as f32) * 12.0);
            let (arrow, response) =
                ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::click());
            response.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::Button,
                    ui.is_enabled(),
                    if expanded {
                        "Sbalit složku"
                    } else {
                        "Rozbalit složku"
                    },
                )
            });
            let center = arrow.center();
            let points = if expanded {
                [
                    center + egui::vec2(-4.0, -2.0),
                    center + egui::vec2(0.0, 3.0),
                    center + egui::vec2(4.0, -2.0),
                ]
            } else {
                [
                    center + egui::vec2(-2.0, -4.0),
                    center + egui::vec2(3.0, 0.0),
                    center + egui::vec2(-2.0, 4.0),
                ]
            };
            ui.painter().add(egui::Shape::line(
                points.to_vec(),
                egui::Stroke::new(1.5, ui.visuals().text_color()),
            ));
            if response.on_hover_text("Rozbalit / sbalit složku").clicked() {
                if expanded {
                    self.expanded.remove(&path);
                } else {
                    self.expanded.insert(path.clone());
                }
            }
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy();
            if ui
                .selectable_label(self.root.as_ref() == Some(&path), name)
                .on_hover_text(path.display().to_string())
                .clicked()
            {
                self.choice = Some(path.clone());
            }
        });
        if self.expanded.contains(&path) {
            self.request(path.clone());
            if let Some(children) = self.children.get(&path).cloned() {
                for child in children {
                    self.node(ui, child, depth + 1);
                }
                if self.truncated.contains(&path) {
                    ui.small("Prozkoumáno pouze prvních 4096 položek složky.");
                }
            }
        }
    }
}

impl Drop for FolderTree {
    fn drop(&mut self) {
        let (lock, cv) = &*self.slot;
        if let Ok(mut queue) = lock.lock() {
            queue.shutdown = true;
            cv.notify_one();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn worker_filters_protected_directories_and_denied_roots() {
        let dir = tempfile::tempdir().unwrap();
        let public = dir.path().join("public");
        let secret = dir.path().join("secret");
        std::fs::create_dir(&public).unwrap();
        std::fs::create_dir(&secret).unwrap();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            unlocked: false,
            folders: vec![secret.clone()],
        }));
        let mut tree = FolderTree::new(egui::Context::default(), policy);
        tree.request(dir.path().to_path_buf());
        let result = tree.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(result.allowed);
        assert!(result.children.contains(&public));
        assert!(!result.children.contains(&secret));
        tree.request(secret);
        let result = tree.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(!result.allowed);
        assert!(result.children.is_empty());
    }
    #[test]
    fn queued_distinct_branches_both_complete() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("one");
        let second = dir.path().join("two");
        std::fs::create_dir(&first).unwrap();
        std::fs::create_dir(&second).unwrap();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            unlocked: true,
            folders: vec![],
        }));
        let mut tree = FolderTree::new(egui::Context::default(), policy);
        tree.request(first.clone());
        tree.request(second.clone());
        let a = tree.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let b = tree.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(
            HashSet::from([a.path, b.path]),
            HashSet::from([first, second])
        );
    }
    #[test]
    fn open_drawer_renders_while_root_is_pending() {
        let ctx = egui::Context::default();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            unlocked: true,
            folders: vec![],
        }));
        let mut tree = FolderTree::new(ctx.clone(), policy.clone());
        let path = PathBuf::from("pending-root");
        tree.root = Some(path.clone());
        tree.current = Some(path.clone());
        tree.identity = Some((true, vec![]));
        tree.pending.insert(path.clone());
        tree.open = true;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let ctx = ui.ctx();
            tree.show(ctx, &policy, Some(&path), ctx.content_rect(), true);
        });
        output.textures_delta.clear();
        assert!(
            !output.shapes.is_empty(),
            "drawer must render before filesystem reply"
        );
        assert!(tree.pending.contains(&path));
        assert!(!tree.children.contains_key(&path));
    }
}
