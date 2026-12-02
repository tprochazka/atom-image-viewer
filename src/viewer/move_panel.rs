use super::*;
use crate::localization::{format as trf, text as tr};

pub(super) struct CollisionImage {
    pixels: Option<egui::ColorImage>,
    dimensions: Option<(u32, u32)>,
    modified: String,
}
pub(super) struct CollisionData {
    source: CollisionImage,
    target: CollisionImage,
    target_identity: crate::crop::SourceIdentity,
    target_path: PathBuf,
    suggested_name: String,
}
pub(super) struct Collision {
    data: CollisionData,
    source_texture: Option<egui::TextureHandle>,
    target_texture: Option<egui::TextureHandle>,
    pub(super) rename: bool,
    name: String,
    focus: bool,
    pub(super) originals_status: String,
    match_status: Option<CollisionMatch>,
    pub(super) zoom: f32,
    pub(super) pan: egui::Vec2,
    one_to_one: bool,
    pub(super) originals_full_ready: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CollisionMatch {
    Files,
    Pixels,
    DifferentFiles,
}

impl CollisionMatch {
    fn title(self) -> &'static str {
        match self {
            Self::Files => tr("a-file-already-exists-at-the-destination-identical"),
            Self::Pixels => tr("a-file-already-exists-at-the-destination-identical-2"),
            Self::DifferentFiles => tr("a-file-already-exists-at-the-destination-different"),
        }
    }

    fn short_title(self) -> &'static str {
        match self {
            Self::Files => tr("identical-files"),
            Self::Pixels => tr("identical-image"),
            Self::DifferentFiles => tr("different-files"),
        }
    }
}

impl Collision {
    pub(super) fn comparison_title(&self) -> &'static str {
        self.match_status.map_or(
            tr("a-file-already-exists-at-the-destination"),
            CollisionMatch::title,
        )
    }
}

pub(super) type CollisionOriginals = (Arc<media::Photo>, Arc<media::Photo>, bool);
fn collision_image(
    path: &Path,
    policy: &std::sync::RwLock<privacy::PrivacySnapshot>,
) -> Result<CollisionImage, String> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.file_type().is_symlink() {
        return Err(tr("the-destination-photo-is-not-a-regular-file").into());
    }
    let dimensions = image::image_dimensions(path).ok();
    let modified = meta
        .modified()
        .ok()
        .and_then(crate::date_format::local_file_time)
        .unwrap_or_else(|| tr("unknown-2").into());
    // Match the gallery's privacy-aware thumbnail path, including Shell cache
    // avoidance for protected folders and the bounded fallback decoder.
    let private = policy
        .read()
        .map(|snapshot| {
            let mut locked = snapshot.clone();
            locked.unlocked = false;
            !locked.allows(path)
        })
        .unwrap_or(true);
    let pixels = crate::thumbnails::comparison_thumbnail(path, 512, private, policy).ok();
    Ok(CollisionImage {
        pixels,
        dimensions,
        modified,
    })
}

fn normalized_target(text: &str) -> &str {
    let text = text.trim();
    if text.len() >= 2 && text.starts_with('"') && text.ends_with('"') {
        &text[1..text.len() - 1]
    } else {
        text
    }
}

fn destination_button_width(ui: &egui::Ui, label: &str) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    ui.painter()
        .layout_no_wrap(label.to_owned(), font, ui.visuals().text_color())
        .size()
        .x
        + 48.0
}
#[derive(Clone, Copy)]
enum DestinationIcon {
    Folder,
    Move,
    Numbered(Option<usize>),
}

fn destination_button(
    ui: &mut egui::Ui,
    label: &str,
    enabled: bool,
    primary: bool,
    width: f32,
    icon: DestinationIcon,
    path_tooltip: bool,
) -> egui::Response {
    let color = if primary {
        crate::theme::on_accent(ui.ctx())
    } else {
        ui.visuals().text_color()
    };
    let button = egui::Button::new("");
    let button = if primary {
        button.fill(crate::theme::accent(ui.ctx()))
    } else {
        button
    };
    let height = (egui::TextStyle::Button.resolve(ui.style()).size + 10.0).max(32.0);
    let response = ui
        .add_enabled_ui(enabled, |ui| ui.add_sized([width, height], button))
        .inner;
    crate::keyboard_navigation::register(
        ui.ctx(),
        crate::keyboard_navigation::MOVE,
        match icon {
            DestinationIcon::Move => 5,
            DestinationIcon::Numbered(_) => 3,
            _ => 1,
        },
        false,
        &response,
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let number_width = if matches!(icon, DestinationIcon::Numbered(_)) {
        24.0
    } else {
        0.0
    };
    if let DestinationIcon::Numbered(Some(number)) = icon {
        ui.painter().text(
            egui::pos2(response.rect.left() + 12.0, response.rect.center().y),
            egui::Align2::CENTER_CENTER,
            number.to_string(),
            egui::TextStyle::Button.resolve(ui.style()),
            color,
        );
    }
    let center = egui::pos2(
        if label.is_empty() {
            response.rect.center().x
        } else {
            response.rect.left() + number_width + 16.0
        },
        response.rect.center().y,
    );
    let stroke = egui::Stroke::new(
        1.5,
        if enabled {
            color
        } else {
            ui.visuals().weak_text_color()
        },
    );
    if matches!(icon, DestinationIcon::Move) {
        ui.painter().rect_stroke(
            egui::Rect::from_min_size(center + egui::vec2(-8.0, -4.0), egui::vec2(12.0, 11.0)),
            1.0,
            stroke,
            egui::StrokeKind::Inside,
        );
        ui.painter().line_segment(
            [
                center + egui::vec2(-2.0, -2.0),
                center + egui::vec2(7.0, -2.0),
            ],
            stroke,
        );
        ui.painter().line_segment(
            [
                center + egui::vec2(7.0, -2.0),
                center + egui::vec2(4.0, -5.0),
            ],
            stroke,
        );
        ui.painter().line_segment(
            [
                center + egui::vec2(7.0, -2.0),
                center + egui::vec2(4.0, 1.0),
            ],
            stroke,
        );
    } else {
        ui.painter().add(egui::Shape::closed_line(
            vec![
                center + egui::vec2(-8.0, -5.0),
                center + egui::vec2(-2.0, -5.0),
                center + egui::vec2(0.0, -2.0),
                center + egui::vec2(8.0, -2.0),
                center + egui::vec2(8.0, 6.0),
                center + egui::vec2(-8.0, 6.0),
            ],
            stroke,
        ));
    }
    let text_rect = egui::Rect::from_min_max(
        response.rect.min + egui::vec2(number_width + 32.0, 0.0),
        response.rect.max - egui::vec2(8.0, 0.0),
    );
    let font = egui::TextStyle::Button.resolve(ui.style());
    let truncated = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), color)
        .size()
        .x
        > text_rect.width();
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(text_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.set_clip_rect(child.clip_rect().intersect(text_rect));
    child.add(
        egui::Label::new(egui::RichText::new(label).font(font).color(color))
            .truncate()
            .selectable(false),
    );
    if path_tooltip && truncated {
        response.on_hover_text(label.to_owned())
    } else {
        response
    }
}

pub(super) fn folder_picker_button(ui: &mut egui::Ui, enabled: bool) -> egui::Response {
    let response = destination_button(ui, "", enabled, false, 40.0, DestinationIcon::Folder, false);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, enabled, tr("choose-folder"))
    });
    response.on_hover_text(tr("choose-folder"))
}

fn move_tab(ui: &mut egui::Ui, selected: bool, label: &str) -> egui::Response {
    let text = if selected {
        egui::RichText::new(label).color(crate::theme::on_accent(ui.ctx()))
    } else {
        egui::RichText::new(label)
    };
    let mut button = egui::Button::new(text)
        .selected(selected)
        .corner_radius(egui::CornerRadius {
            nw: 6,
            ne: 6,
            sw: 0,
            se: 0,
        });
    if selected {
        button = button.fill(crate::theme::accent(ui.ctx()));
    }
    let response = ui.add(button);
    crate::keyboard_navigation::register(
        ui.ctx(),
        crate::keyboard_navigation::MOVE,
        2,
        true,
        &response,
    );
    if selected {
        ui.painter().line_segment(
            [response.rect.left_bottom(), response.rect.right_bottom()],
            egui::Stroke::new(2.0, crate::theme::accent(ui.ctx())),
        );
    }
    response.on_hover_text(if label == tr("recent") { "R" } else { "F" })
}

fn recent_remove(ui: &mut egui::Ui) -> egui::Response {
    let response = crate::widgets::remove_button(ui, tr("remove-from-recent-folders"));
    crate::keyboard_navigation::register(
        ui.ctx(),
        crate::keyboard_navigation::MOVE,
        4,
        false,
        &response,
    );
    response
}

fn quick_move_index(event: &egui::Event, text_focused: bool) -> Option<usize> {
    if text_focused {
        return None;
    }
    let egui::Event::Key {
        key,
        physical_key,
        pressed: true,
        repeat: false,
        modifiers,
        ..
    } = event
    else {
        return None;
    };
    if *modifiers != egui::Modifiers::NONE {
        return None;
    }
    let keys = [
        egui::Key::Num1,
        egui::Key::Num2,
        egui::Key::Num3,
        egui::Key::Num4,
        egui::Key::Num5,
        egui::Key::Num6,
        egui::Key::Num7,
        egui::Key::Num8,
        egui::Key::Num9,
    ];
    keys.iter()
        .position(|candidate| *candidate == *key || Some(*candidate) == *physical_key)
}

fn category_key(event: &egui::Event, text_focused: bool) -> Option<bool> {
    if text_focused {
        return None;
    }
    let egui::Event::Key {
        key,
        pressed: true,
        repeat: false,
        modifiers,
        ..
    } = event
    else {
        return None;
    };
    if *modifiers != egui::Modifiers::NONE {
        return None;
    }
    match key {
        egui::Key::R => Some(false),
        egui::Key::F => Some(true),
        _ => None,
    }
}

impl Viewer {
    fn hide_move_panel(&mut self) {
        self.dialog = Dialog::None;
        if let Some(session) = &self.move_session
            && let MoveOrigin::Grid { generation, index } = session.origin
            && self.gallery.expanded
            && self.gallery.generation == generation
            && self.gallery.context == session.gallery_context
            && self.gallery.selection == Some(index)
        {
            if let Some(id) = self.ctx.memory(|memory| memory.focused()) {
                self.ctx.memory_mut(|memory| memory.surrender_focus(id));
            }
            self.gallery.request_grid_focus();
        }
    }

    pub(super) fn close_move_panel(&mut self) {
        self.hide_move_panel();
        self.move_session = None;
    }

    fn move_session_current(&self) -> bool {
        self.move_session.as_ref().is_some_and(|session| {
            let target_current = match session.origin {
                MoveOrigin::Detail => {
                    self.photo_request == session.photo_request
                        && self.path.as_ref() == Some(&session.source)
                        && self.displayed_path.as_ref() == Some(&session.source)
                        && self
                            .photo
                            .as_ref()
                            .is_some_and(|photo| photo.source_identity == session.identity)
                }
                MoveOrigin::Grid { generation, index } => {
                    self.gallery.expanded
                        && self.gallery.selection == Some(index)
                        && self.gallery.contains_photo_target(
                            generation,
                            session.gallery_context,
                            index,
                            &session.source,
                        )
                }
                MoveOrigin::Strip { generation, index } => {
                    !self.gallery.expanded
                        && self.gallery.contains_photo_target(
                            generation,
                            session.gallery_context,
                            index,
                            &session.source,
                        )
                }
            };
            let foreign_decode = matches!(
                session.origin,
                MoveOrigin::Grid { .. } | MoveOrigin::Strip { .. }
            ) && self.photo_in_flight
                && self.path.as_ref() != Some(&session.source);
            self.dialog == Dialog::Move
                && self.operation_generation == session.operation
                && target_current
                && self.move_pending.is_none()
                && self.move_undo_worker.is_none()
                && self.rename_pending.is_none()
                && self.grid_rotation_pending.is_none()
                && !self.delete_pending
                && (!self.busy || foreign_decode)
                && (!self.photo_in_flight || foreign_decode)
        })
    }
    fn start_move_picker(&mut self) {
        if self.move_picker_inflight || !self.move_session_current() {
            return;
        }
        let session = self.move_session.as_mut().unwrap();
        session.picker_pending = true;
        session.notice = None;
        let id = session.id;
        let initial = if normalized_target(&self.move_target).is_empty() {
            session.source.parent().map(Path::to_path_buf)
        } else {
            Some(PathBuf::from(normalized_target(&self.move_target)))
        };
        let owner = self.dialog_owner();
        let policy = self.policy.clone();
        let send = self.send.clone();
        let ctx = self.ctx.clone();
        self.move_picker_inflight = true;
        std::thread::spawn(move || {
            let result = crate::native_dialog::pick_folder(owner, initial)
                .map_err(|e| e.to_string())
                .and_then(|picked| {
                    picked
                        .map(|path| {
                            let path = path.canonicalize().map_err(|e| e.to_string())?;
                            if !path.is_dir() {
                                return Err(tr("the-folder-is-unavailable").to_owned());
                            }
                            let proof =
                                privacy::authorize_worker(&policy, &path).ok_or_else(|| {
                                    tr("the-folder-is-locked-or-unavailable").to_owned()
                                })?;
                            Ok((path, proof))
                        })
                        .transpose()
                });
            let _ = send.send(Event::MoveFolderPicked(id, result));
            ctx.request_repaint();
        });
    }
    pub(super) fn apply_move_picker_result(
        &mut self,
        id: u64,
        result: Result<Option<(PathBuf, privacy::Authorization)>, String>,
    ) {
        self.move_picker_inflight = false;
        let matches = self
            .move_session
            .as_ref()
            .is_some_and(|session| session.id == id);
        if !matches {
            return;
        }
        if let Some(session) = &mut self.move_session {
            session.picker_pending = false;
        }
        if !self.move_session_current() {
            return;
        }
        match result {
            Ok(Some((path, proof))) if privacy::accept_authorized(&self.policy, &proof, &path) => {
                self.move_target = display_path(&path)
            }
            Ok(Some(_)) => {
                if let Some(session) = &mut self.move_session {
                    session.notice = Some(tr("the-folder-is-locked-or-unavailable").into());
                }
            }
            Ok(None) => {}
            Err(error) => {
                if let Some(session) = &mut self.move_session {
                    session.notice = Some(error);
                }
            }
        }
    }
    pub(super) fn execute_move(&mut self) {
        self.execute_move_choice(None);
    }
    fn execute_move_choice(
        &mut self,
        choice: Option<(Option<String>, crate::crop::SourceIdentity)>,
    ) {
        if !self.move_session_current() || normalized_target(&self.move_target).is_empty() {
            return;
        }
        let source = self.move_session.as_ref().unwrap().source.clone();
        self.move_serial = self.move_serial.wrapping_add(1);
        let move_id = self.move_serial;
        self.move_session.as_mut().unwrap().id = move_id;
        let expected = self.move_session.as_ref().unwrap().identity.clone();
        if !self.allowed(&source) {
            if let Some(session) = &mut self.move_session {
                session.notice = Some(tr("the-photo-is-unavailable").into());
            }
            return;
        }
        let target = normalized_target(&self.move_target);
        let folder = self
            .config
            .favorite_folders
            .iter()
            .chain(self.config.move_folders.iter())
            .find(|path| display_path(path) == target)
            .cloned()
            .unwrap_or_else(|| PathBuf::from(target));
        let send = self.send.clone();
        let ctx = self.ctx.clone();
        let token = self.operation_generation;
        let policy = self.policy.clone();
        let photo_request = self.photo_request;
        let move_recovery_dir = self.settings_path.with_file_name("moves");
        let origin_session = self.collection_session;
        let origin_root = self
            .view
            .as_ref()
            .map(|view| view.root.clone())
            .filter(|root| !root.as_os_str().is_empty());
        let origin_context = self.ui_collection;
        let origin_mixed = self.collection_active;
        let mut roots = self.deletion_roots();
        if let Some(root) = &origin_root
            && !roots.contains(root)
        {
            roots.push(root.clone());
        }
        let direction = i64::from(self.navigation_direction);
        self.move_capture = if self.displayed_path.as_ref() == Some(&source) {
            self.texture
                .as_ref()
                .zip(self.photo.as_ref())
                .map(|(texture, photo)| {
                    (
                        token,
                        PreviousFrame {
                            texture: texture.clone(),
                            original: photo.original,
                            path: source.clone(),
                            fit: self.fit,
                            zoom: self.zoom,
                            pan: self.pan,
                        },
                    )
                })
        } else {
            None
        };
        self.move_pending = Some(move_id);
        self.busy = true;
        self.hide_move_panel();
        std::thread::spawn(move || {
            let destination = folder.join(source.file_name().unwrap_or_default());
            if choice.is_none()
                && destination.exists()
                && source.canonicalize().ok() != destination.canonicalize().ok()
            {
                let prepare = || -> Result<CollisionData, String> {
                    let source_proof = privacy::authorize_worker(&policy, &source)
                        .ok_or(tr("the-photo-is-unavailable"))?;
                    let target_proof = privacy::authorize_worker(&policy, &destination)
                        .ok_or(tr("the-destination-photo-is-unavailable"))?;
                    let target_identity =
                        crate::crop::source_identity(&destination).map_err(|e| e.to_string())?;
                    if crate::crop::source_identity(&source).map_err(|e| e.to_string())? != expected
                    {
                        return Err(tr("the-source-photo-has-changed").into());
                    }
                    let source_image = collision_image(&source, &policy)?;
                    let target_image = collision_image(&destination, &policy)?;
                    let suggested_name = crate::files::first_available_move_name(&source, &folder)
                        .map_err(|e| e.to_string())?;
                    if !privacy::accept_authorized(&policy, &source_proof, &source)
                        || !privacy::accept_authorized(&policy, &target_proof, &destination)
                        || crate::crop::source_identity(&source).ok().as_ref() != Some(&expected)
                        || crate::crop::source_identity(&destination).ok().as_ref()
                            != Some(&target_identity)
                    {
                        return Err(tr("the-photo-or-privacy-settings-have-changed").into());
                    }
                    Ok(CollisionData {
                        source: source_image,
                        target: target_image,
                        target_identity,
                        target_path: destination.clone(),
                        suggested_name,
                    })
                };
                let prepared = prepare();
                let identity = prepared
                    .as_ref()
                    .ok()
                    .map(|data| data.target_identity.clone());
                let _ = send.send(Event::MoveCollisionPrepared(move_id, prepared));
                ctx.request_repaint();
                if let Some(target_identity) = identity {
                    let originals = (|| -> Result<_, String> {
                        let source_proof = privacy::authorize_worker(&policy, &source)
                            .ok_or(tr("the-photo-is-unavailable"))?;
                        let target_proof = privacy::authorize_worker(&policy, &destination)
                            .ok_or(tr("the-destination-photo-is-unavailable"))?;
                        let byte_match = crate::files::compare_file_contents(&source, &destination);
                        let still_current = || {
                            privacy::accept_authorized(&policy, &source_proof, &source)
                                && privacy::accept_authorized(&policy, &target_proof, &destination)
                                && crate::crop::source_identity(&source).ok().as_ref()
                                    == Some(&expected)
                                && crate::crop::source_identity(&destination).ok().as_ref()
                                    == Some(&target_identity)
                        };
                        if !still_current() {
                            return Err(tr("the-photo-or-privacy-settings-have-changed").into());
                        }
                        if let Ok(identical) = byte_match {
                            let _ = send.send(Event::MoveCollisionByteMatch(move_id, identical));
                            ctx.request_repaint();
                        }
                        let identical = byte_match.is_ok_and(|identical| identical);
                        let (a, a_pixels) =
                            crate::media::comparison_original(&source, &policy, !identical)
                                .map_err(|e| e.to_string())?;
                        let (b, b_pixels) =
                            crate::media::comparison_original(&destination, &policy, !identical)
                                .map_err(|e| e.to_string())?;
                        if !still_current() {
                            return Err(tr("the-photo-or-privacy-settings-have-changed").into());
                        }
                        let pixels_match = a_pixels.zip(b_pixels).is_some_and(|(a, b)| a == b);
                        Ok((Arc::new(a), Arc::new(b), pixels_match))
                    })();
                    let _ = send.send(Event::MoveCollisionOriginals(move_id, originals));
                    ctx.request_repaint();
                }
                return;
            }
            let same_file = choice.is_none()
                && source
                    .canonicalize()
                    .ok()
                    .zip(destination.canonicalize().ok())
                    .is_some_and(|(a, b)| a == b);
            let mut replacement = None;
            let result = match choice {
                None if same_file => Ok((source.clone(), expected.clone())),
                None => crate::files::move_photo_checked(
                    &source,
                    &folder,
                    None,
                    &policy,
                    Some(&expected),
                ),
                Some((Some(name), _)) => crate::files::move_photo_checked(
                    &source,
                    &folder,
                    Some(&name),
                    &policy,
                    Some(&expected),
                ),
                Some((None, target)) => crate::files::move_photo_replace_with_undo(
                    &source,
                    &folder,
                    &policy,
                    &expected,
                    &target,
                    Some(&move_recovery_dir),
                )
                .map(|(destination, identity, backup)| {
                    replacement = Some(backup);
                    (destination, identity)
                }),
            }
            .map_err(|error| error.to_string());
            let undo = result
                .as_ref()
                .ok()
                .filter(|(destination, _)| destination != &source)
                .map(|(destination, identity)| {
                    Box::new(crate::files::MoveReceipt {
                        original: source.clone(),
                        destination: destination.clone(),
                        identity: identity.clone(),
                        replacement,
                    })
                });
            if result
                .as_ref()
                .is_ok_and(|(destination, _)| destination != &source)
            {
                let _ = send.send(Event::MoveDestinationUsed(folder));
            }
            let _ = send.send(Event::PhotoMovedAway {
                move_id,
                operation: token,
                photo_request,
                origin_session,
                origin_root,
                origin_context,
                origin_mixed,
                roots,
                direction,
                source,
                result: result.map(|(destination, _)| destination),
                undo,
            });
            ctx.request_repaint();
        });
    }
    pub(super) fn apply_move_collision(&mut self, id: u64, result: Result<CollisionData, String>) {
        if self.move_pending != Some(id) || !self.move_session.as_ref().is_some_and(|s| s.id == id)
        {
            return;
        }
        self.move_pending = None;
        self.busy = false;
        self.dialog = Dialog::Move;
        if !self.move_session_current() {
            self.move_session = None;
            self.dialog = Dialog::None;
            return;
        }
        let result = result.and_then(|data| {
            let source = &self.move_session.as_ref().unwrap().source;
            if self.allowed(source) && self.allowed(&data.target_path) {
                Ok(data)
            } else {
                Err(tr("the-photo-is-unavailable").to_owned())
            }
        });
        let session = self.move_session.as_mut().unwrap();
        match result {
            Ok(mut data) => {
                let source_texture = data.source.pixels.take().map(|pixels| {
                    self.ctx.load_texture(
                        "move-collision-source",
                        pixels,
                        egui::TextureOptions::LINEAR,
                    )
                });
                let target_texture = data.target.pixels.take().map(|pixels| {
                    self.ctx.load_texture(
                        "move-collision-target",
                        pixels,
                        egui::TextureOptions::LINEAR,
                    )
                });
                session.collision = Some(Collision {
                    name: data.suggested_name.clone(),
                    data,
                    source_texture,
                    target_texture,
                    rename: false,
                    focus: false,
                    originals_status: tr("loading-original-images").into(),
                    match_status: None,
                    zoom: 1.0,
                    pan: egui::Vec2::ZERO,
                    one_to_one: false,
                    originals_full_ready: false,
                });
            }
            Err(error) => session.notice = Some(error),
        }
    }
    fn move_collision_visible(&self, id: u64) -> bool {
        self.move_session
            .as_ref()
            .and_then(|s| {
                s.collision.as_ref().map(|c| {
                    s.id == id && self.allowed(&s.source) && self.allowed(&c.data.target_path)
                })
            })
            .unwrap_or(false)
    }

    pub(super) fn apply_move_collision_byte_match(&mut self, id: u64, identical: bool) {
        if self.move_collision_visible(id) {
            let collision = self
                .move_session
                .as_mut()
                .unwrap()
                .collision
                .as_mut()
                .unwrap();
            collision.match_status = Some(if identical {
                CollisionMatch::Files
            } else {
                CollisionMatch::DifferentFiles
            });
        }
    }

    pub(super) fn apply_move_collision_originals(
        &mut self,
        id: u64,
        result: Result<CollisionOriginals, String>,
    ) {
        if !self.move_collision_visible(id) {
            return;
        }
        let session = self.move_session.as_mut().unwrap();
        let collision = session.collision.as_mut().unwrap();
        match result {
            Ok((source, target, pixels_match))
                if source.source_identity == session.identity
                    && target.source_identity == collision.data.target_identity =>
            {
                if pixels_match {
                    collision.match_status = Some(CollisionMatch::Pixels);
                }
                let reduced = source.pixels.size != source.original.map(|n| n as usize)
                    || target.pixels.size != target.original.map(|n| n as usize);
                collision.source_texture = Some(self.ctx.load_texture(
                    "move-collision-source-original",
                    egui::ImageData::Color(source.pixels.clone()),
                    egui::TextureOptions::LINEAR,
                ));
                collision.target_texture = Some(self.ctx.load_texture(
                    "move-collision-target-original",
                    egui::ImageData::Color(target.pixels.clone()),
                    egui::TextureOptions::LINEAR,
                ));
                collision.originals_full_ready = !reduced;
                collision.originals_status = if reduced {
                    tr("the-original-exceeds-the-texture-size-limit-the")
                } else {
                    tr("original-images-loaded")
                }
                .into();
            }
            Ok(_) => collision.originals_status = tr("the-photo-changed-while-loading").into(),
            Err(error) => {
                collision.originals_status = trf(
                    "could-not-load-the-original-images",
                    &[("error", (error).to_string())],
                )
            }
        }
    }
    pub(super) fn collision_zoom_keys(&mut self, ctx: &egui::Context) -> bool {
        let Some(collision) = self
            .move_session
            .as_mut()
            .and_then(|s| s.collision.as_mut())
        else {
            return false;
        };
        if collision.rename {
            return false;
        }
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Plus)) {
            collision.zoom = (collision.zoom * 1.25).min(32.0);
            return true;
        }
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Minus)) {
            collision.zoom = (collision.zoom / 1.25).max(0.05);
            return true;
        }
        false
    }
    pub(super) fn cancel_move_collision(&mut self) -> bool {
        let Some(session) = self.move_session.as_mut() else {
            return false;
        };
        let Some(collision) = session.collision.as_mut() else {
            return false;
        };
        if collision.rename {
            collision.rename = false;
            session.notice = None;
        } else {
            session.collision = None;
        }
        true
    }
    fn collision_panel(&mut self, ctx: &egui::Context) {
        let allowed = self
            .move_session
            .as_ref()
            .and_then(|s| {
                s.collision
                    .as_ref()
                    .map(|c| self.allowed(&s.source) && self.allowed(&c.data.target_path))
            })
            .unwrap_or(false);
        if !allowed {
            self.move_session = None;
            self.dialog = Dialog::None;
            return;
        }
        let bounds = ctx.content_rect();
        let metadata = Some(super::panels::stable_panel_metadata_anchor(
            ctx,
            bounds,
            self.config.fullscreen,
            true,
            super::panels::current_panel_anchor(ctx, "settings-metadata-rect"),
        ));
        let strip = super::panels::current_panel_anchor(ctx, "settings-filmstrip-rect");
        // The action toolbar sits immediately above the filmstrip and must remain visible too.
        let strip = if self.bottom_controls_visible() {
            let toolbar_height = 52.0 * (crate::theme::font_size(ctx, 14.0) / 14.0).max(1.0);
            Some(strip.map_or_else(
                || {
                    egui::Rect::from_min_max(
                        egui::pos2(bounds.left(), bounds.bottom() - toolbar_height),
                        bounds.max,
                    )
                },
                |mut rect| {
                    rect.min.y -= toolbar_height;
                    rect
                },
            ))
        } else {
            strip
        };
        let comfort = 260.0 * (crate::theme::font_size(ctx, 14.0) / 14.0).max(1.0);
        let (top, bottom) = super::panels::panel_vertical_band(
            bounds,
            true,
            self.config.fullscreen,
            metadata,
            strip,
            comfort,
            self.window_header_height(ctx),
        );
        let is_rename = self
            .move_session
            .as_ref()
            .and_then(|s| s.collision.as_ref())
            .is_some_and(|c| c.rename);
        let width =
            (if is_rename { 540.0_f32 } else { 1400.0_f32 }).min((bounds.width() - 32.0).max(1.0));
        let available_height = (bottom - top - 16.0).max(1.0);
        let height = if is_rename {
            (190.0 * (crate::theme::font_size(ctx, 14.0) / 14.0).max(1.0)).min(available_height)
        } else {
            available_height
        };
        let mut action = 0;
        let session = self.move_session.as_mut().unwrap();
        let collision = session.collision.as_mut().unwrap();
        let id = egui::Id::unique("move-collision-panel");
        let modal = egui::Modal::new(id)
            .area(crate::widgets::floating_area(
                ctx,
                id,
                egui::Rect::from_center_size(
                    egui::pos2(bounds.center().x, (top + bottom) * 0.5),
                    egui::vec2(width, height),
                ),
            ))
            .frame(crate::widgets::dialog_frame(ctx))
            .backdrop_color(egui::Color32::TRANSPARENT)
            .show(ctx, |ui| {
                ui.set_width((width - 40.0).max(1.0));
                ui.set_max_height((height - 40.0).max(1.0));
                ui.set_min_height((height - 40.0).max(1.0));
                let title = if collision.rename {
                    tr("rename-the-photo-being-moved")
                } else {
                    let full = collision.comparison_title();
                    let width = ui.available_width() - 32.0 - ui.spacing().item_spacing.x;
                    if let Some(status) = collision.match_status
                        && ui
                            .painter()
                            .layout_no_wrap(
                                full.to_owned(),
                                egui::TextStyle::Heading.resolve(ui.style()),
                                ui.visuals().text_color(),
                            )
                            .size()
                            .x
                            > width
                    {
                        status.short_title()
                    } else {
                        full
                    }
                };
                if crate::widgets::dialog_header(ui, id, title).clicked() {
                    action = 1;
                }
                ui.separator();
                let footer_height = ui.text_style_height(&egui::TextStyle::Button)
                    + ui.spacing().button_padding.y * 2.0
                    + 52.0;
                let body_height = (ui.available_height() - footer_height).max(1.0);
                egui::ScrollArea::vertical()
                    .id_salt("collision-body")
                    .max_height(body_height)
                    .min_scrolled_height(body_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if collision.rename {
                            ui.label(tr("new-photo-name"));
                            let input = ui.add(crate::widgets::text_input(
                                egui::TextEdit::singleline(&mut collision.name)
                                    .id(egui::Id::unique("move-collision-name"))
                                    .desired_width(f32::INFINITY),
                            ));
                            crate::keyboard_navigation::register(
                                ui.ctx(),
                                crate::keyboard_navigation::MOVE,
                                1,
                                false,
                                &input,
                            );
                            if collision.focus {
                                input.request_focus();
                                collision.focus = false;
                            }
                            #[cfg(test)]
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(
                                    egui::Id::unique("test-move-collision-name"),
                                    input.rect,
                                )
                            });
                            if input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                action = 3;
                            }
                        } else {
                            ui.horizontal(|ui| {
                                let compact = width < 420.0;
                                let small = |text| {
                                    let text = egui::RichText::new(text);
                                    if compact { text.size(14.0) } else { text }
                                };
                                if ui.small_button(small("−")).clicked() {
                                    collision.zoom = (collision.zoom / 1.25).max(0.05);
                                }
                                if ui.small_button(small("+")).clicked() {
                                    collision.zoom = (collision.zoom * 1.25).min(32.0);
                                }
                                if ui
                                    .small_button(small(if compact { "Fit" } else { tr("fit") }))
                                    .clicked()
                                {
                                    collision.zoom = 1.0;
                                    collision.pan = egui::Vec2::ZERO;
                                    collision.one_to_one = false;
                                }
                                if ui
                                    .add_enabled(
                                        collision.originals_full_ready,
                                        egui::Button::new(small("1:1")).small(),
                                    )
                                    .on_hover_text(tr("one-image-pixel-per-screen-pixel"))
                                    .clicked()
                                {
                                    collision.zoom = 1.0;
                                    collision.pan = egui::Vec2::ZERO;
                                    collision.one_to_one = true;
                                }
                                ui.label(small(&format!("{:.0} %", collision.zoom * 100.0)));
                            });
                            ui.add(egui::Label::new(&collision.originals_status).truncate());
                            let body = ui.text_style_height(&egui::TextStyle::Body);
                            let heading = ui.text_style_height(&egui::TextStyle::Heading);
                            let preview_height = (height
                                - heading
                                - body * 5.0
                                - if width < 500.0 { 168.0 } else { 95.0 })
                            .max(20.0);
                            let mut zoom_delta = 0.0;
                            let mut drag_delta = egui::Vec2::ZERO;
                            ui.columns(2, |columns| {
                                let (left, right) = columns.split_at_mut(1);
                                for (ui, title, image, texture) in [
                                    (
                                        &mut left[0],
                                        tr("photo-being-moved"),
                                        &collision.data.source,
                                        &collision.source_texture,
                                    ),
                                    (
                                        &mut right[0],
                                        tr("in-the-destination-folder"),
                                        &collision.data.target,
                                        &collision.target_texture,
                                    ),
                                ] {
                                    ui.add(
                                        egui::Label::new(egui::RichText::new(title).strong())
                                            .truncate(),
                                    );
                                    let available =
                                        egui::vec2(ui.available_width().max(1.0), preview_height);
                                    let (rect, response) =
                                        ui.allocate_exact_size(available, egui::Sense::drag());
                                    #[cfg(test)]
                                    ui.ctx().data_mut(|d| {
                                        d.insert_temp(
                                            egui::Id::unique(if title == tr("photo-being-moved") {
                                                "test-move-collision-source-image"
                                            } else {
                                                "test-move-collision-target-image"
                                            }),
                                            rect,
                                        )
                                    });
                                    if response.hovered() {
                                        zoom_delta = ui.input(|input| input.smooth_scroll_delta.y);
                                    }
                                    if response.dragged() {
                                        drag_delta = response.drag_delta() / rect.size();
                                    }
                                    if let Some(texture) = texture {
                                        let size = texture.size_vec2();
                                        let fit =
                                            (rect.width() / size.x).min(rect.height() / size.y);
                                        let scale = if collision.one_to_one {
                                            collision.zoom / ctx.pixels_per_point()
                                        } else {
                                            fit * collision.zoom
                                        };
                                        let image_rect = egui::Rect::from_center_size(
                                            rect.center() + collision.pan * rect.size(),
                                            size * scale,
                                        );
                                        ui.painter().with_clip_rect(rect).image(
                                            texture.id(),
                                            image_rect,
                                            egui::Rect::from_min_max(
                                                egui::Pos2::ZERO,
                                                egui::pos2(1.0, 1.0),
                                            ),
                                            egui::Color32::WHITE,
                                        );
                                    } else {
                                        ui.painter().text(
                                            rect.center(),
                                            egui::Align2::CENTER_CENTER,
                                            tr("preview-unavailable"),
                                            egui::TextStyle::Body.resolve(ui.style()),
                                            ui.visuals().weak_text_color(),
                                        );
                                    }
                                    let resolution = image.dimensions.map_or_else(
                                        || tr("dimensions-unknown").to_owned(),
                                        |(w, h)| {
                                            trf(
                                                "dimensions-2",
                                                &[("w", (w).to_string()), ("h", (h).to_string())],
                                            )
                                        },
                                    );
                                    ui.add(egui::Label::new(&resolution).truncate())
                                        .on_hover_text(&resolution);
                                    let modified =
                                        trf("modified-2", &[("a", (image.modified).to_string())]);
                                    ui.add(egui::Label::new(&modified).truncate())
                                        .on_hover_text(&modified);
                                }
                            });
                            if zoom_delta != 0.0 {
                                collision.zoom =
                                    (collision.zoom * (zoom_delta * 0.002).exp()).clamp(0.05, 32.0);
                            }
                            collision.pan = (collision.pan + drag_delta)
                                .clamp(egui::vec2(-1.0, -1.0), egui::vec2(1.0, 1.0));
                        }
                        if let Some(notice) = &session.notice {
                            ui.colored_label(ui.visuals().error_fg_color, notice);
                        }
                    });
                crate::widgets::dialog_footer(ui, |ui| {
                    let button_font = if width < 420.0 { Some(16.0) } else { None };
                    let label = |text| {
                        let text = egui::RichText::new(text);
                        if let Some(size) = button_font {
                            text.size(size)
                        } else {
                            text
                        }
                    };
                    let cancel = ui.add(egui::Button::new(label(tr("cancel"))));
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(egui::Id::unique("test-move-collision-cancel"), cancel.rect)
                    });
                    crate::keyboard_navigation::register(
                        ui.ctx(),
                        crate::keyboard_navigation::MOVE,
                        3,
                        false,
                        &cancel,
                    );
                    if cancel.clicked() {
                        action = 1;
                    }
                    if collision.rename {
                        let rename = ui.add(egui::Button::new(label(tr("rename"))));
                        crate::keyboard_navigation::register(
                            ui.ctx(),
                            crate::keyboard_navigation::MOVE,
                            3,
                            false,
                            &rename,
                        );
                        if rename.clicked() {
                            action = 3;
                        }
                    } else {
                        let rename = ui.add(egui::Button::new(label(tr("rename"))));
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(
                                egui::Id::unique("test-move-collision-rename"),
                                rename.rect,
                            )
                        });
                        crate::keyboard_navigation::register(
                            ui.ctx(),
                            crate::keyboard_navigation::MOVE,
                            3,
                            false,
                            &rename,
                        );
                        if rename.clicked() {
                            action = 2;
                        }
                        let overwrite = ui.add(egui::Button::new(label(tr("overwrite"))));
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(
                                egui::Id::unique("test-move-collision-overwrite"),
                                overwrite.rect,
                            )
                        });
                        crate::keyboard_navigation::register(
                            ui.ctx(),
                            crate::keyboard_navigation::MOVE,
                            3,
                            false,
                            &overwrite,
                        );
                        if overwrite.clicked() {
                            action = 4;
                        }
                    }
                });
            });
        #[cfg(test)]
        ctx.data_mut(|d| {
            d.insert_temp(
                egui::Id::unique("test-move-collision-panel"),
                modal.response.rect,
            )
        });
        #[cfg(not(test))]
        let _ = modal;
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            action = 1;
        }
        match action {
            1 => {
                if collision.rename {
                    collision.rename = false;
                    session.notice = None;
                } else {
                    session.collision = None;
                }
            }
            2 => {
                collision.rename = true;
                collision.focus = true;
                session.notice = None;
            }
            3 => match crate::files::renamed_path(&session.source, &collision.name) {
                Ok(_) => {
                    let name = collision.name.clone();
                    let target = collision.data.target_identity.clone();
                    self.execute_move_choice(Some((Some(name), target)));
                }
                Err(error) => session.notice = Some(error.to_string()),
            },
            4 => {
                let target = collision.data.target_identity.clone();
                self.execute_move_choice(Some((None, target)));
            }
            _ => {}
        }
    }
    pub(super) fn move_panel(&mut self, ctx: &egui::Context) {
        if self
            .move_session
            .as_ref()
            .is_some_and(|s| s.collision.is_some())
        {
            self.collision_panel(ctx);
            return;
        }
        let bounds = ctx.content_rect();
        let width = 540.0_f32.min((bounds.width() - 24.0).max(1.0));
        let mut close = false;
        let mut pick = false;
        let mut submit = false;
        let mut text_focused = false;
        let mut remove_recent = None;
        let mut visible_candidates = Vec::new();
        let navigation_focus = self.route_move_arrows(ctx);
        let panel_id = egui::Id::unique("move-panel");
        egui::Modal::new(panel_id)
            .area(crate::widgets::centered_floating_area(
                ctx,
                panel_id,
                egui::vec2(width, 380.0),
            ))
            .frame(egui::Frame::NONE)
            .backdrop_color(egui::Color32::TRANSPARENT)
            .show(ctx, |ui| {
                // A modal must remain readable above the photograph and filmstrip.
                let panel = crate::widgets::dialog_frame(ctx).show(ui, |ui| {
                    ui.set_width((width - 40.0).max(1.0));
                    let header_height = ui.text_style_height(&egui::TextStyle::Heading).max(32.0);
                    close = crate::widgets::dialog_header(ui, panel_id, tr("move-photo")).clicked();
                    ui.separator();
                    let valid = self.move_session_current();
                    let picker_available = valid
                        && !self.move_picker_inflight
                        && self
                            .move_session
                            .as_ref()
                            .is_none_or(|session| !session.picker_pending);
                    let row_height =
                        (egui::TextStyle::Button.resolve(ui.style()).size + 10.0).max(32.0);
                    let favorite_count = self
                        .config
                        .favorite_folders
                        .iter()
                        .filter(|path| self.allowed(path))
                        .count();
                    let recent_count = self
                        .config
                        .move_folders
                        .iter()
                        .filter(|path| self.allowed(path))
                        .count();
                    let max_count = favorite_count.max(recent_count);
                    let fixed_minimum = header_height
                        + row_height
                        + 68.0
                        + ui.text_style_height(&egui::TextStyle::Body)
                        + row_height * 2.0
                        + ui.spacing().item_spacing.y * 6.0
                        + 32.0;
                    let panel_budget = (bounds.height() * 0.75)
                        .max(fixed_minimum)
                        .min((bounds.height() - 16.0).max(1.0));
                    let list_height = ((max_count as f32
                        * (row_height + ui.spacing().item_spacing.y))
                        .max(160.0))
                    .min((panel_budget - header_height - row_height * 3.0 - 100.0).max(32.0));
                    let margin = ui.spacing().window_margin.sum().y;
                    let spacing = ui.spacing().item_spacing.y;
                    let chrome = margin
                        + header_height
                        + row_height
                        + 2.0 * crate::ui_design::group_gap(ui)
                        + 7.0 * spacing
                        + 2.0;
                    let body_cap = (panel_budget - chrome).max(24.0);
                    let compact_body = body_cap < 4.0 * row_height;
                    let body_height = (list_height + row_height * 3.0 + 80.0).min(body_cap);
                    egui::ScrollArea::vertical()
                        .id_salt("move-panel-body")
                        .max_height(body_height)
                        .min_scrolled_height(body_height)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if !compact_body {
                                ui.label(tr("destination-folder"));
                            }
                            ui.horizontal(|ui| {
                                let text_width =
                                    (ui.available_width() - 40.0 - ui.spacing().item_spacing.x)
                                        .max(1.0);
                                let response = ui.add_sized(
                                    [text_width, row_height],
                                    crate::widgets::text_input(
                                        egui::TextEdit::singleline(&mut self.move_target)
                                            .id(egui::Id::unique("move-target-input"))
                                            .hint_text(tr("folder-path")),
                                    ),
                                );
                                crate::keyboard_navigation::register(
                                    ui.ctx(),
                                    crate::keyboard_navigation::MOVE,
                                    1,
                                    false,
                                    &response,
                                );
                                text_focused = response.has_focus();
                                let button = folder_picker_button(ui, picker_available);
                                #[cfg(test)]
                                ui.ctx().data_mut(|d| {
                                    d.insert_temp(
                                        egui::Id::unique("test-move-picker-row"),
                                        (response.rect, button.rect),
                                    );
                                });
                                pick = button.clicked();
                            });
                            if let Some(notice) = self
                                .move_session
                                .as_ref()
                                .and_then(|session| session.notice.as_ref())
                            {
                                ui.colored_label(ui.visuals().error_fg_color, notice);
                            }
                            if !compact_body {
                                ui.add_space(6.0);
                            }
                            let favorites = self
                                .move_session
                                .as_ref()
                                .is_some_and(|session| session.show_favorites);
                            #[cfg(test)]
                            ui.ctx().data_mut(|data| {
                                data.insert_temp(
                                    egui::Id::unique("test-move-body-clip"),
                                    ui.clip_rect(),
                                )
                            });
                            let tabs_left = ui.cursor().left();
                            let tabs_width = ui.available_width();
                            let tabs = ui.horizontal(|ui| {
                                let recent = move_tab(ui, !favorites, tr("recent"));
                                if let Some(session) = &mut self.move_session
                                    && session.focus_recent
                                    && !ui.is_sizing_pass()
                                {
                                    recent.request_focus();
                                    session.focus_recent = false;
                                }
                                if recent.clicked()
                                    && let Some(session) = &mut self.move_session
                                {
                                    session.show_favorites = false;
                                }
                                if move_tab(ui, favorites, tr("favorites")).clicked()
                                    && let Some(session) = &mut self.move_session
                                {
                                    session.show_favorites = true;
                                }
                            });
                            #[cfg(test)]
                            ui.ctx().data_mut(|data| {
                                data.insert_temp(
                                    egui::Id::unique("test-move-tabs-rect"),
                                    tabs.response.rect,
                                )
                            });
                            ui.painter().line_segment(
                                [
                                    egui::pos2(tabs_left, tabs.response.rect.bottom()),
                                    egui::pos2(tabs_left + tabs_width, tabs.response.rect.bottom()),
                                ],
                                egui::Stroke::new(2.0, crate::theme::accent(ui.ctx())),
                            );
                            let favorites = self
                                .move_session
                                .as_ref()
                                .is_some_and(|session| session.show_favorites);
                            let candidates = if favorites {
                                &self.config.favorite_folders
                            } else {
                                &self.config.move_folders
                            };
                            visible_candidates = candidates
                                .iter()
                                .filter(|path| self.allowed(path))
                                .cloned()
                                .collect();
                            egui::ScrollArea::vertical()
                                .id_salt(if favorites {
                                    "move-favorites"
                                } else {
                                    "move-recent"
                                })
                                .max_height(list_height)
                                .min_scrolled_height(list_height)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.set_min_height(list_height);
                                    if visible_candidates.is_empty() {
                                        ui.label(if favorites {
                                            tr("no-available-favorite-folders")
                                        } else {
                                            tr("no-available-recent-folders")
                                        });
                                    }
                                    for (index, path) in visible_candidates.iter().enumerate() {
                                        ui.horizontal(|ui| {
                                            let text = display_path(path);
                                            let row_width = (ui.available_width()
                                                - if favorites {
                                                    0.0
                                                } else {
                                                    36.0 + ui.spacing().item_spacing.x
                                                })
                                            .max(1.0);
                                            let destination = destination_button(
                                                ui,
                                                &text,
                                                true,
                                                false,
                                                row_width,
                                                DestinationIcon::Numbered(
                                                    (index < 9).then_some(index + 1),
                                                ),
                                                true,
                                            );
                                            let destination = if index < 9 {
                                                destination.on_hover_text(trf(
                                                    "press-to-move-immediately",
                                                    &[
                                                        ("a", (text).to_string()),
                                                        ("b", (index + 1).to_string()),
                                                    ],
                                                ))
                                            } else {
                                                destination
                                            };
                                            if navigation_focus == Some(destination.id) {
                                                destination.scroll_to_me(None);
                                            }
                                            #[cfg(test)]
                                            ui.ctx().data_mut(|data| {
                                                data.insert_temp(
                                                    egui::Id::unique((
                                                        "test-move-destination",
                                                        path,
                                                    )),
                                                    destination.rect,
                                                )
                                            });
                                            if destination.clicked() {
                                                self.move_target = text;
                                                submit = true;
                                            }
                                            if !favorites {
                                                let remove = recent_remove(ui);
                                                #[cfg(test)]
                                                ui.ctx().data_mut(|data| {
                                                    data.insert_temp(
                                                        egui::Id::unique((
                                                            "test-remove-recent",
                                                            path,
                                                        )),
                                                        remove.rect,
                                                    )
                                                });
                                                if remove.clicked() {
                                                    remove_recent = Some(path.clone());
                                                }
                                            }
                                        });
                                    }
                                });
                        });
                    crate::widgets::dialog_footer(ui, |ui| {
                        let cancel = ui.button(tr("cancel"));
                        crate::keyboard_navigation::register(
                            ui.ctx(),
                            crate::keyboard_navigation::MOVE,
                            5,
                            false,
                            &cancel,
                        );
                        if cancel.clicked() {
                            close = true;
                        }
                        ui.add_space(12.0 - ui.spacing().item_spacing.x);
                        let button_width =
                            destination_button_width(ui, tr("move")).min(ui.available_width());
                        let response = destination_button(
                            ui,
                            tr("move"),
                            valid && !normalized_target(&self.move_target).is_empty(),
                            true,
                            button_width,
                            DestinationIcon::Move,
                            false,
                        );
                        #[cfg(test)]
                        ui.ctx().data_mut(|data| {
                            data.insert_temp(egui::Id::unique("test-move-confirm"), response.rect)
                        });
                        submit |= response.clicked();
                    });
                });
                #[cfg(test)]
                ctx.data_mut(|data| {
                    data.insert_temp(
                        egui::Id::unique("test-move-panel-rect"),
                        panel.response.rect,
                    )
                });
                #[cfg(not(test))]
                let _ = panel;
            });
        if let Some(path) = remove_recent {
            self.config.move_folders.retain(|recent| recent != &path);
            self.save();
        }
        if !self.move_picker_inflight && !egui::Popup::is_any_open(ctx) {
            let switch = ctx.input_mut(|input| {
                input.consume_key(egui::Modifiers::CTRL, egui::Key::Tab)
                    || input.consume_key(
                        egui::Modifiers {
                            ctrl: true,
                            shift: true,
                            ..Default::default()
                        },
                        egui::Key::Tab,
                    )
            });
            if switch && let Some(session) = &mut self.move_session {
                session.show_favorites = !session.show_favorites;
            }
            if !text_focused && !switch {
                let category = ctx.input_mut(|input| {
                    let position = input
                        .events
                        .iter()
                        .position(|event| category_key(event, false).is_some())?;
                    let category = category_key(&input.events[position], false);
                    input.events.remove(position);
                    category
                });
                if let Some(favorites) = category
                    && let Some(session) = &mut self.move_session
                {
                    session.show_favorites = favorites;
                }
                let index = ctx.input_mut(|input| {
                    let position = input
                        .events
                        .iter()
                        .position(|event| quick_move_index(event, false).is_some())?;
                    let index = quick_move_index(&input.events[position], false);
                    input.events.remove(position);
                    index
                });
                if let Some(index) = index
                    && let Some(path) = visible_candidates.get(index)
                {
                    self.move_target = display_path(path);
                    submit = true;
                }
            }
        }
        if close {
            self.close_move_panel();
        } else if pick {
            self.start_move_picker();
        } else if submit {
            self.execute_move();
        }
    }

    fn route_move_arrows(&mut self, ctx: &egui::Context) -> Option<egui::Id> {
        use crate::keyboard_navigation::{MOVE, pane_ids};
        let session = self.move_session.as_mut()?;
        if egui::Popup::is_any_open(ctx) || session.picker_pending || self.move_picker_inflight {
            return None;
        }
        let tabs = pane_ids(ctx, MOVE, 2);
        let rows = pane_ids(ctx, MOVE, 3);
        let focused = ctx.memory(|memory| memory.focused())?;
        let take = |key| ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, key));
        let target = if tabs.contains(&focused) {
            if take(egui::Key::ArrowLeft) {
                session.show_favorites = false;
                tabs.first()
            } else if take(egui::Key::ArrowRight) {
                session.show_favorites = true;
                tabs.get(1)
            } else if take(egui::Key::ArrowDown) {
                rows.first()
            } else {
                None
            }
        } else if let Some(index) = rows.iter().position(|id| *id == focused) {
            if take(egui::Key::ArrowUp) {
                index
                    .checked_sub(1)
                    .and_then(|previous| rows.get(previous))
                    .or_else(|| tabs.get(usize::from(session.show_favorites)))
            } else if take(egui::Key::ArrowDown) {
                rows.get(index + 1)
            } else {
                None
            }
        } else {
            None
        }
        .copied()?;
        crate::keyboard_navigation::focus(ctx, target);
        Some(target)
    }
}

#[cfg(test)]
mod tests {
    use super::{category_key, normalized_target, quick_move_index};
    use eframe::egui;
    #[test]
    fn category_shortcuts_do_not_consume_text_input() {
        for (key, favorites) in [(egui::Key::R, false), (egui::Key::F, true)] {
            let event = egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            assert_eq!(category_key(&event, false), Some(favorites));
            assert_eq!(category_key(&event, true), None);
        }
    }
    #[test]
    fn digits_only_trigger_outside_text_without_modifiers_or_repeat() {
        let event = egui::Event::Key {
            key: egui::Key::Num1,
            physical_key: Some(egui::Key::Num1),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        assert_eq!(quick_move_index(&event, false), Some(0));
        assert_eq!(quick_move_index(&event, true), None);
        let event = egui::Event::Key {
            key: egui::Key::A,
            physical_key: Some(egui::Key::Num9),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        assert_eq!(quick_move_index(&event, false), Some(8));
        let event = egui::Event::Key {
            key: egui::Key::Num1,
            physical_key: None,
            pressed: true,
            repeat: true,
            modifiers: egui::Modifiers::NONE,
        };
        assert_eq!(quick_move_index(&event, false), None);
    }
    #[test]
    fn copy_as_path_removes_only_outer_quote_pair() {
        assert_eq!(normalized_target("  \"C:\\My Folder\"  "), "C:\\My Folder");
        assert_eq!(normalized_target("\"  inner  \""), "  inner  ");
        assert_eq!(normalized_target("\"unclosed"), "\"unclosed");
        assert_eq!(normalized_target("\"\""), "");
    }
}
