use crate::localization::{format as trf, text as tr};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

#[cfg(test)]
fn record_aspect_control_visibility(ui: &egui::Ui, response: &egui::Response) {
    let visible = ui.clip_rect().expand(0.5).contains_rect(response.rect);
    ui.ctx()
        .data_mut(|data| data.insert_temp(egui::Id::unique("test-crop-aspect-visible"), visible));
}

pub enum Action {
    None,
    Cancel,
    Save(crate::crop::Bounds),
    CheckOverwrite(crate::crop::Bounds),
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum AspectRatio {
    #[default]
    Free,
    Original,
    Square,
    FourThree,
    ThreeTwo,
    SixteenNine,
    SixteenTen,
    FiveFour,
    SevenFive,
    ThirteenNine,
    NineteenNine,
    TwentyOneNine,
}
impl AspectRatio {
    const ALL: [Self; 12] = [
        Self::Free,
        Self::Original,
        Self::Square,
        Self::FourThree,
        Self::ThreeTwo,
        Self::SixteenNine,
        Self::SixteenTen,
        Self::FiveFour,
        Self::SevenFive,
        Self::ThirteenNine,
        Self::NineteenNine,
        Self::TwentyOneNine,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::Free => tr("free"),
            Self::Original => tr("original"),
            Self::Square => "1:1",
            Self::FourThree => "4:3",
            Self::ThreeTwo => "3:2 (15×10)",
            Self::SixteenNine => "16:9",
            Self::SixteenTen => "16:10",
            Self::FiveFour => "5:4",
            Self::SevenFive => "7:5",
            Self::ThirteenNine => "13:9 (13×9)",
            Self::NineteenNine => "19:9",
            Self::TwentyOneNine => "21:9",
        }
    }
    fn oriented_label(self, flipped: bool) -> &'static str {
        if !flipped {
            return self.label();
        }
        match self {
            Self::Free => tr("free"),
            Self::Original => tr("original-swapped"),
            Self::Square => "1:1",
            Self::FourThree => "3:4",
            Self::ThreeTwo => "2:3 (10×15)",
            Self::SixteenNine => "9:16",
            Self::SixteenTen => "10:16",
            Self::FiveFour => "4:5",
            Self::SevenFive => "5:7",
            Self::ThirteenNine => "9:13",
            Self::NineteenNine => "9:19",
            Self::TwentyOneNine => "9:21",
        }
    }
    fn normalized(self, original: [u32; 2], flipped: bool) -> Option<f32> {
        if original.contains(&0) {
            return None;
        }
        let ratio = match self {
            Self::Free => return None,
            Self::Original => original[0] as f32 / original[1] as f32,
            Self::Square => 1.0,
            Self::FourThree => 4.0 / 3.0,
            Self::ThreeTwo => 3.0 / 2.0,
            Self::SixteenNine => 16.0 / 9.0,
            Self::SixteenTen => 16.0 / 10.0,
            Self::FiveFour => 5.0 / 4.0,
            Self::SevenFive => 7.0 / 5.0,
            Self::ThirteenNine => 13.0 / 9.0,
            Self::NineteenNine => 19.0 / 9.0,
            Self::TwentyOneNine => 21.0 / 9.0,
        };
        Some((if flipped { 1.0 / ratio } else { ratio }) * original[1] as f32 / original[0] as f32)
    }
}

pub(crate) struct CropInteraction {
    pub dragging: bool,
    pub focused: bool,
    pub moving: bool,
    pub snapped: bool,
    pub fine: bool,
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
    aspect: AspectRatio,
    aspect_flipped: bool,
    keyboard_focused: bool,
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
    pub(crate) fn confirmation_open(&self) -> bool {
        self.confirm_overwrite
    }
    pub(crate) fn dismiss_confirmation(&mut self) -> bool {
        std::mem::take(&mut self.confirm_overwrite)
    }
    pub(crate) fn open_confirmation(&mut self) {
        self.confirm_overwrite = true;
    }
    #[cfg(test)]
    pub(crate) fn test_open_confirmation(&mut self) {
        self.confirm_overwrite = true;
    }
    pub(crate) fn handle_at(&self, image: Rect, pointer: Pos2) -> bool {
        handle_positions(to_screen(self.rect, image))
            .iter()
            .any(|(_, position)| position.distance(pointer) <= 12.0)
    }
    pub(crate) fn crop_hit(&self, image: Rect, pointer: Pos2) -> bool {
        self.handle_at(image, pointer) || to_screen(self.rect, image).contains(pointer)
    }
    pub(crate) fn interaction(&self) -> CropInteraction {
        CropInteraction {
            dragging: self.active.is_some(),
            focused: self.keyboard_focused,
            moving: self.selected == Handle::Move,
            snapped: self.snap_x.is_some() || self.snap_y.is_some(),
            fine: self.fine_anchor.is_some(),
        }
    }
    #[cfg(test)]
    pub(crate) fn test_bounds(&self, original: [u32; 2]) -> crate::crop::Bounds {
        self.bounds(original)
    }
    fn bounds(&self, original: [u32; 2]) -> crate::crop::Bounds {
        let mut bounds = pixel_bounds(self.rect, original);
        if let Some(ratio) = self.aspect.normalized(original, self.aspect_flipped) {
            let physical = ratio * original[0] as f32 / original[1] as f32;
            let target_width = (bounds.height as f32 * physical).round().max(1.0) as u32;
            if target_width <= bounds.width {
                let removed = bounds.width - target_width;
                if self.selected.edges().0 {
                    bounds.x += removed;
                }
                bounds.width = target_width;
            } else {
                let target_height = (bounds.width as f32 / physical).round().max(1.0) as u32;
                if target_height <= bounds.height {
                    let removed = bounds.height - target_height;
                    if self.selected.edges().2 {
                        bounds.y += removed;
                    }
                    bounds.height = target_height;
                }
            }
        }
        bounds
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
            aspect: AspectRatio::Free,
            aspect_flipped: false,
            keyboard_focused: false,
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
        let saving = saving || self.confirm_overwrite;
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
        let targets = [
            Handle::Move,
            Handle::Nw,
            Handle::N,
            Handle::Ne,
            Handle::E,
            Handle::Se,
            Handle::S,
            Handle::Sw,
            Handle::W,
        ];
        let target_id = |handle: Handle| ui.scope_id().with(("crop-target", handle as u8));
        let hovered = ui.input(|input| input.pointer.hover_pos()).and_then(|pos| {
            (ui.clip_rect().contains(pos)
                && ui
                    .ctx()
                    .layer_id_at(pos)
                    .is_none_or(|layer| layer.order != egui::Order::Foreground))
            .then(|| {
                handles
                    .iter()
                    .find(|(_, point)| point.distance(pos) <= 12.0)
                    .map(|(handle, _)| *handle)
            })
            .flatten()
        });
        for handle in targets {
            let pos = if handle == Handle::Move {
                screen.center()
            } else {
                handles
                    .iter()
                    .find(|(candidate, _)| *candidate == handle)
                    .unwrap()
                    .1
            };
            let target = ui.interact(
                Rect::from_center_size(pos, Vec2::splat(24.0)),
                target_id(handle),
                if saving {
                    Sense::hover()
                } else {
                    Sense::focusable_noninteractive()
                },
            );
            crate::keyboard_navigation::register(
                ui.ctx(),
                crate::keyboard_navigation::CROP,
                1,
                false,
                &target,
            );
            target.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, !saving, handle_label(handle))
            });
            if !saving && target.has_focus() {
                self.selected = handle;
                ui.ctx().memory_mut(|m| {
                    m.set_focus_lock_filter(
                        target.id,
                        egui::EventFilter {
                            horizontal_arrows: true,
                            vertical_arrows: true,
                            ..Default::default()
                        },
                    )
                });
            }
        }
        self.keyboard_focused = !saving
            && targets.iter().any(|handle| {
                ui.ctx()
                    .memory(|memory| memory.has_focus(target_id(*handle)))
            });
        if !saving
            && response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
            && ui.clip_rect().contains(pos)
            && ui
                .ctx()
                .layer_id_at(pos)
                .is_none_or(|layer| layer.order != egui::Order::Foreground)
            && let Some(handle) = handles
                .iter()
                .find(|(_, p)| p.distance(pos) <= 12.0)
                .map(|(h, _)| *h)
                .or_else(|| screen.contains(pos).then_some(Handle::Move))
        {
            self.selected = handle;
            ui.ctx().memory_mut(|memory| {
                memory.request_focus(target_id(handle));
                memory.move_focus(egui::FocusDirection::None);
            });
            self.keyboard_focused = true;
        }
        if !saving
            && response.drag_started()
            && let Some(pos) = ui.input(|input| input.pointer.press_origin())
            && ui.clip_rect().contains(pos)
            && ui
                .ctx()
                .layer_id_at(pos)
                .is_none_or(|layer| layer.order != egui::Order::Foreground)
        {
            self.active = handles
                .iter()
                .find(|(_, p)| p.distance(pos) <= 12.0)
                .map(|(h, _)| *h)
                .or_else(|| screen.contains(pos).then_some(Handle::Move));
            if let Some(h) = self.active {
                self.selected = h;
                ui.ctx().memory_mut(|memory| {
                    memory.request_focus(target_id(h));
                    memory.move_focus(egui::FocusDirection::None);
                });
                self.keyboard_focused = true;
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
        if !saving
            && !ui.ctx().text_edit_focused()
            && !egui::Popup::is_any_open(ui.ctx())
            && (self.keyboard_focused || hovered.is_some())
        {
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
                ui.ctx()
                    .memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
                if let Some(handle) = hovered {
                    self.selected = handle;
                    ui.ctx().memory_mut(|memory| {
                        memory.request_focus(target_id(handle));
                        memory.move_focus(egui::FocusDirection::None);
                    });
                    self.keyboard_focused = true;
                }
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
        let active_selection = self.keyboard_focused || self.active.is_some();
        let grid_color = if active_selection && self.selected == Handle::Move {
            Color32::from_rgb(255, 205, 55)
        } else {
            Color32::from_white_alpha(140)
        };
        for t in [1.0 / 3.0, 2.0 / 3.0] {
            let x = egui::lerp(screen.x_range(), t);
            let y = egui::lerp(screen.y_range(), t);
            p.line_segment(
                [Pos2::new(x, screen.top()), Pos2::new(x, screen.bottom())],
                Stroke::new(1.0, grid_color),
            );
            p.line_segment(
                [Pos2::new(screen.left(), y), Pos2::new(screen.right(), y)],
                Stroke::new(1.0, grid_color),
            );
        }
        for (handle, pos) in handle_positions(screen) {
            let selected =
                active_selection && (self.selected == Handle::Move || self.selected == handle);
            let radius = if selected { 6.5 } else { 5.0 };
            p.circle_filled(
                pos,
                radius,
                if selected {
                    Color32::from_rgb(255, 205, 55)
                } else {
                    Color32::WHITE
                },
            );
            p.circle_stroke(
                pos,
                radius,
                Stroke::new(
                    if selected { 1.5 } else { 1.0 },
                    if selected {
                        Color32::WHITE
                    } else {
                        Color32::BLACK
                    },
                ),
            );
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
    pub fn controls_width(&self, ui: &egui::Ui, compact: bool, aspect_in_menu: bool) -> f32 {
        let spacing = ui.spacing();
        let font = egui::TextStyle::Button.resolve(ui.style());
        let measure = |text: &str| {
            ui.painter()
                .layout_no_wrap(text.to_owned(), font.clone(), ui.visuals().text_color())
                .size()
                .x
                .ceil()
        };
        let button =
            |label| (measure(label) + 2.0 * spacing.button_padding.x).max(spacing.interact_size.x);
        let mut width = button(tr("save-crop")) + button(tr("cancel"));
        let mut count = 2;
        if compact {
            width += button(tr("save-copy-short")) + button("…");
            count += 2;
        } else {
            width += button(tr("save-cropped-copy")) + button(tr("overwrite-original"));
            for checkbox in [tr("snap-to-edges"), tr("magnifier")] {
                width += measure(checkbox)
                    + 22.0
                    + spacing.icon_spacing.max(8.0)
                    + 2.0 * spacing.button_padding.x;
            }
            count += 4;
            if self.existing_crop {
                width += button(tr("remove-crop"));
                count += 1;
            }
        }
        if !aspect_in_menu {
            let ratio = measure(self.aspect.oriented_label(self.aspect_flipped))
                + spacing.icon_width
                + spacing.item_spacing.x
                + 2.0 * spacing.button_padding.x;
            width += ratio.max(spacing.combo_width)
                + 32.0_f32.max(spacing.interact_size.x)
                + crate::ui_design::group_gap(ui)
                + 2.0;
            count += 3;
        }
        width + (count - 1) as f32 * spacing.item_spacing.x + 4.0
    }

    pub fn controls(
        &mut self,
        ui: &mut egui::Ui,
        original: [u32; 2],
        saving: bool,
        compact: bool,
        aspect_in_menu: bool,
    ) -> Action {
        macro_rules! control {
            ($ui:expr, $widget:expr) => {{
                let response = $widget;
                crate::keyboard_navigation::register(
                    $ui.ctx(),
                    crate::keyboard_navigation::CROP,
                    0,
                    true,
                    &response,
                );
                response
            }};
        }
        let b = self.bounds(original);
        let mut action = Action::None;
        ui.add_enabled_ui(!saving, |ui| {
            ui.horizontal(|ui| {
                if control!(ui, ui.button(tr("save-crop")))
                    .on_hover_text(tr("save-to-an-edit-file-and-keep-the"))
                    .clicked()
                {
                    action = Action::Save(b);
                }
                if control!(
                    ui,
                    ui.button(tr(if compact {
                        "save-copy-short"
                    } else {
                        "save-cropped-copy"
                    }))
                )
                .on_hover_text(tr("create-a-second-image-and-keep-the-original"))
                .clicked()
                {
                    action = Action::Export(b);
                }
                let old_aspect = self.aspect;
                let old_orientation = self.aspect_flipped;
                if compact {
                    let overflow =
                        control!(ui, ui.button("…")).on_hover_text(tr("crop-more-options"));
                    #[cfg(test)]
                    if aspect_in_menu {
                        record_aspect_control_visibility(ui, &overflow);
                    }
                    #[cfg(test)]
                    ui.ctx().data_mut(|data| {
                        data.insert_temp(egui::Id::unique("test-crop-overflow"), overflow.id);
                    });
                    let mut options =
                        |ui: &mut egui::Ui, menu: &mut crate::menu_navigation::Items| {
                            if menu.item(ui.button(tr("overwrite-original"))).clicked() {
                                action = Action::CheckOverwrite(b);
                                ui.close();
                            }
                            if self.existing_crop
                                && menu.item(ui.button(tr("remove-crop"))).clicked()
                            {
                                action = Action::Reset;
                                ui.close();
                            }
                            menu.item(crate::widgets::checkbox(
                                ui,
                                &mut self.snap,
                                tr("snap-to-edges"),
                            ));
                            menu.item(crate::widgets::checkbox(
                                ui,
                                &mut self.loupe,
                                tr("magnifier"),
                            ));
                            if aspect_in_menu {
                                ui.separator();
                                for ratio in AspectRatio::ALL {
                                    if menu
                                        .item(ui.selectable_value(
                                            &mut self.aspect,
                                            ratio,
                                            ratio.oriented_label(self.aspect_flipped),
                                        ))
                                        .clicked()
                                    {
                                        ui.close();
                                    }
                                }
                                let orientation = menu.item(ui.add_enabled(
                                    !matches!(self.aspect, AspectRatio::Free | AspectRatio::Square),
                                    egui::Button::new(tr("swap-aspect-ratio-orientation")),
                                ));
                                #[cfg(test)]
                                ui.ctx().data_mut(|data| {
                                    data.insert_temp(
                                        egui::Id::unique("test-crop-overflow-last"),
                                        (orientation.id, orientation.rect, ui.clip_rect()),
                                    );
                                });
                                if orientation.clicked() {
                                    self.aspect_flipped = !self.aspect_flipped;
                                    ui.close();
                                }
                            }
                        };
                    crate::menu_navigation::popup(&overflow, None, |ui, menu| {
                        if aspect_in_menu {
                            let margin = ui.spacing().menu_margin.sum().y;
                            let available =
                                ui.ctx().content_rect().bottom() - overflow.rect.bottom();
                            egui::ScrollArea::vertical()
                                .max_height((available - margin - 8.0).max(1.0))
                                .show(ui, |ui| {
                                    options(ui, menu);
                                    menu.reveal_focused(ui);
                                });
                        } else {
                            options(ui, menu);
                        }
                    });
                } else {
                    if control!(ui, ui.button(tr("overwrite-original"))).clicked() {
                        action = Action::CheckOverwrite(b);
                    }
                    if self.existing_crop && control!(ui, ui.button(tr("remove-crop"))).clicked() {
                        action = Action::Reset;
                    }
                    control!(
                        ui,
                        crate::widgets::checkbox(ui, &mut self.snap, tr("snap-to-edges"))
                    );
                    control!(
                        ui,
                        crate::widgets::checkbox(ui, &mut self.loupe, tr("magnifier"))
                    );
                }
                if control!(ui, ui.button(tr("cancel"))).clicked() {
                    action = Action::Cancel;
                }
                if !aspect_in_menu {
                    ui.add_space(crate::ui_design::group_gap(ui));
                    ui.separator();
                    let aspect_response = crate::menu_navigation::combo(
                        ui,
                        "crop-aspect-ratio",
                        egui::ComboBox::from_id_salt("crop-aspect-ratio")
                            .selected_text(self.aspect.oriented_label(self.aspect_flipped)),
                        |ui, menu| {
                            for ratio in AspectRatio::ALL {
                                menu.item(ui.selectable_value(
                                    &mut self.aspect,
                                    ratio,
                                    ratio.oriented_label(self.aspect_flipped),
                                ));
                            }
                        },
                    )
                    .response
                    .on_hover_text(tr("crop-aspect-ratio-free-leaves-the-ratio-unlocked"));
                    #[cfg(test)]
                    record_aspect_control_visibility(ui, &aspect_response);
                    crate::keyboard_navigation::register(
                        ui.ctx(),
                        crate::keyboard_navigation::CROP,
                        0,
                        true,
                        &aspect_response,
                    );
                    let flipped = control!(
                        ui,
                        aspect_flip_button(
                            ui,
                            !matches!(self.aspect, AspectRatio::Free | AspectRatio::Square)
                        )
                    )
                    .on_hover_text(tr("swap-aspect-ratio-orientation"))
                    .clicked();
                    if flipped {
                        self.aspect_flipped = !self.aspect_flipped;
                    }
                }
                if (self.aspect != old_aspect || self.aspect_flipped != old_orientation)
                    && let Some(ratio) = self.aspect.normalized(original, self.aspect_flipped)
                {
                    self.rect = fit_ratio_in_rect(self.rect, ratio);
                }
            });
        });
        if self.confirm_overwrite {
            let confirmation_id = egui::Id::unique("crop-overwrite-confirmation");
            egui::Modal::new(confirmation_id)
                .area(crate::widgets::centered_floating_area(
                    ui.ctx(),
                    confirmation_id,
                    egui::vec2(460.0, 200.0),
                ))
                .frame(crate::widgets::dialog_frame(ui.ctx()))
                .show(ui.ctx(), |ui| {
                    ui.set_width(420.0_f32.min((ui.ctx().content_rect().width() - 56.0).max(1.0)));
                    if crate::widgets::dialog_header(
                        ui,
                        confirmation_id,
                        tr("overwrite-original-2"),
                    )
                    .clicked()
                    {
                        self.confirm_overwrite = false;
                    }
                    ui.add_space(12.0);
                    ui.label(
                        egui::RichText::new(tr(
                            "the-original-file-will-be-permanently-replaced-with",
                        ))
                        .size(crate::theme::font_size(ui.ctx(), 14.0)),
                    );
                    crate::widgets::dialog_footer(ui, |ui| {
                        if ui.button(tr("cancel")).clicked() {
                            self.confirm_overwrite = false;
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(tr("overwrite-original-3"))
                                        .color(Color32::WHITE),
                                )
                                .fill(Color32::from_rgb(170, 48, 42)),
                            )
                            .clicked()
                        {
                            action = Action::Overwrite(b);
                            self.confirm_overwrite = false;
                        }
                    });
                });
        }
        action
    }
    pub fn dimensions_label(&self, original: [u32; 2]) -> String {
        let bounds = self.bounds(original);
        format!(
            "{} × {} px",
            crate::number_format::integer(u64::from(bounds.width)),
            crate::number_format::integer(u64::from(bounds.height))
        )
    }
    pub fn coordinates(&self, original: [u32; 2]) -> String {
        let b = self.bounds(original);
        trf(
            "crop-x-y-px",
            &[
                (
                    "a",
                    (crate::number_format::integer(u64::from(b.x))).to_string(),
                ),
                (
                    "b",
                    (crate::number_format::integer(u64::from(b.y))).to_string(),
                ),
                (
                    "c",
                    (crate::number_format::integer(u64::from(b.width))).to_string(),
                ),
                (
                    "d",
                    (crate::number_format::integer(u64::from(b.height))).to_string(),
                ),
            ],
        )
    }
    pub fn preview_details(original: [u32; 2], preview: [usize; 2]) -> Option<String> {
        (preview[0] < original[0] as usize || preview[1] < original[1] as usize).then(|| {
            trf(
                "preview-the-crop-uses-the-original",
                &[
                    (
                        "a",
                        (crate::number_format::integer(preview[0] as u64)).to_string(),
                    ),
                    (
                        "b",
                        (crate::number_format::integer(preview[1] as u64)).to_string(),
                    ),
                ],
            )
        })
    }
    fn adjust(&mut self, h: Handle, d: Vec2, image: Rect, original: [u32; 2]) {
        self.snap_x = None;
        self.snap_y = None;
        // A locked aspect ratio may be physically impossible at 1×1 pixels;
        // never give clamp an inverted range for those tiny sources.
        let min_x = (1.0 / original[0] as f32).min(self.rect.width());
        let min_y = (1.0 / original[1] as f32).min(self.rect.height());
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
        let before = self.rect;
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
        if let Some(ratio) = self.aspect.normalized(original, self.aspect_flipped) {
            self.rect = constrain_ratio(before, self.rect, h, ratio, d, original);
            if let Some(x) = self.snap_x
                && (if l {
                    self.rect.left()
                } else {
                    self.rect.right()
                } - x)
                    .abs()
                    > 0.00001
            {
                self.snap_x = None;
            }
            if let Some(y) = self.snap_y
                && (if t {
                    self.rect.top()
                } else {
                    self.rect.bottom()
                } - y)
                    .abs()
                    > 0.00001
            {
                self.snap_y = None;
            }
        }
    }
}

fn aspect_flip_button(ui: &mut egui::Ui, enabled: bool) -> egui::Response {
    ui.add_enabled_ui(enabled, |ui| {
        let response =
            ui.add(egui::Button::new("").min_size(Vec2::new(32.0, ui.spacing().interact_size.y)));
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                ui.is_enabled(),
                tr("swap-aspect-ratio-orientation"),
            )
        });
        let center = response.rect.center();
        let stroke = ui.style().interact(&response).fg_stroke;
        ui.painter()
            .arrow(center + Vec2::new(-7.0, -4.0), Vec2::new(14.0, 0.0), stroke);
        ui.painter()
            .arrow(center + Vec2::new(7.0, 4.0), Vec2::new(-14.0, 0.0), stroke);
        response
    })
    .inner
}

fn fit_ratio_in_rect(rect: Rect, ratio: f32) -> Rect {
    let width = rect.width().min(rect.height() * ratio);
    Rect::from_center_size(rect.center(), Vec2::new(width, width / ratio))
}

fn constrain_ratio(
    before: Rect,
    candidate: Rect,
    handle: Handle,
    ratio: f32,
    delta: Vec2,
    original: [u32; 2],
) -> Rect {
    let (left, right, top, bottom) = handle.edges();
    let center = before.center();
    let max_w = if left {
        before.right()
    } else if right {
        1.0 - before.left()
    } else {
        2.0 * center.x.min(1.0 - center.x)
    };
    let max_h = if top {
        before.bottom()
    } else if bottom {
        1.0 - before.top()
    } else {
        2.0 * center.y.min(1.0 - center.y)
    };
    let width_from_x = (left || right)
        && (!(top || bottom)
            || (delta.x * original[0] as f32).abs() >= (delta.y * original[1] as f32).abs());
    let wanted = if width_from_x {
        candidate.width()
    } else {
        candidate.height() * ratio
    };
    let max_width = max_w.min(max_h * ratio).max(f32::EPSILON);
    let min_width = (1.0 / original[0] as f32)
        .max(ratio / original[1] as f32)
        .min(max_width);
    let width = wanted.clamp(min_width, max_width);
    let height = width / ratio;
    let x = if left {
        before.right() - width
    } else if right {
        before.left()
    } else {
        center.x - width / 2.0
    };
    let y = if top {
        before.bottom() - height
    } else if bottom {
        before.top()
    } else {
        center.y - height / 2.0
    };
    Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, height))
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
        Handle::Move => tr("entire-crop"),
        Handle::Nw => tr("top-left-corner"),
        Handle::N => tr("top-edge"),
        Handle::Ne => tr("top-right-corner"),
        Handle::E => tr("right-edge"),
        Handle::Se => tr("bottom-right-corner"),
        Handle::S => tr("bottom-edge"),
        Handle::Sw => tr("bottom-left-corner"),
        Handle::W => tr("left-edge"),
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
    fn locked_ratios_preserve_anchor_bounds_and_pixel_ratio() {
        let handles = [
            Handle::Nw,
            Handle::N,
            Handle::Ne,
            Handle::E,
            Handle::Se,
            Handle::S,
            Handle::Sw,
            Handle::W,
        ];
        let image = Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 600.0));
        for original in [[4000, 3000], [1200, 2000], [3, 2], [2, 3], [1, 1]] {
            for aspect in AspectRatio::ALL
                .into_iter()
                .filter(|a| *a != AspectRatio::Free)
            {
                for flipped in [false, true] {
                    let ratio = aspect.normalized(original, flipped).unwrap();
                    let initial = fit_ratio_in_rect(
                        Rect::from_min_max(Pos2::new(0.1, 0.1), Pos2::new(0.9, 0.9)),
                        ratio,
                    );
                    for handle in handles {
                        for delta in [Vec2::new(-0.3, -0.2), Vec2::new(0.35, 0.25)] {
                            let mut state = State::new();
                            state.aspect = aspect;
                            state.aspect_flipped = flipped;
                            state.selected = handle;
                            state.snap = false;
                            state.rect = initial;
                            state.adjust(handle, delta, image, original);
                            let rect = state.rect;
                            assert!(
                                rect.left() >= -0.00001
                                    && rect.top() >= -0.00001
                                    && rect.right() <= 1.00001
                                    && rect.bottom() <= 1.00001,
                                "{original:?} {aspect:?} {handle:?}: {rect:?}"
                            );
                            assert!(
                                (rect.width() / rect.height() - ratio).abs() < 0.0001,
                                "{original:?} {aspect:?} {handle:?}"
                            );
                            let (l, r, t, b) = handle.edges();
                            if l {
                                assert!((rect.right() - initial.right()).abs() < 0.00001);
                            }
                            if r {
                                assert!((rect.left() - initial.left()).abs() < 0.00001);
                            }
                            if t {
                                assert!((rect.bottom() - initial.bottom()).abs() < 0.00001);
                            }
                            if b {
                                assert!((rect.top() - initial.top()).abs() < 0.00001);
                            }
                            if !l && !r {
                                assert!((rect.center().x - initial.center().x).abs() < 0.00001);
                            }
                            if !t && !b {
                                assert!((rect.center().y - initial.center().y).abs() < 0.00001);
                            }
                            let pixels = state.bounds(original);
                            let physical = ratio * original[0] as f32 / original[1] as f32;
                            assert!(
                                (pixels.width as f32 - pixels.height as f32 * physical).abs()
                                    <= physical.max(1.0) + 0.01,
                                "pixel ratio {aspect:?} {pixels:?}"
                            );
                        }
                    }
                    let mut moving = State::new();
                    moving.aspect = aspect;
                    moving.aspect_flipped = flipped;
                    moving.rect = initial;
                    moving.snap = false;
                    moving.adjust(Handle::Move, Vec2::new(0.7, -0.7), image, original);
                    assert!((moving.rect.size() - initial.size()).length() < 0.00001);
                }
            }
        }
    }

    #[test]
    fn confirmation_blocks_crop_drag() {
        let ctx = egui::Context::default();
        let mut state = State::new();
        state.rect = Rect::from_min_max(Pos2::new(0.2, 0.2), Pos2::new(0.6, 0.6));
        state.confirm_overwrite = true;
        let before = state.rect;
        let image = Rect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(600.0, 400.0));
        let start = to_screen(state.rect, image).center();
        let end = start + Vec2::new(60.0, 40.0);
        let click = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for events in [
            vec![],
            vec![egui::Event::PointerMoved(start), click(start, true)],
            vec![egui::Event::PointerMoved(end)],
            vec![click(end, false)],
        ] {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 800.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    state.show(
                        ui,
                        egui::TextureId::User(1),
                        image,
                        [900, 600],
                        [900, 600],
                        false,
                    );
                },
            );
            output.textures_delta.clear();
        }
        assert_eq!(state.rect, before);
        assert!(state.active.is_none());
    }

    #[test]
    fn dragging_inside_moves_crop_without_shift() {
        let ctx = egui::Context::default();
        let mut state = State::new();
        state.snap = false;
        state.rect = Rect::from_min_max(Pos2::new(0.2, 0.2), Pos2::new(0.6, 0.6));
        let image = Rect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(600.0, 400.0));
        let start = to_screen(state.rect, image).center();
        let end = start + Vec2::new(60.0, 40.0);
        let click = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for events in [
            vec![],
            vec![egui::Event::PointerMoved(start), click(start, true)],
            vec![egui::Event::PointerMoved(end)],
            vec![click(end, false)],
        ] {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 800.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    state.show(
                        ui,
                        egui::TextureId::User(1),
                        image,
                        [900, 600],
                        [900, 600],
                        false,
                    )
                },
            );
            output.textures_delta.clear();
        }
        assert_eq!(state.selected, Handle::Move);
        assert!((state.rect.left() - 0.3).abs() < 0.001);
        assert!((state.rect.top() - 0.3).abs() < 0.001);
        assert!((state.rect.size() - Vec2::splat(0.4)).length() < 0.001);
    }

    #[test]
    fn hovered_handle_arrows_use_source_pixels_and_shift_ten() {
        let ctx = egui::Context::default();
        let mut state = State::new();
        state.snap = false;
        let image = Rect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(600.0, 400.0));
        let mut run = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 800.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    state.show(
                        ui,
                        egui::TextureId::User(1),
                        image,
                        [900, 600],
                        [900, 600],
                        false,
                    )
                },
            );
            output.textures_delta.clear();
        };
        let key = |mods| egui::Event::Key {
            key: egui::Key::ArrowLeft,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: mods,
        };
        run(vec![egui::Event::PointerMoved(image.right_center())]);
        run(vec![key(egui::Modifiers::NONE)]);
        run(vec![egui::Event::Key {
            key: egui::Key::ArrowLeft,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        run(vec![
            egui::Event::ModifiersChanged(egui::Modifiers::SHIFT),
            key(egui::Modifiers::SHIFT),
        ]);
        assert_eq!(state.selected, Handle::E);
        assert_eq!(state.bounds([900, 600]).width, 889);
    }

    #[test]
    fn foreground_overlay_and_saving_do_not_activate_hovered_handle() {
        for saving in [false, true] {
            let ctx = egui::Context::default();
            let mut state = State::new();
            state.snap = false;
            let image = Rect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(600.0, 400.0));
            let point = image.left_top();
            for events in [
                vec![egui::Event::PointerMoved(point)],
                vec![],
                vec![egui::Event::Key {
                    key: egui::Key::ArrowRight,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            ] {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            Vec2::new(1000.0, 800.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        state.show(
                            ui,
                            egui::TextureId::User(1),
                            image,
                            [900, 600],
                            [900, 600],
                            saving,
                        );
                        if !saving {
                            egui::Area::new(egui::Id::unique("crop-test-overlay"))
                                .order(egui::Order::Foreground)
                                .fixed_pos(point - Vec2::splat(10.0))
                                .show(ui.ctx(), |ui| {
                                    ui.allocate_rect(
                                        Rect::from_min_size(
                                            point - Vec2::splat(10.0),
                                            Vec2::splat(40.0),
                                        ),
                                        Sense::click(),
                                    );
                                });
                        }
                    },
                );
                output.textures_delta.clear();
            }
            assert_eq!(state.selected, Handle::Move, "saving={saving}");
            assert_eq!(state.bounds([900, 600]).x, 0);
            assert!(!state.interaction().focused);
        }
    }

    #[test]
    fn compact_aspect_menu_scrolls_to_the_last_action() {
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| {
            style
                .text_styles
                .insert(egui::TextStyle::Button, egui::FontId::proportional(24.0));
            style.spacing.item_spacing.y = 8.0;
        });
        let mut state = State::new();
        state.aspect = AspectRatio::FourThree;
        let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(760.0, 520.0));
        let mut time = 0.0;
        let mut frame =
            |state: &mut State, key: Option<egui::Key>, mut events: Vec<egui::Event>| {
                time += 0.1;
                if let Some(key) = key {
                    events.extend([true, false].map(|pressed| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }));
                }
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        time: Some(time),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        state.controls(ui, [900, 600], false, true, true);
                    },
                );
                output.textures_delta.clear();
            };
        frame(&mut state, None, vec![]);
        let anchor = ctx
            .data(|data| data.get_temp(egui::Id::unique("test-crop-overflow")))
            .unwrap();
        ctx.memory_mut(|memory| memory.request_focus(anchor));
        frame(&mut state, Some(egui::Key::Enter), vec![]);
        for _ in 0..3 {
            frame(&mut state, None, vec![]);
        }
        let last = || {
            ctx.data(|data| {
                data.get_temp::<(egui::Id, Rect, Rect)>(egui::Id::unique("test-crop-overflow-last"))
            })
            .unwrap()
        };
        let (id, rect, clip) = last();
        assert!(!clip.contains_rect(rect));
        frame(&mut state, Some(egui::Key::ArrowUp), vec![]);
        for _ in 0..8 {
            frame(&mut state, None, vec![]);
        }
        let (_, rect, clip) = last();
        assert!(ctx.memory(|memory| memory.has_focus(id)));
        assert!(clip.expand(0.5).contains_rect(rect) && bounds.contains_rect(rect));
        frame(&mut state, Some(egui::Key::Enter), vec![]);
        assert!(state.aspect_flipped);

        ctx.memory_mut(|memory| memory.request_focus(anchor));
        frame(&mut state, Some(egui::Key::Enter), vec![]);
        for _ in 0..3 {
            frame(&mut state, None, vec![]);
        }
        let (_, _, clip) = last();
        frame(
            &mut state,
            None,
            vec![
                egui::Event::PointerMoved(clip.center()),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -600.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        for _ in 0..8 {
            frame(&mut state, None, vec![]);
        }
        let (_, rect, clip) = last();
        assert!(clip.expand(0.5).contains_rect(rect));
        let pos = rect.center();
        frame(&mut state, None, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(
                &mut state,
                None,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        assert!(!state.aspect_flipped);
    }

    #[test]
    fn tab_reaches_each_crop_target_in_order() {
        let ctx = egui::Context::default();
        let mut state = State::new();
        let image = Rect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(600.0, 400.0));
        let targets = [
            Handle::Move,
            Handle::Nw,
            Handle::N,
            Handle::Ne,
            Handle::E,
            Handle::Se,
            Handle::S,
            Handle::Sw,
            Handle::W,
        ];
        let ids = std::cell::RefCell::new(Vec::new());
        let frame = |tab: bool, initial: bool, state: &mut State| {
            let events = if tab {
                vec![
                    egui::Event::Key {
                        key: egui::Key::Tab,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::Key {
                        key: egui::Key::Tab,
                        physical_key: None,
                        pressed: false,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]
            } else {
                vec![]
            };
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 800.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let target_ids: Vec<_> = targets
                        .iter()
                        .map(|handle| ui.scope_id().with(("crop-target", *handle as u8)))
                        .collect();
                    if initial {
                        ui.ctx()
                            .memory_mut(|memory| memory.request_focus(target_ids[0]));
                    }
                    *ids.borrow_mut() = target_ids;
                    state.show(
                        ui,
                        egui::TextureId::User(1),
                        image,
                        [900, 600],
                        [900, 600],
                        false,
                    );
                    let _ = ui.button("Uložit");
                },
            );
            output.textures_delta.clear();
        };
        frame(false, true, &mut state);
        frame(false, false, &mut state);
        for (index, target) in targets.iter().enumerate().skip(1) {
            frame(true, false, &mut state);
            frame(false, false, &mut state);
            assert_eq!(
                ctx.memory(|memory| memory.focused()),
                Some(ids.borrow()[index]),
                "target index {index}"
            );
            assert_eq!(state.selected, *target);
        }
        let focused = ids.borrow()[8];
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 800.0))),
                events: vec![egui::Event::Key {
                    key: egui::Key::ArrowRight,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| {
                state.show(
                    ui,
                    egui::TextureId::User(1),
                    image,
                    [900, 600],
                    [900, 600],
                    false,
                );
                let _ = ui.button("Uložit");
            },
        );
        output.textures_delta.clear();
        frame(false, false, &mut state);
        assert_eq!(
            ctx.memory(|memory| memory.focused()),
            Some(focused),
            "arrow must not trigger a spatial focus move"
        );
        assert_eq!(state.selected, Handle::W);
    }

    #[test]
    fn click_handle_then_arrow_keeps_selection_after_pointer_leaves() {
        let ctx = egui::Context::default();
        let mut state = State::new();
        state.snap = false;
        let image = Rect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(600.0, 400.0));
        let corner = image.left_top();
        let click = |pressed| egui::Event::PointerButton {
            pos: corner,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for events in [
            vec![],
            vec![egui::Event::PointerMoved(corner), click(true)],
            vec![click(false)],
            vec![egui::Event::PointerMoved(Pos2::new(900.0, 700.0))],
            vec![egui::Event::Key {
                key: egui::Key::ArrowRight,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ] {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 800.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    state.show(
                        ui,
                        egui::TextureId::User(1),
                        image,
                        [900, 600],
                        [900, 600],
                        false,
                    )
                },
            );
            output.textures_delta.clear();
        }
        assert_eq!(state.selected, Handle::Nw);
        assert_eq!(state.bounds([900, 600]).x, 1);
        assert!(state.interaction().focused);
    }

    #[test]
    fn crop_focus_targets_allow_tab_to_toolbar_and_back() {
        let ctx = egui::Context::default();
        let mut state = State::new();
        let image = Rect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(600.0, 400.0));
        let target = std::cell::Cell::new(None);
        let toolbar = std::cell::Cell::new(None);
        let frame = |state: &mut State, tab: Option<bool>, force_last: bool| {
            let mods = if tab == Some(true) {
                egui::Modifiers::SHIFT
            } else {
                egui::Modifiers::NONE
            };
            let events = tab
                .map(|_| {
                    vec![
                        egui::Event::ModifiersChanged(mods),
                        egui::Event::Key {
                            key: egui::Key::Tab,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: mods,
                        },
                        egui::Event::Key {
                            key: egui::Key::Tab,
                            physical_key: None,
                            pressed: false,
                            repeat: false,
                            modifiers: mods,
                        },
                    ]
                })
                .unwrap_or_default();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 800.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let id = ui.scope_id().with(("crop-target", Handle::W as u8));
                    target.set(Some(id));
                    if force_last {
                        ui.ctx().memory_mut(|memory| memory.request_focus(id));
                    }
                    state.show(
                        ui,
                        egui::TextureId::User(1),
                        image,
                        [900, 600],
                        [900, 600],
                        false,
                    );
                    toolbar.set(Some(ui.button("Uložit").id));
                },
            );
            output.textures_delta.clear();
        };
        frame(&mut state, None, true);
        frame(&mut state, None, false);
        assert!(ctx.memory(|memory| memory.has_focus(target.get().unwrap())));
        frame(&mut state, Some(false), false);
        assert!(
            ctx.memory(|memory| memory.has_focus(toolbar.get().unwrap())),
            "Tab must leave the crop targets for toolbar"
        );
        frame(&mut state, None, false);
        frame(&mut state, Some(true), false);
        frame(&mut state, None, false);
        assert!(
            ctx.memory(|memory| memory.has_focus(target.get().unwrap())),
            "Shift+Tab returns to the last crop target: focused={:?} expected={:?}, toolbar={:?}",
            ctx.memory(|m| m.focused()),
            target.get(),
            toolbar.get()
        );
    }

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
                                state.controls(ui, [900, 600], false, false, false);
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
