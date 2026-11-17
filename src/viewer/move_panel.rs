use super::*;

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
fn destination_button(
    ui: &mut egui::Ui,
    label: &str,
    enabled: bool,
    primary: bool,
    width: f32,
    moving: bool,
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
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let center = egui::pos2(response.rect.left() + 16.0, response.rect.center().y);
    let stroke = egui::Stroke::new(
        1.5,
        if enabled {
            color
        } else {
            ui.visuals().weak_text_color()
        },
    );
    if moving {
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
        response.rect.min + egui::vec2(32.0, 0.0),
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

impl Viewer {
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
        let hwnd = self.hwnd;
        let policy = self.policy.clone();
        let send = self.send.clone();
        let ctx = self.ctx.clone();
        self.move_picker_inflight = true;
        std::thread::spawn(move || {
            let result = crate::native_dialog::pick_folder(hwnd, initial)
                .map_err(|e| e.to_string())
                .and_then(|picked| {
                    picked
                        .map(|path| {
                            let path = path.canonicalize().map_err(|e| e.to_string())?;
                            if !path.is_dir() {
                                return Err("Složka není dostupná".to_owned());
                            }
                            let proof = privacy::authorize_worker(&policy, &path)
                                .ok_or_else(|| "Složka je zamčená nebo nedostupná".to_owned())?;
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
                    session.notice = Some("Složka je zamčená nebo nedostupná".into());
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
        if !self.move_session_current() || normalized_target(&self.move_target).is_empty() {
            return;
        }
        let source = self.move_session.as_ref().unwrap().source.clone();
        let move_id = self.move_session.as_ref().unwrap().id;
        let expected = self.move_session.as_ref().unwrap().identity.clone();
        if !self.allowed(&source) {
            if let Some(session) = &mut self.move_session {
                session.notice = Some("Fotografie není dostupná".into());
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
        self.dialog = Dialog::None;
        self.move_session = None;
        std::thread::spawn(move || {
            let result =
                crate::files::move_photo_authorized_expected(&source, &folder, &policy, &expected)
                    .map_err(|error| error.to_string());
            if result
                .as_ref()
                .is_ok_and(|destination| destination != &source)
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
                result,
            });
            ctx.request_repaint();
        });
    }
    pub(super) fn move_panel(&mut self, ctx: &egui::Context) {
        let bounds = ctx.content_rect();
        let width = 540.0_f32.min((bounds.width() - 24.0).max(1.0));
        let mut close = false;
        let mut pick = false;
        let mut submit = false;
        egui::Modal::new(egui::Id::unique("move-panel"))
            .frame(egui::Frame::NONE)
            .backdrop_color(egui::Color32::TRANSPARENT)
            .show(ctx, |ui| {
                // A modal must remain readable above the photograph and filmstrip.
                let fill = crate::theme::surface(ctx);
                egui::Frame::new()
                    .fill(fill)
                    .stroke(egui::Stroke::new(
                        1.0,
                        ui.visuals().widgets.noninteractive.bg_stroke.color,
                    ))
                    .corner_radius(12)
                    .inner_margin(14)
                    .show(ui, |ui| {
                        ui.set_width((width - 28.0).max(1.0));
                        let header_height =
                            ui.text_style_height(&egui::TextStyle::Heading).max(32.0);
                        ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), header_height),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                let title_width = (ui.available_width() - 40.0).max(1.0);
                                ui.add_sized(
                                    [title_width, header_height],
                                    egui::Label::new(
                                        egui::RichText::new("Přesunout fotografii").heading(),
                                    )
                                    .truncate(),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        close = crate::folder_tree::FolderTree::close_button(ui)
                                            .clicked();
                                    },
                                );
                            },
                        );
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
                        let body_height =
                            (bounds.height() - header_height - row_height - 68.0).max(40.0);
                        egui::ScrollArea::vertical()
                            .id_salt("move-panel-body")
                            .max_height(body_height)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.label("Cílová složka");
                                let icon_only = ui.available_width() < 380.0;
                                let button_width = if icon_only {
                                    40.0
                                } else {
                                    destination_button_width(ui, "Vybrat…")
                                };
                                if ui.available_width()
                                    >= button_width + 120.0 + ui.spacing().item_spacing.x
                                {
                                    ui.horizontal(|ui| {
                                        let text_width = (ui.available_width()
                                            - button_width
                                            - ui.spacing().item_spacing.x)
                                            .max(1.0);
                                        ui.add_sized(
                                            [text_width, row_height],
                                            egui::TextEdit::singleline(&mut self.move_target)
                                                .hint_text("Cesta ke složce"),
                                        );
                                        let button = destination_button(
                                            ui,
                                            if icon_only { "" } else { "Vybrat…" },
                                            picker_available,
                                            false,
                                            button_width,
                                            false,
                                            false,
                                        );
                                        if icon_only {
                                            button.widget_info(|| {
                                                egui::WidgetInfo::labeled(
                                                    egui::Role::Button,
                                                    picker_available,
                                                    "Vybrat složku",
                                                )
                                            });
                                            pick = button.on_hover_text("Vybrat složku").clicked();
                                        } else {
                                            pick = button.clicked();
                                        }
                                    });
                                } else {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.move_target)
                                            .desired_width(f32::INFINITY)
                                            .hint_text("Cesta ke složce"),
                                    );
                                    let available = ui.available_width();
                                    pick = destination_button(
                                        ui,
                                        "Vybrat…",
                                        picker_available,
                                        false,
                                        button_width.min(available),
                                        false,
                                        false,
                                    )
                                    .clicked();
                                }
                                if let Some(notice) = self
                                    .move_session
                                    .as_ref()
                                    .and_then(|session| session.notice.as_ref())
                                {
                                    ui.colored_label(ui.visuals().error_fg_color, notice);
                                }
                                ui.add_space(6.0);
                                let favorites = self
                                    .move_session
                                    .as_ref()
                                    .is_none_or(|session| session.show_favorites);
                                ui.horizontal(|ui| {
                                    if ui.selectable_label(favorites, "Oblíbené").clicked()
                                        && let Some(session) = &mut self.move_session
                                    {
                                        session.show_favorites = true;
                                    }
                                    if ui.selectable_label(!favorites, "Nedávné").clicked()
                                        && let Some(session) = &mut self.move_session
                                    {
                                        session.show_favorites = false;
                                    }
                                });
                                let candidates = if favorites {
                                    &self.config.favorite_folders
                                } else {
                                    &self.config.move_folders
                                };
                                let candidates: Vec<_> = candidates
                                    .iter()
                                    .filter(|path| self.allowed(path))
                                    .cloned()
                                    .collect();
                                if candidates.is_empty() {
                                    ui.label(if favorites {
                                        "Žádné dostupné oblíbené složky."
                                    } else {
                                        "Žádné dostupné nedávné složky."
                                    });
                                } else {
                                    egui::ScrollArea::vertical()
                                        .id_salt("move-destinations")
                                        .max_height((bounds.height() * 0.27).clamp(32.0, 210.0))
                                        .show(ui, |ui| {
                                            for path in candidates {
                                                let text = display_path(&path);
                                                let row_width = ui.available_width();
                                                let destination = destination_button(
                                                    ui, &text, true, false, row_width, false, true,
                                                );
                                                #[cfg(test)]
                                                ui.ctx().data_mut(|data| {
                                                    data.insert_temp(
                                                        egui::Id::unique((
                                                            "test-move-destination",
                                                            &path,
                                                        )),
                                                        destination.rect,
                                                    )
                                                });
                                                if destination.clicked() {
                                                    self.move_target = text;
                                                }
                                            }
                                        });
                                }
                                ui.label(
                                    egui::RichText::new("Existující soubor se nepřepíše.")
                                        .color(ui.visuals().weak_text_color()),
                                );
                            });
                        ui.separator();
                        ui.horizontal(|ui| {
                            let button_width =
                                destination_button_width(ui, "Přesunout").min(ui.available_width());
                            let response = destination_button(
                                ui,
                                "Přesunout",
                                valid && !normalized_target(&self.move_target).is_empty(),
                                true,
                                button_width,
                                true,
                                false,
                            );
                            #[cfg(test)]
                            ui.ctx().data_mut(|data| {
                                data.insert_temp(
                                    egui::Id::unique("test-move-confirm"),
                                    response.rect,
                                )
                            });
                            submit = response.clicked();
                            if ui.button("Zrušit").clicked() {
                                close = true;
                            }
                        });
                    });
            });
        if close {
            self.dialog = Dialog::None;
            self.move_session = None;
        } else if pick {
            self.start_move_picker();
        } else if submit {
            self.execute_move();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::normalized_target;
    #[test]
    fn copy_as_path_removes_only_outer_quote_pair() {
        assert_eq!(normalized_target("  \"C:\\My Folder\"  "), "C:\\My Folder");
        assert_eq!(normalized_target("\"  inner  \""), "  inner  ");
        assert_eq!(normalized_target("\"unclosed"), "\"unclosed");
        assert_eq!(normalized_target("\"\""), "");
    }
}
