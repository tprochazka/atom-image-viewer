use super::*;
use crate::gallery::photo_actions::{ActionKind, Origin, PhotoAction};
use crate::localization::text as tr;

impl Viewer {
    pub(super) fn resolved_info_path(&mut self) -> Option<PathBuf> {
        if self.dialog != Dialog::PhotoInfo {
            return None;
        }
        if self.grid_info_path.is_some() && self.grid_info_detail_path != self.displayed_path {
            self.grid_info_path = None;
            self.grid_info_detail_path = None;
        }
        self.grid_info_path.clone().or_else(|| {
            if self.gallery.expanded {
                self.gallery.selected_path().map(ToOwned::to_owned)
            } else {
                self.path.clone()
            }
        })
    }
    fn grid_target_live(&self, action: &PhotoAction) -> bool {
        self.gallery.matches_photo_target(action)
            && (action.kind == ActionKind::Favorite
                || action.origin == Origin::Strip
                || self.gallery.selection == Some(action.item.index))
    }
    pub(super) fn process_grid_actions(&mut self, ctx: &egui::Context) {
        while let Some(action) = self.gallery.take_photo_action() {
            if !self.gallery.matches_photo_target(&action) {
                continue;
            }
            if action.kind == ActionKind::Favorite
                && self.grid_target_live(&action)
                && self.allowed(&action.item.path)
            {
                if let Some(worker) = &self.grid_prepare {
                    worker.cancel();
                }
                self.toggle_grid_favorite(action.item.path);
                continue;
            }
            let policy = self.policy.clone();
            let worker = self
                .grid_prepare
                .get_or_insert_with(|| grid_actions::PrepareWorker::new(ctx.clone(), policy));
            if !worker.request(action) {
                self.status = tr("the-item-cannot-be-verified-right-now").into();
            }
        }
        let result = self
            .grid_prepare
            .as_ref()
            .and_then(grid_actions::PrepareWorker::try_recv);
        let Some(result) = result else { return };
        let Some(prepared) = result else {
            self.status = tr("could-not-verify-the-photo").into();
            return;
        };
        self.apply_grid_prepared(prepared);
    }
    pub(super) fn apply_grid_prepared(&mut self, prepared: grid_actions::PreparedTarget) {
        let action = &prepared.action;
        if !self.gallery.matches_photo_target(action)
            || !privacy::accept_authorized(&self.policy, &prepared.proof, &action.item.path)
        {
            return;
        }
        if action.kind == ActionKind::Probe {
            self.gallery.set_photo_capability(
                action,
                prepared.crop_supported,
                prepared.rotate_supported,
            );
            return;
        }
        if !self.grid_target_live(action) {
            return;
        }
        let path = action.item.path.clone();
        let origin = match action.origin {
            Origin::Grid => MoveOrigin::Grid {
                generation: action.generation,
                index: action.item.index,
            },
            Origin::Strip => MoveOrigin::Strip {
                generation: action.generation,
                index: action.item.index,
            },
        };
        match action.kind {
            ActionKind::Probe => unreachable!(),
            ActionKind::Info => {
                if action.origin == Origin::Strip {
                    self.grid_info_path = Some(path);
                    self.grid_info_detail_path = self.displayed_path.clone();
                } else {
                    self.grid_info_path = None;
                    self.grid_info_detail_path = None;
                }
                self.dialog = Dialog::PhotoInfo;
                self.overlay = true;
            }
            ActionKind::Favorite => self.toggle_grid_favorite(path),
            ActionKind::Rename => self.open_rename_for_target(path, prepared.identity, origin),
            ActionKind::Move => self.open_move_for_target(path, prepared.identity, origin),
            ActionKind::Delete => self.delete_grid_target(path, prepared.identity),
            ActionKind::RotateClockwise | ActionKind::RotateCounterclockwise => {
                if !prepared.rotate_supported {
                    self.status = tr("permanent-rotation-is-available-only-for-jpeg").into();
                    return;
                }
                let Some(rotation) = prepared.rotation else {
                    self.status = tr("the-photo-cannot-be-rotated").into();
                    return;
                };
                self.rotate_grid_target(
                    path,
                    prepared.identity,
                    rotation,
                    action.kind == ActionKind::RotateClockwise,
                );
            }
            ActionKind::Crop => {
                if !prepared.crop_supported {
                    self.status = tr("cropping-is-supported-only-for-static-jpeg-and").into();
                    return;
                }
                let operation = self.operation_generation;
                self.request_gallery_select(action.item.clone());
                self.grid_crop_pending = Some((path, operation, prepared.identity));
            }
            ActionKind::Copy => self.copy_grid_target(path, prepared.identity),
            ActionKind::OpenWith => self.open_with_grid_target(action.clone(), prepared.identity),
        }
    }
    fn toggle_grid_favorite(&mut self, path: PathBuf) {
        let value = !self.favorites.contains(&path);
        if !self.set_photo_favorite(&path, value) {
            return;
        }
        if !value {
            self.gallery.remove_favorite_from_source(&path);
        }
        let _ = self
            .library
            .tx
            .send((self.generation, Command::Star(path, value)));
    }
    fn foreign_grid_operation_allowed(&self, path: &Path) -> bool {
        let foreign_decode = self.photo_in_flight && self.path.as_deref() != Some(path);
        !self.delete_pending
            && self.move_undo_worker.is_none()
            && self.move_pending.is_none()
            && self.rename_pending.is_none()
            && self.grid_rotation_pending.is_none()
            && (!self.busy || foreign_decode)
            && (!self.photo_in_flight || foreign_decode)
    }
    fn delete_grid_target(&mut self, path: PathBuf, expected: crate::crop::SourceIdentity) {
        if !crate::deletion::available() {
            return;
        }
        if !self.foreign_grid_operation_allowed(&path) {
            return;
        }
        self.begin_delete_timing(&path, "grid_or_strip");
        if self
            .deletion
            .tx
            .send(crate::deletion::Command::DeleteExpected {
                path: path.clone(),
                permanent: self.config.delete_permanently,
                expected,
            })
            .is_err()
        {
            self.end_delete_timing("staging_queue_failed");
            return;
        }
        self.delete_direction = i64::from(self.navigation_direction);
        self.delete_capture = if self.displayed_path.as_ref() == Some(&path) {
            self.texture
                .as_ref()
                .zip(self.photo.as_ref())
                .map(|(texture, photo)| PreviousFrame {
                    texture: texture.clone(),
                    original: photo.original,
                    path,
                    fit: self.fit,
                    zoom: self.zoom,
                    pan: self.pan,
                })
        } else {
            None
        };
        if self.delete_capture.is_some() {
            self.animation = None;
        }
        self.delete_pending = true;
        self.busy = true;
    }
    fn rotate_grid_target(
        &mut self,
        path: PathBuf,
        identity: crate::crop::SourceIdentity,
        rotation: grid_actions::RotationMetadata,
        clockwise: bool,
    ) {
        if !self.foreign_grid_operation_allowed(&path) {
            return;
        }
        self.grid_rotation_serial = self.grid_rotation_serial.wrapping_add(1);
        let id = self.grid_rotation_serial;
        self.grid_rotation_pending = Some(id);
        self.busy = true;
        let operation = self.operation_generation;
        let origin_session = self.collection_session;
        let policy = self.policy.clone();
        let mode = self.config.exif_rotation;
        let send = self.send.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = crate::crop_edits::rotate_preserving_crop(
                &path,
                clockwise,
                &identity,
                rotation.original,
                rotation.orientation,
                rotation.applied_crop,
                &policy,
                mode,
            )
            .map_err(|error| error.to_string());
            let _ = send.send(Event::GridRotated {
                id,
                operation,
                origin_session,
                source: path,
                result,
            });
            ctx.request_repaint();
        });
    }
    fn copy_grid_target(&mut self, path: PathBuf, expected: crate::crop::SourceIdentity) {
        if self.copy_pending {
            return;
        }
        self.copy_pending = true;
        let policy = self.policy.clone();
        let send = self.send.clone();
        let hwnd = self.hwnd;
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let worker = media::Worker::start(policy.clone());
            let result = (|| -> Result<(), String> {
                worker
                    .tx
                    .send(media::Command::Load(media::Request {
                        id: 1,
                        path: path.clone(),
                        prefetch: vec![],
                    }))
                    .map_err(|error| error.to_string())?;
                let reply = worker
                    .rx
                    .recv_timeout(Duration::from_secs(60))
                    .map_err(|error| error.to_string())?;
                let photo = reply.photo?;
                if photo.source_identity != expected
                    || crate::crop::source_identity(&path).map_err(|error| error.to_string())?
                        != photo.source_identity
                {
                    return Err(tr("the-photo-changed-while-copying").into());
                }
                crate::clipboard::copy_image(
                    &photo.pixels,
                    &path,
                    hwnd,
                    &policy,
                    photo.applied_crop.is_none(),
                )
                .map_err(|error| error.to_string())
            })();
            let _ = send.send(Event::Copied(result));
            ctx.request_repaint();
        });
    }
    fn open_with_grid_target(
        &mut self,
        action: PhotoAction,
        identity: crate::crop::SourceIdentity,
    ) {
        let path = action.item.path.clone();
        self.open_with_path = Some(path.clone());
        self.open_with_entries.clear();
        self.open_with_error = None;
        self.open_with_loading = true;
        self.grid_open_with = true;
        self.grid_open_with_armed = true;
        self.grid_open_with_pos = self.ctx.input(|input| input.pointer.hover_pos());
        self.grid_open_with_return_focus = self.ctx.memory(|memory| memory.focused());
        self.grid_open_with_action = Some(action);
        self.grid_open_with_identity = Some(identity);
        let send = self.send.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = crate::open_with::enumerate(&path);
            let _ = send.send(Event::OpenWithListed(path, result));
            ctx.request_repaint();
        });
    }
    pub(super) fn draw_grid_open_with(&mut self, ctx: &egui::Context) {
        if !self.grid_open_with {
            return;
        }
        let Some(action) = self.grid_open_with_action.clone() else {
            self.grid_open_with = false;
            return;
        };
        if !self.grid_target_live(&action) || !self.allowed(&action.item.path) {
            if let Some(id) = self.grid_open_with_popup.take() {
                egui::Popup::close_id(ctx, id);
            }
            self.grid_open_with = false;
            self.grid_open_with_action = None;
            self.grid_open_with_identity = None;
            return;
        }
        let position = self
            .grid_open_with_pos
            .unwrap_or_else(|| ctx.content_rect().center());
        let mut is_open = false;
        egui::Area::new(egui::Id::unique("grid-open-with-anchor"))
            .order(egui::Order::Foreground)
            .fixed_pos(position)
            .show(ctx, |ui| {
                let (_, anchor) =
                    ui.allocate_exact_size(egui::Vec2::splat(1.0), egui::Sense::click());
                if self.grid_open_with_armed {
                    crate::menu_navigation::open_popup(&anchor);
                    self.grid_open_with_armed = false;
                }
                let popup_id = egui::Popup::menu(&anchor).get_id();
                self.grid_open_with_popup = Some(popup_id);
                let expected = self.grid_open_with_identity.clone();
                crate::menu_navigation::popup(&anchor, None, |ui, menu| {
                    ui.set_min_width(260.0);
                    self.open_with_contents(ui, menu, action.item.path.clone(), expected, false);
                });
                is_open = egui::Popup::is_id_open(ctx, popup_id);
            });
        if !is_open {
            self.grid_open_with = false;
            self.grid_open_with_action = None;
            self.grid_open_with_identity = None;
            self.grid_open_with_popup = None;
            if let Some(id) = self.grid_open_with_return_focus.take() {
                ctx.memory_mut(|memory| memory.request_focus(id));
            }
        }
    }
}
