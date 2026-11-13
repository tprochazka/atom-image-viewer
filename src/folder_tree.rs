use crate::privacy::PrivacySnapshot;
use eframe::egui;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, RwLock, mpsc},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JobKind {
    Listing,
    Favorite,
    Choice,
    Parent,
    AddFavorite,
}
type Job = (u64, PathBuf, JobKind);
#[derive(Default)]
struct Queue {
    jobs: VecDeque<Job>,
    shutdown: bool,
}
struct Reply {
    generation: u64,
    path: PathBuf,
    kind: JobKind,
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
    favorites: Vec<PathBuf>,
    favorites_change: Option<Vec<PathBuf>>,
    show_favorites: bool,
    path_input: String,
    valid_favorites: HashSet<PathBuf>,
    rejected_favorites: HashSet<PathBuf>,
    pending_favorites: HashSet<PathBuf>,
    pending_choice: Option<PathBuf>,
    pending_parent: Option<PathBuf>,
    pending_add_favorite: Option<PathBuf>,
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
                let (generation, path, kind) = job.jobs.pop_front().unwrap();
                drop(job);
                let mut children = Vec::new();
                let mut truncated = false;
                let mut failed = false;
                // Never hold the policy lock during filesystem resolution.
                let snapshot = policy.read().ok().map(|p| p.clone());
                let allowed = snapshot.as_ref().is_some_and(|p| p.allows(&path))
                    && (kind == JobKind::Listing || path.is_dir());
                let entries = if allowed && kind == JobKind::Listing {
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
                            && snapshot.as_ref().is_some_and(|p| p.allows(&child))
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
                        kind,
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
            favorites: Vec::new(),
            favorites_change: None,
            show_favorites: false,
            path_input: String::new(),
            valid_favorites: HashSet::new(),
            rejected_favorites: HashSet::new(),
            pending_favorites: HashSet::new(),
            pending_choice: None,
            pending_parent: None,
            pending_add_favorite: None,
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
        if self.enqueue(path.clone(), JobKind::Listing) {
            self.pending.insert(path);
        }
    }
    fn enqueue(&self, path: PathBuf, kind: JobKind) -> bool {
        let (lock, cv) = &*self.slot;
        let mut slot = lock.lock().unwrap();
        if slot.jobs.len() >= 64 {
            return false;
        }
        slot.jobs.push_back((self.generation, path, kind));
        cv.notify_one();
        true
    }
    fn validate_choice(&mut self, path: PathBuf) {
        self.pending_choice = None;
        if path.is_absolute() && self.enqueue(path.clone(), JobKind::Choice) {
            self.pending_choice = Some(path);
        }
    }
    fn apply_reply(&mut self, reply: Reply) {
        if reply.generation != self.generation {
            return;
        }
        match reply.kind {
            JobKind::Listing => {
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
            JobKind::Favorite => {
                self.pending_favorites.remove(&reply.path);
                if self.favorites.contains(&reply.path) {
                    if reply.allowed {
                        self.valid_favorites.insert(reply.path);
                    } else {
                        self.rejected_favorites.insert(reply.path);
                    }
                }
            }
            JobKind::Choice => {
                if self.pending_choice.as_ref() == Some(&reply.path) {
                    self.pending_choice = None;
                    if reply.allowed {
                        self.choice = Some(reply.path);
                    }
                }
            }
            JobKind::Parent => {
                if self.pending_parent.as_ref() == Some(&reply.path) {
                    self.pending_parent = None;
                    if reply.allowed {
                        self.root = Some(reply.path.clone());
                        self.expanded.insert(reply.path);
                    }
                }
            }
            JobKind::AddFavorite => {
                if self.pending_add_favorite.as_ref() == Some(&reply.path) {
                    self.pending_add_favorite = None;
                    if reply.allowed && !self.favorites.contains(&reply.path) {
                        self.valid_favorites.insert(reply.path.clone());
                        self.favorites.push(reply.path);
                        self.favorites_change = Some(self.favorites.clone());
                    }
                }
            }
        }
    }
    fn reset(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.children.clear();
        self.pending.clear();
        self.denied.clear();
        self.failed.clear();
        self.truncated.clear();
        self.valid_favorites.clear();
        self.rejected_favorites.clear();
        self.pending_favorites.clear();
        self.pending_choice = None;
        self.pending_parent = None;
        self.pending_add_favorite = None;
        self.choice = None;
        if let Ok(mut queue) = self.slot.0.lock() {
            queue.jobs.clear();
        }
    }
    pub fn take_choice(&mut self) -> Option<PathBuf> {
        self.choice.take()
    }
    pub fn set_favorites(&mut self, favorites: Vec<PathBuf>) {
        if self.favorites != favorites {
            self.valid_favorites.retain(|p| favorites.contains(p));
            self.rejected_favorites.retain(|p| favorites.contains(p));
            self.favorites = favorites;
        }
    }
    pub fn take_favorites_change(&mut self) -> Option<Vec<PathBuf>> {
        self.favorites_change.take()
    }
    pub fn visible_width(
        &self,
        ctx: &egui::Context,
        bounds: egui::Rect,
        reduce_motion: bool,
    ) -> f32 {
        let animation = ctx.animate_bool_with_time(
            egui::Id::unique("folder-drawer-animation"),
            self.open,
            if reduce_motion { 0.0 } else { 0.24 },
        );
        if animation > 0.0 && animation < 1.0 {
            ctx.request_repaint();
        }
        300.0_f32.min(bounds.width().max(0.0)) * animation
    }
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        policy: &Arc<RwLock<PrivacySnapshot>>,
        current: Option<&Path>,
        bounds: egui::Rect,
        reduce_motion: bool,
    ) {
        let visible = self.visible_width(ctx, bounds, reduce_motion);
        if visible <= 0.0 {
            return;
        }
        let identity = policy.read().ok().map(|p| (p.unlocked, p.folders.clone()));
        if self.identity != identity {
            self.identity = identity;
            self.reset();
        }
        if self.current.as_deref() != current {
            self.current = current.map(Path::to_path_buf);
            self.path_input = current
                .map(crate::path_display::display_path)
                .unwrap_or_default();
            let within_root = match (&self.root, current) {
                (Some(root), Some(current)) => current.starts_with(root),
                _ => false,
            };
            if !within_root {
                self.root = self.current.clone();
                self.expanded.clear();
                self.reset();
            }
            if let Some(current) = current
                && let Some(root) = &self.root
            {
                for ancestor in current.ancestors() {
                    if !ancestor.starts_with(root) {
                        break;
                    }
                    self.expanded.insert(ancestor.to_path_buf());
                }
            }
        }
        while let Ok(reply) = self.rx.try_recv() {
            self.apply_reply(reply);
        }
        if self.show_favorites {
            for path in self.favorites.clone() {
                if !self.valid_favorites.contains(&path)
                    && !self.rejected_favorites.contains(&path)
                    && !self.pending_favorites.contains(&path)
                    && self.enqueue(path.clone(), JobKind::Favorite)
                {
                    self.pending_favorites.insert(path);
                }
            }
        }
        let root = self.root.clone();
        if !self.show_favorites
            && let Some(root) = &root
        {
            self.request(root.clone());
        }
        let width = 300.0_f32.min(bounds.width().max(0.0));
        egui::Area::new(egui::Id::unique("folder-drawer"))
            .order(egui::Order::Foreground)
            .fixed_pos(bounds.left_top() + egui::vec2(visible - width, 0.0))
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(bounds));
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(29, 35, 38))
                    .inner_margin(10)
                    .show(ui, |ui| {
                        ui.set_min_size(egui::vec2(
                            (width - 20.0).max(0.0),
                            (bounds.height() - 20.0).max(0.0),
                        ));
                        ui.set_max_size(egui::vec2(
                            (width - 20.0).max(0.0),
                            (bounds.height() - 20.0).max(0.0),
                        ));
                        ui.horizontal(|ui| {
                            ui.strong(if self.show_favorites {
                                "Oblíbené složky"
                            } else {
                                "Složky"
                            });
                            if Self::star_button(ui, self.show_favorites, "Strom / oblíbené složky")
                                .on_hover_text("Strom / oblíbené složky")
                                .clicked()
                            {
                                self.show_favorites = !self.show_favorites;
                            }
                            if ui.button("Obnovit").on_hover_text("Obnovit").clicked() {
                                self.reset();
                            }
                            if ui.button("x").on_hover_text("Zavřít").clicked() {
                                self.open = false;
                            }
                        });
                        ui.add_space(5.0);
                        ui.horizontal(|ui| {
                            let input_width = (ui.available_width() - 34.0).max(20.0);
                            let response = ui.add_sized(
                                [input_width, 28.0],
                                egui::TextEdit::singleline(&mut self.path_input)
                                    .id(egui::Id::unique("folder-path-input"))
                                    .hint_text("Cesta ke složce"),
                            );
                            if response.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                            {
                                let path = PathBuf::from(self.path_input.trim());
                                self.validate_choice(path);
                            }
                            let favorite =
                                current.is_some_and(|p| self.favorites.iter().any(|f| f == p));
                            if Self::star_button(
                                ui,
                                favorite,
                                "Přidat / odebrat aktuální složku z oblíbených",
                            )
                            .on_hover_text("Přidat / odebrat aktuální složku z oblíbených")
                            .clicked()
                                && let Some(path) = current
                            {
                                if favorite {
                                    self.favorites.retain(|f| f != path);
                                    self.valid_favorites.remove(path);
                                    self.pending_add_favorite = None;
                                    self.favorites_change = Some(self.favorites.clone());
                                } else if self.enqueue(path.to_path_buf(), JobKind::AddFavorite) {
                                    self.pending_add_favorite = Some(path.to_path_buf());
                                }
                            }
                        });
                        ui.add_space(6.0);
                        ui.separator();
                        if self.show_favorites {
                            let favorites: Vec<_> = self
                                .favorites
                                .iter()
                                .filter(|p| self.valid_favorites.contains(*p))
                                .cloned()
                                .collect();
                            egui::ScrollArea::vertical().show(ui, |ui| {
                                if favorites.is_empty() {
                                    ui.label("Žádné oblíbené složky.");
                                }
                                for path in favorites {
                                    self.folder_row(ui, &path, 0, false);
                                }
                            });
                        } else {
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
                                Some(root) => {
                                    if let Some(parent) =
                                        root.parent().filter(|p| !p.as_os_str().is_empty())
                                        && ui.button("Nadřazená složka").clicked()
                                        && self.enqueue(parent.to_path_buf(), JobKind::Parent)
                                    {
                                        self.pending_parent = Some(parent.to_path_buf());
                                    }
                                    egui::ScrollArea::vertical().show(ui, |ui| {
                                        self.node(ui, root.clone(), 0);
                                    });
                                }
                            }
                        }
                    });
            });
    }
    fn star_button(ui: &mut egui::Ui, active: bool, label: &str) -> egui::Response {
        let (rect, response) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::click());
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
        let visuals = ui.style().interact(&response);
        if response.hovered() || active {
            ui.painter().rect_filled(rect, 4.0, visuals.bg_fill);
        }
        let points: Vec<_> = (0..10)
            .map(|i| {
                let angle = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
                let radius = if i % 2 == 0 { 9.0 } else { 4.0 };
                rect.center() + egui::vec2(angle.cos(), angle.sin()) * radius
            })
            .collect();
        let color = if active {
            egui::Color32::from_rgb(237, 190, 95)
        } else {
            visuals.fg_stroke.color
        };
        if active {
            for i in 0..points.len() {
                ui.painter().add(egui::Shape::convex_polygon(
                    vec![rect.center(), points[i], points[(i + 1) % points.len()]],
                    color,
                    egui::Stroke::NONE,
                ));
            }
        }
        let mut outline = points;
        outline.push(outline[0]);
        ui.painter()
            .add(egui::Shape::line(outline, egui::Stroke::new(1.5, color)));
        response
    }
    fn folder_row(&mut self, ui: &mut egui::Ui, path: &Path, depth: usize, tree: bool) {
        let expanded = self.expanded.contains(path);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let indent = depth.min(12) as f32 * 14.0;
            if indent > 0.0 {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(indent, 26.0), egui::Sense::hover());
                let stroke = egui::Stroke::new(1.0, egui::Color32::from_gray(75));
                for level in 0..depth.min(12) {
                    let x = rect.left() + level as f32 * 14.0 + 7.0;
                    ui.painter().line_segment(
                        [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
                        stroke,
                    );
                }
            }
            if tree {
                let (arrow, response) =
                    ui.allocate_exact_size(egui::vec2(20.0, 26.0), egui::Sense::click());
                let c = arrow.center();
                let points = if expanded {
                    [
                        c + egui::vec2(-4.0, -2.0),
                        c + egui::vec2(0.0, 2.0),
                        c + egui::vec2(4.0, -2.0),
                    ]
                } else {
                    [
                        c + egui::vec2(-2.0, -4.0),
                        c + egui::vec2(2.0, 0.0),
                        c + egui::vec2(-2.0, 4.0),
                    ]
                };
                ui.painter().add(egui::Shape::line(
                    points.to_vec(),
                    egui::Stroke::new(1.5, ui.visuals().text_color()),
                ));
                if response.on_hover_text("Rozbalit / sbalit složku").clicked() {
                    if expanded {
                        self.expanded.remove(path);
                    } else {
                        self.expanded.insert(path.to_path_buf());
                    }
                }
            }
            let (icon, _) = ui.allocate_exact_size(egui::vec2(19.0, 26.0), egui::Sense::hover());
            let c = icon.center();
            let color = egui::Color32::from_rgb(225, 177, 91);
            ui.painter().rect_filled(
                egui::Rect::from_min_max(c + egui::vec2(-8.0, -4.0), c + egui::vec2(8.0, 6.0)),
                2.0,
                color,
            );
            ui.painter().rect_filled(
                egui::Rect::from_min_max(c + egui::vec2(-8.0, -6.0), c + egui::vec2(-1.0, -2.0)),
                1.0,
                color,
            );
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy();
            if ui
                .selectable_label(self.current.as_deref() == Some(path), name)
                .on_hover_text(path.display().to_string())
                .clicked()
            {
                self.choice = Some(path.to_path_buf());
            }
        });
    }
    fn node(&mut self, ui: &mut egui::Ui, path: PathBuf, depth: usize) {
        self.folder_row(ui, &path, depth, true);
        if self.expanded.contains(&path) {
            self.request(path.clone());
            if let Some(children) = self.children.get(&path).cloned() {
                for child in children {
                    self.node(ui, child, depth + 1);
                }
                if self.truncated.contains(&path) {
                    ui.small("Prozkoumáno pouze prvních 4096 položek složky.");
                }
            } else if self.pending.contains(&path) {
                ui.spinner();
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
    fn address_row_stays_at_top_of_drawer_and_inside_bounds() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        let ctx = egui::Context::default();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            unlocked: true,
            folders: vec![],
        }));
        let mut tree = FolderTree::new(ctx.clone(), policy.clone());
        tree.open = true;
        let bounds = egui::Rect::from_min_max(egui::pos2(0.0, 48.0), egui::pos2(1280.0, 820.0));
        for frame in 0..3 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 820.0),
                    )),
                    ..Default::default()
                },
                |ui| tree.show(ui.ctx(), &policy, Some(&path), bounds, true),
            );
            output.textures_delta.clear();
            if frame > 0 {
                let input = ctx
                    .read_response(egui::Id::unique("folder-path-input"))
                    .unwrap()
                    .rect;
                assert!(
                    input.top() >= bounds.top() && input.bottom() < bounds.top() + 100.0,
                    "address field pushed below header: {input:?}"
                );
                assert!(
                    input.right() <= 300.0 && input.left() >= 0.0,
                    "input outside drawer: {input:?}"
                );
            }
        }
    }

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
    fn rejected_and_stale_validation_never_selects_or_exposes_paths() {
        let dir = tempfile::tempdir().unwrap();
        let secret = dir.path().join("secret");
        std::fs::create_dir(&secret).unwrap();
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            unlocked: false,
            folders: vec![secret.clone()],
        }));
        let mut tree = FolderTree::new(egui::Context::default(), policy);
        tree.favorites.push(secret.clone());
        tree.validate_choice(secret.clone());
        tree.enqueue(secret.clone(), JobKind::Favorite);
        for _ in 0..2 {
            let reply = tree.rx.recv_timeout(Duration::from_secs(5)).unwrap();
            tree.apply_reply(reply);
        }
        assert!(tree.take_choice().is_none());
        assert!(!tree.valid_favorites.contains(&secret));
        assert!(tree.rejected_favorites.contains(&secret));

        tree.pending_choice = Some(secret.clone());
        let stale = Reply {
            generation: tree.generation,
            path: secret.clone(),
            kind: JobKind::Choice,
            children: vec![],
            allowed: true,
            truncated: false,
            failed: false,
        };
        tree.reset();
        tree.apply_reply(stale);
        assert!(tree.take_choice().is_none());
        assert!(tree.valid_favorites.is_empty());
    }
    #[test]
    fn latest_path_request_wins() {
        let policy = Arc::new(RwLock::new(PrivacySnapshot {
            unlocked: true,
            folders: vec![],
        }));
        let mut tree = FolderTree::new(egui::Context::default(), policy);
        let first = PathBuf::from("first");
        let second = PathBuf::from("second");
        tree.pending_choice = Some(second.clone());
        tree.apply_reply(Reply {
            generation: tree.generation,
            path: first,
            kind: JobKind::Choice,
            children: vec![],
            allowed: true,
            truncated: false,
            failed: false,
        });
        assert!(tree.take_choice().is_none());
        tree.apply_reply(Reply {
            generation: tree.generation,
            path: second.clone(),
            kind: JobKind::Choice,
            children: vec![],
            allowed: true,
            truncated: false,
            failed: false,
        });
        assert_eq!(tree.take_choice(), Some(second));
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
