use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

pub enum Action {
    None,
    Cancel,
    Save(crate::crop::Bounds),
    Overwrite(crate::crop::Bounds),
    Export(crate::crop::Bounds),
    Reset,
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
}

pub struct State {
    // Normalized image coordinates avoid accumulating DPI and resize errors.
    rect: Rect,
    snap: bool,
    loupe: bool,
    active: Option<Handle>,
    drag_origin: Option<Rect>,
    drag_pointer_origin: Option<Pos2>,
    selected: Handle,
    snap_x: Option<f32>,
    snap_y: Option<f32>,
    vertical_edges: Vec<f32>,
    horizontal_edges: Vec<f32>,
    hold: HoldState,
    fine_anchor: Option<(Rect, Pos2)>,
    existing_crop: bool,
    confirm_overwrite: bool,
}
impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}
impl State {
    pub(crate) fn handle_at(&self, image: Rect, pointer: Pos2) -> bool {
        handle_positions(to_screen(self.rect, image))
            .iter()
            .any(|(_, position)| position.distance(pointer) <= 12.0)
    }
    #[cfg(test)]
    pub(crate) fn test_bounds(&self, original: [u32; 2]) -> crate::crop::Bounds {
        pixel_bounds(self.rect, original)
    }
    pub fn set_reset_available(&mut self, available: bool) {
        self.existing_crop = available;
    }
    pub fn new() -> Self {
        Self {
            rect: Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            snap: true,
            loupe: true,
            active: None,
            drag_origin: None,
            drag_pointer_origin: None,
            selected: Handle::Move,
            snap_x: None,
            snap_y: None,
            vertical_edges: Vec::new(),
            horizontal_edges: Vec::new(),
            hold: HoldState::default(),
            fine_anchor: None,
            existing_crop: false,
            confirm_overwrite: false,
        }
    }
    /// Initialize the editor from a crop in original oriented image pixels.
    pub fn set_bounds(&mut self, bounds: crate::crop::Bounds, original: [u32; 2]) {
        if original.contains(&0) {
            return;
        }
        let x = bounds.x.min(original[0] - 1);
        let y = bounds.y.min(original[1] - 1);
        let right = bounds
            .x
            .saturating_add(bounds.width)
            .clamp(x + 1, original[0]);
        let bottom = bounds
            .y
            .saturating_add(bounds.height)
            .clamp(y + 1, original[1]);
        self.rect = Rect::from_min_max(
            Pos2::new(x as f32 / original[0] as f32, y as f32 / original[1] as f32),
            Pos2::new(
                right as f32 / original[0] as f32,
                bottom as f32 / original[1] as f32,
            ),
        );
        self.existing_crop = true;
    }
    /// Replace normalized content-edge candidates, supplied asynchronously by the caller.
    pub fn set_edge_hints(&mut self, vertical: Vec<f32>, horizontal: Vec<f32>) {
        fn clean(values: Vec<f32>) -> Vec<f32> {
            values
                .into_iter()
                .filter(|v| v.is_finite() && (0.0..=1.0).contains(v))
                .take(128)
                .collect()
        }
        self.vertical_edges = clean(vertical);
        self.horizontal_edges = clean(horizontal);
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        texture: egui::TextureId,
        image_rect: Rect,
        original: [u32; 2],
        preview: [usize; 2],
        saving: bool,
    ) {
        if original.contains(&0) || image_rect.width() <= 0.0 || image_rect.height() <= 0.0 {
            return;
        }
        if saving {
            self.active = None;
            self.drag_origin = None;
            self.drag_pointer_origin = None;
            self.fine_anchor = None;
            self.hold = HoldState::default();
            self.snap_x = None;
            self.snap_y = None;
        }
        let screen = to_screen(self.rect, image_rect);
        let handles = handle_positions(screen);
        let response = ui.interact(
            image_rect.expand(12.0).intersect(ui.clip_rect()),
            ui.scope_id().with("crop-image"),
            Sense::click_and_drag(),
        );
        if !saving
            && response.drag_started()
            && let Some(pos) = ui.input(|input| input.pointer.press_origin())
        {
            self.active = handles
                .iter()
                .find(|(_, p)| p.distance(pos) <= 12.0)
                .map(|(h, _)| *h)
                .or_else(|| {
                    (screen.contains(pos) && ui.input(|i| i.modifiers.shift))
                        .then_some(Handle::Move)
                });
            if let Some(h) = self.active {
                self.selected = h;
                self.drag_origin = Some(self.rect);
                self.drag_pointer_origin = Some(pos);
            }
        }
        if !saving
            && (response.dragged() || response.drag_stopped())
            && let Some(h) = self.active
        {
            let (pointer, now, alt) =
                ui.input(|i| (i.pointer.interact_pos(), i.time, i.modifiers.alt));
            if let Some(pointer) = pointer {
                if let Some((anchor, mouse)) = self.fine_anchor {
                    self.rect = anchor;
                    let d = fine_delta(pointer - mouse, original);
                    let snap = self.snap;
                    self.snap = false;
                    self.adjust(h, d, image_rect, original);
                    self.snap = snap;
                } else {
                    if let Some(origin) = self.drag_origin {
                        self.rect = origin;
                    }
                    let delta = pointer - self.drag_pointer_origin.unwrap_or(pointer);
                    let snap = self.snap;
                    self.snap &= !alt;
                    self.adjust(
                        h,
                        Vec2::new(delta.x / image_rect.width(), delta.y / image_rect.height()),
                        image_rect,
                        original,
                    );
                    self.snap = snap;
                    let snapped = self.snap_x.is_some() || self.snap_y.is_some();
                    if self
                        .hold
                        .update(pointer, now, snapped && !alt && h != Handle::Move)
                    {
                        self.fine_anchor = Some((self.rect, pointer));
                        self.snap_x = None;
                        self.snap_y = None;
                    } else if snapped && !alt && h != Handle::Move {
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_millis(50));
                    }
                }
            }
        }
        if response.drag_stopped() {
            self.active = None;
            self.drag_origin = None;
            self.drag_pointer_origin = None;
            self.hold = HoldState::default();
            self.fine_anchor = None;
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
        let shade = Color32::from_black_alpha(75);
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
            && let Some(h) = self.active.filter(|h| *h != Handle::Move)
        {
            let corner = handle_positions(screen)
                .into_iter()
                .find(|(v, _)| *v == h)
                .unwrap()
                .1;
            draw_loupe(ui, texture, image_rect, corner, preview);
        }
    }
    pub fn controls(&mut self, ui: &mut egui::Ui, original: [u32; 2], saving: bool) -> Action {
        let b = pixel_bounds(self.rect, original);
        let mut action = Action::None;
        ui.add_enabled_ui(!saving, |ui| {
            ui.horizontal(|ui| {
                if ui.button("Uložit ořez").on_hover_text("Nedestruktivní uložení do souboru úprav; původní obrázek zůstane beze změny.").clicked() {
                    action = Action::Save(b);
                }
                if ui.button("Přepsat originál…").clicked() {
                    self.confirm_overwrite = true;
                }
                if ui.button("Uložit oříznutou kopii…").on_hover_text("Vytvoří druhý obrázek; původní soubor nepřepíše.").clicked() {
                    action = Action::Export(b);
                }
                if self.existing_crop && ui.button("Odstranit ořez").clicked() {
                    action = Action::Reset;
                }
                if ui.button("Zrušit").clicked() {
                    action = Action::Cancel;
                }
                ui.add_space(16.0);
                ui.separator();
                ui.add_space(8.0);
                crate::widgets::checkbox(ui, &mut self.snap, "Přichytávat");
                crate::widgets::checkbox(ui, &mut self.loupe, "Lupa");
                ui.add_space(16.0);
                egui::ComboBox::from_id_salt("crop-keyboard-handle")
                    .selected_text(handle_label(self.selected))
                    .show_ui(ui, |ui| {
                        for handle in [
                            Handle::Move,
                            Handle::Nw,
                            Handle::N,
                            Handle::Ne,
                            Handle::E,
                            Handle::Se,
                            Handle::S,
                            Handle::Sw,
                            Handle::W,
                        ] {
                            ui.selectable_value(&mut self.selected, handle, handle_label(handle));
                        }
                    });
            });
        });
        if self.confirm_overwrite {
            egui::Window::new("Přepsat originál?")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .show(ui.ctx(), |ui| {
                    ui.label("Originální soubor bude trvale nahrazen oříznutým obrázkem.");
                    ui.horizontal(|ui| {
                        if ui.button("Přepsat originál").clicked() {
                            action = Action::Overwrite(b);
                            self.confirm_overwrite = false;
                        }
                        if ui.button("Zrušit").clicked() {
                            self.confirm_overwrite = false;
                        }
                    });
                });
        }
        action
    }
    pub fn coordinates(&self, original: [u32; 2]) -> String {
        let b = pixel_bounds(self.rect, original);
        format!(
            "Výřez: x={} y={}  {} × {} px",
            crate::number_format::integer(u64::from(b.x)),
            crate::number_format::integer(u64::from(b.y)),
            crate::number_format::integer(u64::from(b.width)),
            crate::number_format::integer(u64::from(b.height))
        )
    }
    pub fn details(&self, ui: &mut egui::Ui, original: [u32; 2], preview: [usize; 2]) {
        if self.fine_anchor.is_some() {
            ui.label("Přesné doladění · 1 px");
        } else if self.active.is_some() && (self.snap_x.is_some() || self.snap_y.is_some()) {
            ui.label("Přichyceno · podržte pro přesné doladění");
        }
        if preview[0] < original[0] as usize || preview[1] < original[1] as usize {
            ui.label(format!(
                "Náhled {} × {}; ukládá se z originálu",
                crate::number_format::integer(preview[0] as u64),
                crate::number_format::integer(preview[1] as u64)
            ));
        }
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
                let (dx, sx) = snap_move(
                    self.rect.left(),
                    self.rect.right(),
                    8.0 / image.width(),
                    &self.vertical_edges,
                );
                let (dy, sy) = snap_move(
                    self.rect.top(),
                    self.rect.bottom(),
                    8.0 / image.height(),
                    &self.horizontal_edges,
                );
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
                &self.vertical_edges,
            );
            self.rect.min.x = v.clamp(0.0, self.rect.right() - min_x);
            self.snap_x = s.filter(|_| self.rect.min.x == v);
        }
        if r {
            let (v, s) = snap_value(
                (self.rect.right() + d.x).clamp(self.rect.left() + min_x, 1.0),
                8.0 / image.width(),
                self.snap,
                &self.vertical_edges,
            );
            self.rect.max.x = v.clamp(self.rect.left() + min_x, 1.0);
            self.snap_x = s.filter(|_| self.rect.max.x == v);
        }
        if t {
            let (v, s) = snap_value(
                (self.rect.top() + d.y).clamp(0.0, self.rect.bottom() - min_y),
                8.0 / image.height(),
                self.snap,
                &self.horizontal_edges,
            );
            self.rect.min.y = v.clamp(0.0, self.rect.bottom() - min_y);
            self.snap_y = s.filter(|_| self.rect.min.y == v);
        }
        if b {
            let (v, s) = snap_value(
                (self.rect.bottom() + d.y).clamp(self.rect.top() + min_y, 1.0),
                8.0 / image.height(),
                self.snap,
                &self.horizontal_edges,
            );
            self.rect.max.y = v.clamp(self.rect.top() + min_y, 1.0);
            self.snap_y = s.filter(|_| self.rect.max.y == v);
        }
    }
}

#[derive(Default)]
struct HoldState {
    last: Option<Pos2>,
    since: f64,
}
impl HoldState {
    fn update(&mut self, pointer: Pos2, now: f64, snapped: bool) -> bool {
        if !snapped {
            self.last = None;
            return false;
        }
        if self.last.is_none_or(|last| last.distance(pointer) > 0.01) {
            self.last = Some(pointer);
            self.since = now;
            return false;
        }
        now - self.since >= 0.6
    }
}
fn fine_delta(delta: Vec2, original: [u32; 2]) -> Vec2 {
    Vec2::new(
        delta.x.round() / original[0] as f32,
        delta.y.round() / original[1] as f32,
    )
}
fn snap_value(v: f32, threshold: f32, enabled: bool, edges: &[f32]) -> (f32, Option<f32>) {
    if !enabled {
        return (v, None);
    }
    if let Some(edge) = edges
        .iter()
        .copied()
        .filter(|e| (v - e).abs() <= threshold)
        .min_by(|a, b| (v - a).abs().total_cmp(&(v - b).abs()))
    {
        return (edge, Some(edge));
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
fn snap_move(a: f32, b: f32, threshold: f32, edges: &[f32]) -> (f32, Option<f32>) {
    let edge_candidate = [a, (a + b) / 2.0, b]
        .into_iter()
        .flat_map(|v| edges.iter().copied().map(move |e| (e - v, e)))
        .filter(|(d, _)| d.abs() <= threshold && a + d >= 0.0 && b + d <= 1.0)
        .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()));
    if let Some((delta, edge)) = edge_candidate {
        return (delta, Some(edge));
    }
    let candidates = [a, (a + b) / 2.0, b].map(|v| {
        let (s, hint) = snap_value(v, threshold, true, edges);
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
    // An exactly integral source coordinate can acquire a tiny error when stored
    // normalized in egui's f32 coordinates. Remove only that representation error
    // before applying the usual floor-left / ceil-right coverage rule.
    fn source_coordinate(v: f32, size: u32) -> f64 {
        let value = v.clamp(0.0, 1.0) as f64 * size as f64;
        let nearest = value.round();
        let error_bound = f32::EPSILON as f64 * size as f64 * 0.5;
        if (value - nearest).abs() <= error_bound {
            nearest
        } else {
            value
        }
    }
    let x = source_coordinate(r.left(), size[0])
        .floor()
        .clamp(0.0, (size[0] - 1) as f64) as u32;
    let y = source_coordinate(r.top(), size[1])
        .floor()
        .clamp(0.0, (size[1] - 1) as f64) as u32;
    let right = source_coordinate(r.right(), size[0])
        .ceil()
        .clamp((x + 1) as f64, size[0] as f64) as u32;
    let bottom = source_coordinate(r.bottom(), size[1])
        .ceil()
        .clamp((y + 1) as f64, size[1] as f64) as u32;
    crate::crop::Bounds {
        x,
        y,
        width: right - x,
        height: bottom - y,
    }
}

fn handle_label(handle: Handle) -> &'static str {
    match handle {
        Handle::Move => "Celý výřez",
        Handle::Nw => "Levý horní roh",
        Handle::N => "Horní okraj",
        Handle::Ne => "Pravý horní roh",
        Handle::E => "Pravý okraj",
        Handle::Se => "Pravý dolní roh",
        Handle::S => "Dolní okraj",
        Handle::Sw => "Levý dolní roh",
        Handle::W => "Levý okraj",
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
fn draw_loupe(
    ui: &egui::Ui,
    texture: egui::TextureId,
    image: Rect,
    corner: Pos2,
    preview: [usize; 2],
) {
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
        (16.0 / preview[0].max(1) as f32).min(0.5),
        (16.0 / preview[1].max(1) as f32).min(0.5),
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
    fn fast_first_drag_uses_the_pressed_corner_instead_of_the_moved_pointer() {
        let context = egui::Context::default();
        let mut state = State::new();
        let image_rect = Rect::from_min_size(Pos2::new(100.0, 200.0), Vec2::new(600.0, 400.0));
        let origin = Pos2::new(101.0, 201.0);
        let moved = Pos2::new(181.0, 281.0);
        let further = Pos2::new(211.0, 311.0);
        let released = Pos2::new(221.0, 321.0);
        let click = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for (time, events) in [
            (0.0, vec![]),
            (
                0.1,
                vec![egui::Event::PointerMoved(origin), click(origin, true)],
            ),
            (0.2, vec![egui::Event::PointerMoved(moved)]),
            (0.25, vec![egui::Event::PointerMoved(further)]),
            (
                0.3,
                vec![egui::Event::PointerMoved(released), click(released, false)],
            ),
        ] {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 800.0))),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    state.show(
                        ui,
                        egui::TextureId::User(1),
                        image_rect,
                        [900, 600],
                        [900, 600],
                        false,
                    );
                },
            );
            output.textures_delta.clear();
        }
        assert_eq!(state.selected, Handle::Nw);
        let bounds = pixel_bounds(state.rect, [900, 600]);
        assert_eq!(
            (bounds.x, bounds.y, bounds.width, bounds.height),
            (180, 180, 720, 420)
        );
    }
    #[test]
    fn top_handles_drag_with_foreground_toolbar_present() {
        for (handle, x) in [(Handle::Nw, 100.0), (Handle::N, 400.0), (Handle::Ne, 700.0)] {
            let context = egui::Context::default();
            let mut state = State::new();
            state.snap = false;
            let image = Rect::from_min_size(Pos2::new(100.0, 200.0), Vec2::new(600.0, 400.0));
            // The initial crop touches the image border, so the upper half of
            // each visible handle lies outside the image itself.
            let origin = Pos2::new(x, 195.0);
            let moved = origin + Vec2::new(0.0, 50.0);
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            for (time, events) in [
                (0.0, vec![]),
                (
                    0.1,
                    vec![egui::Event::PointerMoved(origin), button(origin, true)],
                ),
                (0.2, vec![egui::Event::PointerMoved(moved)]),
                (
                    0.3,
                    vec![egui::Event::PointerMoved(moved), button(moved, false)],
                ),
            ] {
                let mut output = context.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            Vec2::new(1000.0, 800.0),
                        )),
                        time: Some(time),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        ui.allocate_rect(
                            Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 800.0)),
                            Sense::click_and_drag(),
                        );
                        state.show(
                            ui,
                            egui::TextureId::User(1),
                            image,
                            [900, 600],
                            [900, 600],
                            false,
                        );
                        egui::Area::new(egui::Id::unique("toolbar"))
                            .order(egui::Order::Foreground)
                            .fixed_pos(Pos2::new(12.0, 12.0))
                            .show(ui.ctx(), |ui| {
                                state.controls(ui, [900, 600], false);
                            });
                    },
                );
                output.textures_delta.clear();
            }
            assert_eq!(state.selected, handle);
            assert!(state.rect.top() > 0.1, "{handle:?} did not move");
        }
    }
    #[test]
    fn existing_bounds_initialize_original_coordinates_and_clamp() {
        let mut state = State::new();
        state.set_bounds(
            crate::crop::Bounds {
                x: 10,
                y: 20,
                width: 40,
                height: 60,
            },
            [100, 100],
        );
        assert!(state.existing_crop);
        let b = pixel_bounds(state.rect, [100, 100]);
        assert_eq!((b.x, b.y, b.width, b.height), (10, 20, 40, 60));
        assert!((state.rect.left() - 0.1).abs() < 0.00001);
        assert!((state.rect.bottom() - 0.8).abs() < 0.00001);
        state.set_bounds(
            crate::crop::Bounds {
                x: u32::MAX,
                y: 0,
                width: 50,
                height: 0,
            },
            [100, 100],
        );
        let b = pixel_bounds(state.rect, [100, 100]);
        assert_eq!((b.x, b.y, b.width, b.height), (99, 0, 1, 1));
    }
    #[test]
    fn hold_requires_stationary_snapping_and_resets_on_move_or_release() {
        let mut hold = HoldState::default();
        let p = Pos2::new(100.0, 50.0);
        assert!(!hold.update(p, 1.0, true));
        assert!(!hold.update(p, 1.59, true));
        assert!(!hold.update(p + Vec2::new(1.0, 0.0), 1.60, true));
        assert!(!hold.update(p + Vec2::new(1.0, 0.0), 2.19, true));
        assert!(hold.update(p + Vec2::new(1.0, 0.0), 2.21, true));
        assert!(!hold.update(p, 2.22, false));
        assert!(!hold.update(p, 3.0, true));
    }
    #[test]
    fn content_edges_take_priority_and_fine_motion_uses_source_pixels() {
        let (value, _) = snap_value(0.501, 0.02, true, &[0.515]);
        assert_eq!(value, 0.515);
        assert_eq!(snap_value(0.501, 0.02, false, &[0.515]), (0.501, None));
        let mut s = State::new();
        s.set_edge_hints(vec![f32::NAN, -1.0, 0.515, 2.0], vec![]);
        assert_eq!(s.vertical_edges, vec![0.515]);
        for display_width in [300.0, 900.0] {
            let mut state = State::new();
            state.rect = Rect::from_min_max(Pos2::new(0.05, 0.05), Pos2::new(0.95, 0.95));
            state.snap = false;
            let before = state.rect;
            state.adjust(
                Handle::E,
                fine_delta(Vec2::new(3.2, 0.0), [3000, 2000]),
                Rect::from_min_size(Pos2::ZERO, Vec2::new(display_width, 200.0)),
                [3000, 2000],
            );
            assert!(((state.rect.right() - before.right()) * 3000.0 - 3.0).abs() < 0.001);
        }
    }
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
        s.rect = Rect::from_min_max(Pos2::new(0.05, 0.05), Pos2::new(0.95, 0.95));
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
