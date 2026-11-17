use eframe::egui;
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub(super) struct Card {
    pub path: PathBuf,
    pub rect: egui::Rect,
    pub texture: Option<egui::TextureHandle>,
    pub fill: bool,
}

#[derive(Default)]
pub(super) struct Motion {
    visible: Vec<Card>,
    previous: Vec<Card>,
    ghosts: Vec<(Card, f64)>,
    started: Option<f64>,
    pending_since: Option<f64>,
    time: f64,
    #[cfg(test)]
    fixed_time: Option<f64>,
    bounds: Option<(egui::Rect, f32)>,
    surface_grid: Option<bool>,
}
impl Motion {
    pub fn tick(
        &mut self,
        time: f64,
        bounds: egui::Rect,
        pixels_per_point: f32,
        reduced: bool,
        surface_grid: bool,
    ) {
        #[cfg(test)]
        let time = self.fixed_time.unwrap_or(time);
        self.time = time;
        if reduced
            || self.surface_grid.is_some_and(|old| old != surface_grid)
            || self
                .bounds
                .is_some_and(|old| old != (bounds, pixels_per_point))
        {
            self.visible.clear();
            self.previous.clear();
            self.ghosts.clear();
            self.started = None;
            self.pending_since = None;
        }
        self.bounds = Some((bounds, pixels_per_point));
        self.surface_grid = Some(surface_grid);
        let duration = crate::motion::feedback_duration_ms(crate::motion::FeedbackKind::Discard)
            as f64
            / 1000.0;
        self.ghosts.retain(|(_, start)| time - *start < duration);
        if self.pending_since.is_some_and(|start| time - start >= 2.0)
            || self.started.is_some_and(|start| time - start >= 0.31)
        {
            self.previous.clear();
            self.started = None;
            self.pending_since = None;
        }
    }
    #[cfg(test)]
    pub fn set_test_time(&mut self, time: f64) {
        self.fixed_time = Some(time);
    }
    pub fn page_ready(&mut self) {
        if self.pending_since.is_some() && self.started.is_none() {
            self.started = Some(self.time);
        }
    }
    pub fn begin_frame(&mut self) {
        self.visible.clear();
    }
    pub fn record(&mut self, card: Card) {
        if self.visible.len() < super::MAX_VISIBLE_THUMBNAILS {
            self.visible.push(card);
        }
    }
    pub fn remove(&mut self, path: &Path, surface_grid: bool) {
        if self.surface_grid != Some(surface_grid) {
            self.visible.clear();
            self.previous.clear();
            self.ghosts.clear();
            self.started = None;
            self.pending_since = None;
            self.surface_grid = Some(surface_grid);
            return;
        }
        for card in self
            .visible
            .iter()
            .filter(|card| card.path == path)
            .cloned()
        {
            if self.ghosts.len() == 8 {
                self.ghosts.remove(0);
            }
            self.ghosts.push((card, self.time));
        }
        self.visible.retain(|card| card.path != path);
        self.previous = if surface_grid {
            Vec::new()
        } else {
            self.visible.clone()
        };
        self.started = None;
        self.pending_since = (!surface_grid).then_some(self.time);
    }
    pub fn restore(&mut self, path: &Path) {
        self.ghosts.retain(|(card, _)| card.path != path);
        self.previous.clear();
        self.started = None;
        self.pending_since = None;
    }
    pub fn active(&self) -> bool {
        self.pending_since.is_some() || !self.ghosts.is_empty()
    }
    pub fn rect(&self, path: &Path, target: egui::Rect, ambiguous: bool) -> egui::Rect {
        if ambiguous
            || self
                .previous
                .iter()
                .filter(|card| card.path == path)
                .take(2)
                .count()
                > 1
        {
            return target;
        }
        let Some(start) = self.started else {
            return target;
        };
        let Some(old) = self.previous.iter().find(|card| card.path == path) else {
            return target;
        };
        let t = (((self.time - start - 0.09) / 0.22) as f32).clamp(0.0, 1.0);
        let t = t * t * (3.0 - 2.0 * t);
        egui::Rect::from_min_max(
            old.rect.min.lerp(target.min, t),
            old.rect.max.lerp(target.max, t),
        )
    }
    fn paint_card(ui: &egui::Ui, card: &Card, rect: egui::Rect, alpha: f32) {
        ui.painter().rect_filled(
            rect,
            10.0,
            egui::Color32::from_black_alpha((35.0 * alpha) as u8),
        );
        if let Some(texture) = &card.texture {
            let (image_rect, uv) = super::thumbnail_geometry(rect, texture.size_vec2(), card.fill);
            egui::Image::new((texture.id(), image_rect.size()))
                .uv(uv)
                .corner_radius(10)
                .tint(egui::Color32::from_white_alpha((255.0 * alpha) as u8))
                .paint_at(ui, image_rect);
        }
    }
    pub fn paint_fallback(&self, ui: &egui::Ui, current: Option<&Path>) {
        for card in &self.previous {
            Self::paint_card(ui, card, card.rect, 1.0);
            if current == Some(card.path.as_path()) {
                ui.painter().rect_stroke(
                    card.rect,
                    10.0,
                    egui::Stroke::new(1.5, egui::Color32::WHITE),
                    egui::StrokeKind::Inside,
                );
            }
        }
        self.paint_ghosts(ui);
    }
    fn ghost_sample(card: &Card, elapsed: f64) -> (egui::Rect, f32) {
        let kind = crate::motion::FeedbackKind::Discard;
        let duration = crate::motion::feedback_duration_ms(kind) as f64 / 1000.0;
        let sample = crate::motion::feedback_sample(kind, (elapsed / duration) as f32, false);
        let center = card.rect.center() + egui::vec2(0.0, sample.offset_y * card.rect.height());
        (
            egui::Rect::from_center_size(center, card.rect.size() * sample.scale),
            sample.alpha,
        )
    }
    pub fn paint_ghosts(&self, ui: &egui::Ui) {
        for (card, start) in &self.ghosts {
            let (rect, alpha) = Self::ghost_sample(card, self.time - start);
            Self::paint_card(ui, card, rect, alpha);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn card(name: &str, x: f32) -> Card {
        Card {
            path: name.into(),
            rect: egui::Rect::from_min_size(egui::pos2(x, 0.0), egui::vec2(100.0, 80.0)),
            texture: None,
            fill: false,
        }
    }
    #[test]
    fn delayed_shift_uses_visual_origin_in_both_directions() {
        for (origin, target) in [(120.0, 0.0), (0.0, 120.0)] {
            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500.0, 120.0));
            let mut motion = Motion::default();
            motion.tick(0.0, bounds, 1.0, false, false);
            motion.record(card("removed", 240.0));
            motion.record(card("keep", origin));
            motion.remove(Path::new("removed"), false);
            motion.tick(0.05, bounds, 1.0, false, false);
            motion.page_ready();
            let destination = card("keep", target).rect;
            assert_eq!(
                motion.rect(Path::new("keep"), destination, false).left(),
                origin
            );
            motion.tick(0.25, bounds, 1.0, false, false);
            assert!(
                (motion.rect(Path::new("keep"), destination, false).left()
                    - (origin + target) * 0.5)
                    .abs()
                    < 0.01
            );
            motion.tick(0.37, bounds, 1.0, false, false);
            assert_eq!(
                motion.rect(Path::new("keep"), destination, false),
                destination
            );
        }
    }
    #[test]
    fn grid_ghost_uses_discard_curve_and_never_moves_survivors() {
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500.0, 120.0));
        let mut motion = Motion::default();
        motion.tick(0.0, bounds, 1.0, false, true);
        let removed = card("removed", 0.0);
        motion.record(removed.clone());
        motion.record(card("keep", 120.0));
        motion.remove(Path::new("removed"), true);
        assert!(motion.previous.is_empty());
        let target = card("keep", 0.0).rect;
        assert_eq!(motion.rect(Path::new("keep"), target, false), target);
        let (middle, alpha) = Motion::ghost_sample(&removed, 0.24);
        let sample =
            crate::motion::feedback_sample(crate::motion::FeedbackKind::Discard, 0.5, false);
        assert!((middle.height() - removed.rect.height() * sample.scale).abs() < 0.001);
        assert!(
            (middle.center().y - removed.rect.center().y - sample.offset_y * removed.rect.height())
                .abs()
                < 0.001
        );
        assert_eq!(alpha, sample.alpha);
        assert!(middle.center().y > removed.rect.center().y && alpha < 1.0);
        motion.tick(0.49, bounds, 1.0, false, true);
        assert!(!motion.active());
    }
    #[test]
    fn switching_surface_drops_ghost_and_old_visible_cards() {
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500.0, 120.0));
        let mut motion = Motion::default();
        motion.tick(0.0, bounds, 1.0, false, false);
        motion.record(card("old", 0.0));
        motion.tick(0.01, bounds, 1.0, false, true);
        motion.remove(Path::new("old"), true);
        assert!(!motion.active());
        motion.record(card("grid", 0.0));
        motion.remove(Path::new("grid"), true);
        assert!(motion.active());
        motion.tick(0.02, bounds, 1.0, false, false);
        assert!(!motion.active());
        assert!(motion.visible.is_empty());
    }
    #[test]
    fn duplicate_occurrences_do_not_jump_and_all_removed_copies_fade() {
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500.0, 120.0));
        let mut motion = Motion::default();
        motion.tick(0.0, bounds, 1.0, false, false);
        motion.record(card("removed", 0.0));
        motion.record(card("removed", 120.0));
        motion.record(card("keep", 240.0));
        motion.record(card("keep", 360.0));
        motion.remove(Path::new("removed"), false);
        assert_eq!(motion.ghosts.len(), 2);
        motion.page_ready();
        let target = card("keep", 100.0).rect;
        assert_eq!(motion.rect(Path::new("keep"), target, false), target);
        assert_eq!(motion.rect(Path::new("keep"), target, true), target);
    }
    #[test]
    fn repeated_remove_undo_and_privacy_reset_are_bounded() {
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500.0, 120.0));
        let mut motion = Motion::default();
        motion.tick(0.0, bounds, 1.0, false, false);
        for n in 0..10 {
            let name = format!("{n}");
            motion.record(card(&name, n as f32));
            motion.remove(Path::new(&name), false);
        }
        assert_eq!(motion.ghosts.len(), 8);
        motion.restore(Path::new("9"));
        assert!(
            !motion
                .ghosts
                .iter()
                .any(|(card, _)| card.path == Path::new("9"))
        );
        motion.tick(0.1, bounds, 1.0, true, false);
        assert!(!motion.active());
        assert!(motion.previous.is_empty());
        assert!(motion.ghosts.is_empty());
    }
}
