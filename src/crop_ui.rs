use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

pub enum Action {
    None,
    Cancel,
    Save(crate::crop::Bounds),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Handle {
    Move,
    Nw,
    N,
    Ne,
    E,
    Se,
    S,
    Sw,
    W,
}
impl Handle {
    fn edges(self) -> (bool, bool, bool, bool) {
        (
            matches!(self, Self::Nw | Self::W | Self::Sw),
            matches!(self, Self::Ne | Self::E | Self::Se),
            matches!(self, Self::Nw | Self::N | Self::Ne),
            matches!(self, Self::Sw | Self::S | Self::Se),
        )
    }
    fn corner(self) -> bool {
        matches!(self, Self::Nw | Self::Ne | Self::Se | Self::Sw)
    }
}

pub struct State {
    // Normalized image coordinates avoid accumulating DPI and resize errors.
    rect: Rect,
    snap: bool,
    loupe: bool,
    active: Option<Handle>,
    drag_origin: Option<Rect>,
    selected: Handle,
    snap_x: Option<f32>,
    snap_y: Option<f32>,
}
impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}
impl State {
    pub fn new() -> Self {
        Self {
            rect: Rect::from_min_max(Pos2::new(0.05, 0.05), Pos2::new(0.95, 0.95)),
            snap: true,
            loupe: true,
            active: None,
            drag_origin: None,
            selected: Handle::Move,
            snap_x: None,
            snap_y: None,
        }
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        texture: egui::TextureId,
        image_rect: Rect,
        original: [u32; 2],
        preview: [usize; 2],
        saving: bool,
    ) -> Action {
        if original.contains(&0) || image_rect.width() <= 0.0 || image_rect.height() <= 0.0 {
            return Action::None;
        }
        let screen = to_screen(self.rect, image_rect);
        let handles = handle_positions(screen);
        let response = ui.interact(
            image_rect,
            ui.scope_id().with("crop-image"),
            Sense::click_and_drag(),
        );
        if !saving && response.drag_started() {
            if let Some(pos) = response.interact_pointer_pos() {
                self.active = handles
                    .iter()
                    .find(|(_, p)| p.distance(pos) <= 12.0)
                    .map(|(h, _)| *h)
                    .or_else(|| screen.contains(pos).then_some(Handle::Move));
                if let Some(h) = self.active {
                    self.selected = h;
                    self.drag_origin = Some(self.rect);
                }
            }
        }
        if !saving && response.dragged() {
            if let Some(h) = self.active {
                if let Some(origin) = self.drag_origin {
                    self.rect = origin;
                }
                let delta = response.drag_delta();
                self.adjust(
                    h,
                    Vec2::new(delta.x / image_rect.width(), delta.y / image_rect.height()),
                    image_rect,
                    original,
                );
            }
        }
        if response.drag_stopped() {
            self.active = None;
            self.drag_origin = None;
            self.snap_x = None;
            self.snap_y = None;
        }
        if !saving && !ui.ctx().egui_wants_keyboard_input() {
            let (dx, dy, mult) = ui.input(|i| {
                (
                    (i.key_pressed(egui::Key::ArrowRight) as i32
                        - i.key_pressed(egui::Key::ArrowLeft) as i32),
                    (i.key_pressed(egui::Key::ArrowDown) as i32
                        - i.key_pressed(egui::Key::ArrowUp) as i32),
                    if i.modifiers.shift { 10.0 } else { 1.0 },
                )
            });
            if dx != 0 || dy != 0 {
                // Keyboard movement is exact in source pixels; snapping would defeat one-pixel adjustments.
                let snap = self.snap;
                self.snap = false;
                self.adjust(
                    self.selected,
                    Vec2::new(
                        dx as f32 * mult / original[0] as f32,
                        dy as f32 * mult / original[1] as f32,
                    ),
                    image_rect,
                    original,
                );
                self.snap = snap;
            }
        }
        let screen = to_screen(self.rect, image_rect);
        let p = ui.painter();
        let shade = Color32::from_black_alpha(160);
        for r in [
            Rect::from_min_max(image_rect.min, Pos2::new(image_rect.max.x, screen.min.y)),
            Rect::from_min_max(Pos2::new(image_rect.min.x, screen.max.y), image_rect.max),
            Rect::from_min_max(
                Pos2::new(image_rect.min.x, screen.min.y),
                Pos2::new(screen.min.x, screen.max.y),
            ),
            Rect::from_min_max(
                Pos2::new(screen.max.x, screen.min.y),
                Pos2::new(image_rect.max.x, screen.max.y),
            ),
        ] {
            p.rect_filled(r, 0.0, shade);
        }
        p.rect_stroke(
            screen,
            0.0,
            Stroke::new(1.5, Color32::WHITE),
            StrokeKind::Inside,
        );
        for t in [1.0 / 3.0, 2.0 / 3.0] {
            let x = egui::lerp(screen.x_range(), t);
            let y = egui::lerp(screen.y_range(), t);
            p.line_segment(
                [Pos2::new(x, screen.top()), Pos2::new(x, screen.bottom())],
                Stroke::new(1.0, Color32::from_white_alpha(140)),
            );
            p.line_segment(
                [Pos2::new(screen.left(), y), Pos2::new(screen.right(), y)],
                Stroke::new(1.0, Color32::from_white_alpha(140)),
            );
        }
        for (_, pos) in handle_positions(screen) {
            p.circle_filled(pos, 5.0, Color32::WHITE);
            p.circle_stroke(pos, 5.0, Stroke::new(1.0, Color32::BLACK));
        }
        let hint = Stroke::new(1.5, Color32::LIGHT_BLUE);
        if let Some(x) = self.snap_x {
            let x = image_rect.left() + x * image_rect.width();
            p.line_segment(
                [
                    Pos2::new(x, image_rect.top()),
                    Pos2::new(x, image_rect.bottom()),
                ],
                hint,
            );
        }
        if let Some(y) = self.snap_y {
            let y = image_rect.top() + y * image_rect.height();
            p.line_segment(
                [
                    Pos2::new(image_rect.left(), y),
                    Pos2::new(image_rect.right(), y),
                ],
                hint,
            );
        }
        if self.loupe
            && let Some(h) = self.active.filter(|h| h.corner())
        {
            let corner = handle_positions(screen)
                .into_iter()
                .find(|(v, _)| *v == h)
                .unwrap()
                .1;
            draw_loupe(ui, texture, image_rect, corner);
        }
        let b = pixel_bounds(self.rect, original);
        let mut action = Action::None;
        ui.add_enabled_ui(!saving, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Save copy").clicked() {
                    action = Action::Save(b);
                }
                if ui.button("Cancel").clicked() {
                    action = Action::Cancel;
                }
                ui.checkbox(&mut self.snap, "Snap");
                ui.checkbox(&mut self.loupe, "Loupe");
                ui.label(format!(
                    "Crop: x={} y={}  {} × {} px",
                    b.x, b.y, b.width, b.height
                ));
                if preview[0] < original[0] as usize || preview[1] < original[1] as usize {
                    ui.label(format!(
                        "Preview {} × {}; saved from original",
                        preview[0], preview[1]
                    ));
                }
            });
        });
        action
    }
    fn adjust(&mut self, h: Handle, d: Vec2, image: Rect, original: [u32; 2]) {
        self.snap_x = None;
        self.snap_y = None;
        let min_x = 1.0 / original[0] as f32;
        let min_y = 1.0 / original[1] as f32;
        if h == Handle::Move {
            let dx = d.x.clamp(-self.rect.left(), 1.0 - self.rect.right());
            let dy = d.y.clamp(-self.rect.top(), 1.0 - self.rect.bottom());
            self.rect = self.rect.translate(Vec2::new(dx, dy));
            if self.snap {
                let (dx, sx) = snap_move(self.rect.left(), self.rect.right(), 8.0 / image.width());
                let (dy, sy) = snap_move(self.rect.top(), self.rect.bottom(), 8.0 / image.height());
                self.rect = self.rect.translate(Vec2::new(dx, dy));
                self.snap_x = sx;
                self.snap_y = sy;
            }
            return;
        }
        let (l, r, t, b) = h.edges();
        if l {
            let (v, s) = snap_value(
                (self.rect.left() + d.x).clamp(0.0, self.rect.right() - min_x),
                8.0 / image.width(),
                self.snap,
            );
            self.rect.min.x = v.clamp(0.0, self.rect.right() - min_x);
            self.snap_x = s.filter(|_| self.rect.min.x == v);
        }
        if r {
            let (v, s) = snap_value(
                (self.rect.right() + d.x).clamp(self.rect.left() + min_x, 1.0),
                8.0 / image.width(),
                self.snap,
            );
            self.rect.max.x = v.clamp(self.rect.left() + min_x, 1.0);
            self.snap_x = s.filter(|_| self.rect.max.x == v);
        }
        if t {
            let (v, s) = snap_value(
                (self.rect.top() + d.y).clamp(0.0, self.rect.bottom() - min_y),
                8.0 / image.height(),
                self.snap,
            );
            self.rect.min.y = v.clamp(0.0, self.rect.bottom() - min_y);
            self.snap_y = s.filter(|_| self.rect.min.y == v);
        }
        if b {
            let (v, s) = snap_value(
                (self.rect.bottom() + d.y).clamp(self.rect.top() + min_y, 1.0),
                8.0 / image.height(),
                self.snap,
            );
            self.rect.max.y = v.clamp(self.rect.top() + min_y, 1.0);
            self.snap_y = s.filter(|_| self.rect.max.y == v);
        }
    }
}
fn snap_value(v: f32, threshold: f32, enabled: bool) -> (f32, Option<f32>) {
    if !enabled {
        return (v, None);
    }
    let nearest = [0.0_f32, 1.0 / 3.0, 0.5, 2.0 / 3.0, 1.0]
        .into_iter()
        .min_by(|a, b| (v - a).abs().total_cmp(&(v - b).abs()))
        .unwrap();
    if (nearest - v).abs() <= threshold {
        (nearest, Some(nearest))
    } else {
        (v, None)
    }
}
fn snap_move(a: f32, b: f32, threshold: f32) -> (f32, Option<f32>) {
    let candidates = [a, (a + b) / 2.0, b].map(|v| {
        let (s, hint) = snap_value(v, threshold, true);
        (s - v, hint)
    });
    candidates
        .into_iter()
        .filter(|(d, h)| h.is_some() && a + d >= 0.0 && b + d <= 1.0)
        .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
        .unwrap_or((0.0, None))
}
fn to_screen(r: Rect, image: Rect) -> Rect {
    Rect::from_min_max(
        Pos2::new(
            image.left() + r.left() * image.width(),
            image.top() + r.top() * image.height(),
        ),
        Pos2::new(
            image.left() + r.right() * image.width(),
            image.top() + r.bottom() * image.height(),
        ),
    )
}
fn pixel_bounds(r: Rect, size: [u32; 2]) -> crate::crop::Bounds {
    let x = (r.left().clamp(0.0, 1.0) as f64 * size[0] as f64)
        .floor()
        .clamp(0.0, (size[0] - 1) as f64) as u32;
    let y = (r.top().clamp(0.0, 1.0) as f64 * size[1] as f64)
        .floor()
        .clamp(0.0, (size[1] - 1) as f64) as u32;
    let right = (r.right().clamp(0.0, 1.0) as f64 * size[0] as f64)
        .ceil()
        .clamp((x + 1) as f64, size[0] as f64) as u32;
    let bottom = (r.bottom().clamp(0.0, 1.0) as f64 * size[1] as f64)
        .ceil()
        .clamp((y + 1) as f64, size[1] as f64) as u32;
    crate::crop::Bounds {
        x,
        y,
        width: right - x,
        height: bottom - y,
    }
}
fn handle_positions(r: Rect) -> [(Handle, Pos2); 8] {
    [
        (Handle::Nw, r.left_top()),
        (Handle::N, Pos2::new(r.center().x, r.top())),
        (Handle::Ne, r.right_top()),
        (Handle::E, Pos2::new(r.right(), r.center().y)),
        (Handle::Se, r.right_bottom()),
        (Handle::S, Pos2::new(r.center().x, r.bottom())),
        (Handle::Sw, r.left_bottom()),
        (Handle::W, Pos2::new(r.left(), r.center().y)),
    ]
}
fn draw_loupe(ui: &egui::Ui, texture: egui::TextureId, image: Rect, corner: Pos2) {
    let viewport = ui.ctx().content_rect();
    let size = Vec2::splat(128.0);
    let mut top_left = corner + Vec2::new(24.0, 24.0);
    if top_left.x + size.x > viewport.right() {
        top_left.x = corner.x - size.x - 24.0;
    }
    if top_left.y + size.y > viewport.bottom() {
        top_left.y = corner.y - size.y - 24.0;
    }
    top_left.x = top_left.x.clamp(
        viewport.left(),
        (viewport.right() - size.x).max(viewport.left()),
    );
    top_left.y = top_left.y.clamp(
        viewport.top(),
        (viewport.bottom() - size.y).max(viewport.top()),
    );
    let dest = Rect::from_min_size(top_left, size);
    // Clamp UV edges, then place crosshair at the actual corner within that UV window.
    let uv_center = Pos2::new(
        (corner.x - image.left()) / image.width(),
        (corner.y - image.top()) / image.height(),
    );
    let half = Vec2::new(
        (32.0 / image.width()).min(0.5),
        (32.0 / image.height()).min(0.5),
    );
    let uv_min = Pos2::new(
        (uv_center.x - half.x).clamp(0.0, 1.0 - 2.0 * half.x),
        (uv_center.y - half.y).clamp(0.0, 1.0 - 2.0 * half.y),
    );
    let uv = Rect::from_min_max(uv_min, uv_min + 2.0 * half);
    let p = ui.painter();
    p.image(texture, dest, uv, Color32::WHITE);
    p.rect_stroke(
        dest,
        0.0,
        Stroke::new(2.0, Color32::WHITE),
        StrokeKind::Inside,
    );
    let cross = Pos2::new(
        dest.left() + (uv_center.x - uv.left()) / uv.width() * dest.width(),
        dest.top() + (uv_center.y - uv.top()) / uv.height() * dest.height(),
    );
    p.line_segment(
        [cross - Vec2::new(7.0, 0.0), cross + Vec2::new(7.0, 0.0)],
        Stroke::new(1.5, Color32::RED),
    );
    p.line_segment(
        [cross - Vec2::new(0.0, 7.0), cross + Vec2::new(0.0, 7.0)],
        Stroke::new(1.5, Color32::RED),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounds_cover_fractional_pixels_and_clamp() {
        let b = pixel_bounds(
            Rect::from_min_max(Pos2::new(0.101, -0.1), Pos2::new(0.399, 1.1)),
            [100, 50],
        );
        assert_eq!((b.x, b.y, b.width, b.height), (10, 0, 30, 50));
        let b = pixel_bounds(
            Rect::from_min_max(Pos2::new(1.0, 1.0), Pos2::new(1.0, 1.0)),
            [100, 50],
        );
        assert_eq!((b.x, b.y, b.width, b.height), (99, 49, 1, 1));
    }
    #[test]
    fn snapping_uses_screen_distance_independent_of_scale() {
        for width in [400.0, 1200.0] {
            let mut s = State::new();
            s.rect.min.x = 0.5 - 7.0 / width;
            s.adjust(
                Handle::W,
                Vec2::ZERO,
                Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 300.0)),
                [1000, 1000],
            );
            assert_eq!(s.rect.left(), 0.5);
            assert_eq!(s.snap_x, Some(0.5));
        }
    }
    #[test]
    fn movement_stays_inside_image_and_keyboard_step_is_source_pixel() {
        let mut s = State::new();
        let image = Rect::from_min_size(Pos2::ZERO, Vec2::new(500.0, 300.0));
        s.snap = false;
        let before = s.rect.left();
        s.adjust(
            Handle::Move,
            Vec2::new(1.0 / 1000.0, 0.0),
            image,
            [1000, 500],
        );
        assert!((s.rect.left() - before - 0.001).abs() < 0.000001);
        s.adjust(Handle::Move, Vec2::new(10.0, -10.0), image, [1000, 500]);
        assert!(s.rect.right() <= 1.0 && s.rect.top() >= 0.0);
    }
}
