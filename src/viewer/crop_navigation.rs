use super::*;

const MIN_ZOOM: f32 = 0.01;
const MAX_ZOOM: f32 = 32.0;
const PAN_ID: &str = "crop_navigation_pan";

fn starts_primary_pan(shift: bool, on_handle: bool) -> bool {
    !shift && !on_handle
}

fn anchored_zoom(
    viewport: egui::Rect,
    image: egui::Rect,
    zoom: f32,
    step: f32,
    anchor: egui::Pos2,
) -> (f32, Vec2) {
    let next = (zoom * step).clamp(MIN_ZOOM, MAX_ZOOM);
    let ratio = next / zoom;
    let center = anchor + (image.center() - anchor) * ratio;
    (next, center - viewport.center())
}

impl Viewer {
    fn crop_zoom(&mut self, viewport: egui::Rect, anchor: egui::Pos2, step: f32, dpi: f32) {
        let Some(photo) = &self.photo else { return };
        let image = Self::photo_rect(viewport, photo.original, dpi, self.fit, self.zoom, self.pan);
        let native_width = photo.original[0] as f32 / dpi;
        if native_width <= 0.0 || image.width() <= 0.0 {
            return;
        }
        let scale = image.width() / native_width;
        (self.zoom, self.pan) = anchored_zoom(viewport, image, scale, step, anchor);
        self.fit = false;
    }

    pub(super) fn crop_navigation(&mut self, ui: &egui::Ui, viewport: egui::Rect) -> bool {
        let ctx = ui.ctx();
        let id = egui::Id::unique(PAN_ID);
        let (
            pointer,
            origin,
            delta,
            shift,
            middle,
            primary,
            middle_pressed,
            primary_pressed,
            scroll,
        ) = ctx.input(|i| {
            (
                i.pointer.hover_pos(),
                i.pointer.press_origin(),
                i.pointer.delta(),
                i.modifiers.shift,
                i.pointer.button_down(egui::PointerButton::Middle),
                i.pointer.primary_down(),
                i.pointer.button_pressed(egui::PointerButton::Middle),
                i.pointer.button_pressed(egui::PointerButton::Primary),
                i.smooth_scroll_delta.y,
            )
        });
        let eligible = pointer.is_some_and(|pos| {
            ui.max_rect().contains(pos)
                && ctx
                    .layer_id_at(pos)
                    .is_none_or(|layer| layer.order != egui::Order::Foreground)
        }) && !ctx.text_edit_focused()
            && !egui::Popup::is_any_open(ctx);
        let mut active = ctx.data(|data| data.get_temp::<egui::PointerButton>(id));
        let previous = active;
        if active.is_some_and(|button| match button {
            egui::PointerButton::Primary => !primary,
            egui::PointerButton::Middle => !middle,
            _ => true,
        }) {
            active = None;
        }
        if eligible && middle_pressed {
            active = Some(egui::PointerButton::Middle);
        }
        if eligible && primary_pressed && active.is_none() {
            let on_handle = self
                .photo
                .as_ref()
                .zip(self.crop_session.as_ref())
                .and_then(|(photo, session)| {
                    session.state.as_ref().zip(origin).map(|(state, pos)| {
                        let image = Self::photo_rect(
                            viewport,
                            photo.original,
                            ctx.pixels_per_point(),
                            self.fit,
                            self.zoom,
                            self.pan,
                        );
                        state.handle_at(image, pos)
                    })
                })
                .unwrap_or(false);
            if starts_primary_pan(shift, on_handle) {
                active = Some(egui::PointerButton::Primary);
            }
        }
        ctx.data_mut(|data| {
            if let Some(button) = active {
                data.insert_temp(id, button);
            } else {
                data.remove::<egui::PointerButton>(id);
            }
        });
        if active.is_some() && active == previous && !middle_pressed && !primary_pressed {
            self.pan += delta;
        }
        if eligible
            && scroll != 0.0
            && let Some(anchor) = pointer
        {
            self.crop_zoom(
                viewport,
                anchor,
                (scroll * 0.002).exp(),
                ctx.pixels_per_point(),
            );
        }
        active.is_some()
    }

    pub(super) fn crop_pan_active(&self, ctx: &egui::Context) -> bool {
        ctx.data(|data| {
            data.get_temp::<egui::PointerButton>(egui::Id::unique(PAN_ID))
                .is_some()
        })
    }

    pub(super) fn reset_crop_pan(ctx: &egui::Context) {
        ctx.data_mut(|data| {
            data.remove::<egui::PointerButton>(egui::Id::unique(PAN_ID));
        });
    }

    pub(super) fn crop_keyboard(&mut self, ctx: &egui::Context) {
        use crate::shortcuts::{self, Action};
        if ctx.text_edit_focused() || egui::Popup::is_any_open(ctx) {
            return;
        }
        while shortcuts::consume(ctx, &self.config.shortcuts, Action::ZoomIn, true) {
            self.crop_zoom(
                self.photo_viewport,
                self.photo_viewport.center(),
                1.2,
                ctx.pixels_per_point(),
            );
        }
        while shortcuts::consume(ctx, &self.config.shortcuts, Action::ZoomOut, true) {
            self.crop_zoom(
                self.photo_viewport,
                self.photo_viewport.center(),
                1.0 / 1.2,
                ctx.pixels_per_point(),
            );
        }
        if shortcuts::consume(ctx, &self.config.shortcuts, Action::Fit, false) {
            self.fit = true;
            self.pan = Vec2::ZERO;
        }
        if shortcuts::consume(ctx, &self.config.shortcuts, Action::ActualSize, false) {
            self.fit = false;
            self.zoom = 1.0;
            self.pan = Vec2::ZERO;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_keeps_anchor_fixed_and_respects_bounds() {
        let viewport = egui::Rect::from_min_size(egui::pos2(20.0, 40.0), egui::vec2(800.0, 600.0));
        let image = egui::Rect::from_center_size(
            viewport.center() + egui::vec2(30.0, -20.0),
            egui::vec2(400.0, 200.0),
        );
        let anchor = egui::pos2(300.0, 250.0);
        let (zoom, pan) = anchored_zoom(viewport, image, 0.5, 2.0, anchor);
        let new_center = viewport.center() + pan;
        assert!(
            ((anchor - image.center()) * (zoom / 0.5) - (anchor - new_center)).length() < 0.001
        );
        assert_eq!(
            anchored_zoom(viewport, image, 31.0, 2.0, anchor).0,
            MAX_ZOOM
        );
        assert_eq!(
            anchored_zoom(viewport, image, 0.02, 0.1, anchor).0,
            MIN_ZOOM
        );
    }

    #[test]
    fn primary_pan_reserves_handles_and_shift_for_crop() {
        assert!(starts_primary_pan(false, false));
        assert!(!starts_primary_pan(false, true));
        assert!(!starts_primary_pan(true, false));
        assert!(!starts_primary_pan(true, true));
    }
}
