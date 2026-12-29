use crate::installation::{self, InstallControl, InstallMode, InstallRequest};
use crate::localization::{format as trf, text as tr};
use eframe::egui;
use std::path::PathBuf;
use std::{path::Path, sync::mpsc};

const SHORTCUT_ROW_MIN_WIDTH: f32 = 440.0;
const FOOTER_ROW_HEIGHT: f32 = 36.0;

pub(crate) fn should_show(open_target: Option<&Path>) -> bool {
    // Let the viewer handle file and folder requests even on the first run.
    // A missing or slow path still belongs to the viewer's normal open flow.
    if open_target.is_some() {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    should_show_with(
        installation::is_managed_executable(&exe),
        crate::settings::config_override().is_some(),
        || crate::settings::portable_config_dir().is_some(),
        || {
            let (legacy, current) = crate::settings::default_dirs();
            legacy.is_dir() || current.is_dir()
        },
    )
}
fn should_show_with(
    installed: bool,
    override_present: bool,
    portable: impl FnOnce() -> bool,
    profile: impl FnOnce() -> bool,
) -> bool {
    if override_present || installed {
        return false;
    }
    !portable() && !profile()
}

/// Shared embedded app mark used by both first-run surfaces.
pub(crate) fn brand_icon(ui: &mut egui::Ui, size: f32) -> egui::Response {
    let id = egui::Id::unique("first-run-brand-icon");
    let texture = ui
        .ctx()
        .data_mut(|data| data.get_temp::<egui::TextureHandle>(id));
    let texture = texture.unwrap_or_else(|| {
        let icon = crate::icons::app_icon();
        let pixels = egui::ColorImage::from_rgba_unmultiplied(
            [icon.width as usize, icon.height as usize],
            &icon.rgba,
        );
        let texture =
            ui.ctx()
                .load_texture("first-run-brand-icon", pixels, egui::TextureOptions::LINEAR);
        ui.ctx()
            .data_mut(|data| data.insert_temp(id, texture.clone()));
        texture
    });
    ui.add(egui::Image::new((texture.id(), egui::vec2(size, size))))
}

fn tint(base: egui::Color32, accent: egui::Color32, amount: f32) -> egui::Color32 {
    let mix = |a: u8, b: u8| ((a as f32) * (1.0 - amount) + (b as f32) * amount).round() as u8;
    egui::Color32::from_rgb(
        mix(base.r(), accent.r()),
        mix(base.g(), accent.g()),
        mix(base.b(), accent.b()),
    )
}

fn paint_mode_icon(p: &egui::Painter, icon: usize, center: egui::Pos2, stroke: egui::Stroke) {
    if icon == 2 {
        // USB connector and rounded drive body.
        let body =
            egui::Rect::from_center_size(center + egui::vec2(0.0, 2.5), egui::vec2(15.0, 17.0));
        p.rect_stroke(body, 3, stroke, egui::StrokeKind::Inside);
        let plug = egui::Rect::from_min_max(
            body.min + egui::vec2(3.0, -5.0),
            body.min + egui::vec2(12.0, 0.0),
        );
        p.rect_stroke(plug, 1, stroke, egui::StrokeKind::Inside);
        p.line_segment(
            [
                plug.min + egui::vec2(3.0, 1.0),
                plug.min + egui::vec2(3.0, 3.0),
            ],
            stroke,
        );
        p.line_segment(
            [
                plug.min + egui::vec2(6.0, 1.0),
                plug.min + egui::vec2(6.0, 3.0),
            ],
            stroke,
        );
    } else {
        let person = |center: egui::Pos2, scale: f32| {
            let center = center + egui::vec2(0.0, scale);
            p.circle_stroke(center + egui::vec2(0.0, -6.0 * scale), 4.0 * scale, stroke);
            p.add(egui::Shape::line(
                vec![
                    center + egui::vec2(-7.0 * scale, 8.0 * scale),
                    center + egui::vec2(-6.0 * scale, 3.0 * scale),
                    center + egui::vec2(-3.0 * scale, 1.0 * scale),
                    center + egui::vec2(3.0 * scale, 1.0 * scale),
                    center + egui::vec2(6.0 * scale, 3.0 * scale),
                    center + egui::vec2(7.0 * scale, 8.0 * scale),
                ],
                stroke,
            ));
        };
        if icon == 1 {
            person(center + egui::vec2(-5.0, 0.0), 0.78);
            person(center + egui::vec2(6.0, 0.0), 0.78);
        } else {
            person(center, 1.0);
        }
    }
}

fn option_card(
    ui: &mut egui::Ui,
    mode: &mut InstallMode,
    value: InstallMode,
    title: &str,
    description: &str,
    icon: usize,
    recommended: bool,
) {
    let selected = *mode == value;
    let accent = crate::theme::accent(ui.ctx());
    let base = crate::theme::surface(ui.ctx());
    let hovered = ui.rect_contains_pointer(egui::Rect::from_min_size(
        ui.cursor().min,
        egui::vec2(ui.available_width(), 64.0),
    ));
    let fill = if selected {
        tint(base, accent, if hovered { 0.19 } else { 0.12 })
    } else if hovered {
        tint(crate::theme::card(ui.ctx()), accent, 0.08)
    } else {
        crate::theme::card(ui.ctx())
    };
    let border = if selected {
        egui::Stroke::new(2.0, accent)
    } else {
        egui::Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color)
    };
    let frame = egui::Frame::new()
        .fill(fill)
        .stroke(border)
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(14, 5));
    let badge_text = tr("recommended");
    let badge_galley = ui.painter().layout_no_wrap(
        badge_text.to_owned(),
        egui::FontId::proportional(14.0),
        crate::theme::accent_text(ui.ctx()),
    );
    let badge_size = badge_galley.size() + egui::vec2(12.0, 4.0);
    let mut badge_on_own_row = false;
    let shown = frame.show(ui, |ui| {
        ui.set_min_width(ui.available_width().max(1.0));
        ui.set_min_height(38.0);
        let icon_x = ui
            .horizontal(|ui| {
                let (column, _) =
                    ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
                ui.add_space(8.0);
                let remaining = ui.available_width();
                badge_on_own_row = recommended && remaining < badge_size.x + 100.0;
                let text_width = if recommended && !badge_on_own_row {
                    (remaining - badge_size.x - 12.0).max(1.0)
                } else {
                    remaining.max(1.0)
                };
                let text_height = ui
                    .painter()
                    .layout(
                        title.to_owned(),
                        egui::FontId::proportional(15.0),
                        ui.visuals().text_color(),
                        text_width,
                    )
                    .size()
                    .y
                    + ui.spacing().item_spacing.y
                    + ui.painter()
                        .layout(
                            description.to_owned(),
                            egui::FontId::proportional(14.0),
                            ui.visuals().weak_text_color(),
                            text_width,
                        )
                        .size()
                        .y;
                ui.allocate_ui_with_layout(
                    egui::vec2(text_width, text_height),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_max_width(text_width);
                        ui.add(
                            egui::Label::new(egui::RichText::new(title).size(15.0).strong()).wrap(),
                        );
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(description)
                                    .size(14.0)
                                    .color(ui.visuals().weak_text_color()),
                            )
                            .wrap(),
                        );
                    },
                );
                column.center().x
            })
            .inner;
        if badge_on_own_row {
            ui.add_space(badge_size.y + 3.0);
        }
        icon_x
    });
    let card = shown.response.rect;
    let painter = ui.painter().with_clip_rect(card);
    let stroke = egui::Stroke::new(
        1.6,
        if selected {
            accent
        } else {
            ui.visuals().weak_text_color()
        },
    );
    paint_mode_icon(
        &painter,
        icon,
        egui::pos2(shown.inner, card.center().y),
        stroke,
    );
    if recommended {
        let badge_center_y = if badge_on_own_row {
            card.bottom() - 5.0 - badge_size.y / 2.0
        } else {
            card.center().y
        };
        let badge_rect = egui::Rect::from_center_size(
            egui::pos2(card.right() - 14.0 - badge_size.x / 2.0, badge_center_y),
            badge_size,
        );
        painter.rect_filled(badge_rect, 4, tint(base, accent, 0.20));
        painter.galley(
            badge_rect.min + egui::vec2(6.0, 2.0),
            badge_galley,
            crate::theme::accent_text(ui.ctx()),
        );
    }
    let response = ui.interact(
        shown.response.rect,
        ui.make_persistent_id(("install-mode", icon)),
        egui::Sense::click(),
    );
    #[cfg(test)]
    ui.ctx().data_mut(|data| {
        data.insert_temp(
            egui::Id::unique(("test-setup-option", icon)),
            (response.rect, response.id),
        );
    });
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::RadioButton, ui.is_enabled(), title));
    crate::keyboard_navigation::register(
        ui.ctx(),
        crate::keyboard_navigation::INSTALL,
        0,
        true,
        &response,
    );
    if response.clicked() {
        *mode = value;
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            shown.response.rect.shrink(2.0),
            8,
            egui::Stroke::new(3.5, egui::Color32::BLACK),
            egui::StrokeKind::Inside,
        );
        ui.painter().rect_stroke(
            shown.response.rect.shrink(2.0),
            8,
            egui::Stroke::new(1.5, egui::Color32::WHITE),
            egui::StrokeKind::Inside,
        );
    }
}

fn install_path_row(ui: &mut egui::Ui, label: &str, path: &Path) {
    let display = crate::path_display::display_path(path);
    ui.horizontal_top(|ui| {
        ui.add_sized(
            [75.0, 18.0],
            egui::Label::new(
                egui::RichText::new(label)
                    .size(14.0)
                    .strong()
                    .color(ui.visuals().weak_text_color()),
            ),
        );
        let available = ui.available_width().max(1.0);
        let font = egui::FontId::proportional(12.0);
        let color = ui.visuals().text_color();
        let layout = |text| ui.painter().layout_no_wrap(text, font.clone(), color);
        let full = layout(display.clone());
        let galley = if full.size().x <= available {
            full
        } else {
            let chars: Vec<_> = display.chars().collect();
            let shortened = |kept: usize| {
                let left = kept / 2;
                let right = kept - left;
                format!(
                    "{}…{}",
                    chars[..left].iter().collect::<String>(),
                    chars[chars.len() - right..].iter().collect::<String>(),
                )
            };
            let mut low = 0usize;
            let mut high = chars.len().saturating_sub(1);
            while low < high {
                let mid = (low + high).div_ceil(2);
                if layout(shortened(mid)).size().x <= available {
                    low = mid;
                } else {
                    high = mid - 1;
                }
            }
            layout(shortened(low))
        };
        let (value, response) =
            ui.allocate_exact_size(egui::vec2(available, 18.0), egui::Sense::hover());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Label, ui.is_enabled(), &display)
        });
        let top = value.center().y - galley.size().y / 2.0;
        ui.painter()
            .with_clip_rect(value)
            .galley(egui::pos2(value.left(), top), galley, color);
        #[cfg(test)]
        ui.ctx().data_mut(|data| {
            data.insert_temp(
                egui::Id::unique(("setup-path-value", label)),
                (value, response.id),
            )
        });
        response.on_hover_ui(|ui| {
            let mut job = egui::text::LayoutJob::simple(
                display,
                egui::TextStyle::Body.resolve(ui.style()),
                ui.visuals().text_color(),
                ui.available_width(),
            );
            // A Windows path may contain no spaces or include a long filename.
            job.wrap.break_anywhere = true;
            let galley = ui.painter().layout_job(job);
            #[cfg(test)]
            ui.ctx().data_mut(|data| {
                data.insert_temp(
                    egui::Id::unique(("setup-path-tooltip", label)),
                    (galley.text().to_owned(), galley.rows.len()),
                )
            });
            ui.add(egui::Label::new(galley).selectable(true));
        });
    });
}

pub(crate) enum Outcome {
    Pending,
    Portable,
    Installed(PathBuf),
    Cancelled,
}

struct PendingInstall {
    result: mpsc::Receiver<Result<Outcome, String>>,
    control: InstallControl,
}

pub(crate) struct Setup {
    mode: InstallMode,
    start_menu: bool,
    desktop: bool,
    selected_path: (InstallMode, Result<PathBuf, String>),
    pending: Option<PendingInstall>,
    error: Option<String>,
    preview: bool,
    #[cfg(test)]
    visual_paths: Option<installation::InstallPaths>,
    #[cfg(test)]
    visual_data_dir: Option<PathBuf>,
}
impl Setup {
    pub(crate) fn new() -> Self {
        Self {
            mode: InstallMode::CurrentUser,
            start_menu: true,
            desktop: false,
            selected_path: (
                InstallMode::CurrentUser,
                installation::path(InstallMode::CurrentUser),
            ),
            pending: None,
            error: None,
            preview: false,
            #[cfg(test)]
            visual_paths: None,
            #[cfg(test)]
            visual_data_dir: None,
        }
    }
    pub(crate) fn preview(with_error: bool) -> Self {
        let mut setup = Self::new();
        setup.preview = true;
        if with_error {
            setup.error = Some(tr(installation::START_SHORTCUT_FAILURE).into());
        }
        setup
    }
    #[cfg(test)]
    pub(crate) fn set_visual_paths(
        &mut self,
        paths: installation::InstallPaths,
        data_dir: PathBuf,
    ) {
        self.selected_path.1 = Ok(paths.current_user.clone());
        self.visual_paths = Some(paths);
        self.visual_data_dir = Some(data_dir);
    }
    fn selected_path(&mut self) -> &Result<PathBuf, String> {
        if self.mode != self.selected_path.0 {
            self.refresh_selected_path();
        }
        &self.selected_path.1
    }
    fn refresh_selected_path(&mut self) {
        #[cfg(test)]
        if let Some(paths) = &self.visual_paths {
            self.selected_path = (
                self.mode,
                Ok(match self.mode {
                    InstallMode::CurrentUser => paths.current_user.clone(),
                    InstallMode::AllUsers => paths.all_users.clone(),
                    InstallMode::Portable => paths.portable.clone(),
                }),
            );
            return;
        }
        self.selected_path = (self.mode, installation::path(self.mode));
    }
    pub(crate) fn launch_failed(&mut self, error: std::io::Error) {
        self.error = Some(trf(
            "installation-finished-but-the-app-could-not-start",
            &[("error", (error).to_string())],
        ));
    }
    fn visible_error(&self) -> Option<&String> {
        self.error.as_ref().or(self.selected_path.1.as_ref().err())
    }
    #[cfg(test)]
    pub(crate) fn set_test_error(&mut self, error: Option<&str>) {
        self.error = error.map(str::to_owned);
    }
    pub(crate) fn ui(&mut self, ui: &mut egui::Ui) -> Outcome {
        crate::keyboard_navigation::route(ui.ctx(), crate::keyboard_navigation::INSTALL);
        if ui.ctx().input(|i| i.viewport().close_requested())
            || ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            if self
                .pending
                .as_ref()
                .is_none_or(|pending| pending.control.allow_close())
            {
                return Outcome::Cancelled;
            }
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        if let Some(pending) = &self.pending {
            match pending.result.try_recv() {
                Ok(Ok(outcome)) => {
                    self.pending = None;
                    return outcome;
                }
                Ok(Err(error)) => {
                    self.pending = None;
                    self.error = Some(error);
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending = None;
                    self.error = Some(tr("installation-was-interrupted").into());
                }
                Err(mpsc::TryRecvError::Empty) => ui
                    .ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100)),
            }
        }
        let ctx = ui.ctx().clone();
        let mut cancelled = false;
        let bounds = ctx.content_rect();
        let viewport_padding = ctx.global_style().spacing.item_spacing.y / 2.0;
        let dialog_bounds = bounds.shrink2(egui::vec2(0.0, viewport_padding));
        let width = 680.0_f32.min((bounds.width() - 24.0).max(1.0));
        let area_id = egui::Id::unique("first-run-setup");
        let same_viewport = ctx.data_mut(|data| {
            let key = area_id.with("viewport-size");
            let previous = data.get_temp::<egui::Vec2>(key);
            data.insert_temp(key, dialog_bounds.size());
            previous == Some(dialog_bounds.size())
        });
        let measured_height = same_viewport
            .then(|| ctx.memory(|memory| memory.area_rect(area_id).map(|rect| rect.height())))
            .flatten()
            .unwrap_or(dialog_bounds.height());
        // A size from the initial DPI or the previous window can be larger
        // than the viewport. Start inside the current bounds before centering
        // the measured content. This keeps scroll offset zero reachable.
        let top = dialog_bounds.top() + (dialog_bounds.height() - measured_height).max(0.0) / 2.0;
        let left = bounds.center().x - width / 2.0;
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(ui.visuals().extreme_bg_color))
            .show(ui, |_| {});
        egui::Area::new(area_id)
            .default_width(width)
            .fixed_pos(egui::pos2(left, top))
            .constrain(false)
            .show(&ctx, |ui| {
                let side_padding = 22;
                let vertical_padding = 18;
                egui::Frame::new()
                    .fill(crate::theme::surface(&ctx))
                    .corner_radius(16)
                    .inner_margin(egui::Margin::symmetric(side_padding, vertical_padding))
                    .show(ui, |ui| {
                        let content_width = (width - 2.0 * f32::from(side_padding)).max(1.0);
                        ui.set_width(content_width);
                        let compact = content_width < SHORTCUT_ROW_MIN_WIDTH;
                        // Preserve breathing room for the pinned footer when
                        // the body has to scroll at a narrow UI scale.
                        let footer_clearance = if compact {
                            crate::ui_design::section_gap(ui)
                        } else {
                            0.0
                        };
                        let error_height = self.visible_error().map_or(0.0, |error| {
                            ui.painter()
                                .layout(
                                    error.clone(),
                                    egui::TextStyle::Body.resolve(ui.style()),
                                    ui.visuals().error_fg_color,
                                    ui.available_width(),
                                )
                                .size()
                                .y
                                + crate::ui_design::group_gap(ui)
                        });
                        let fixed_height = 2.0 * f32::from(vertical_padding)
                            + 2.0 * crate::ui_design::group_gap(ui)
                            + 2.0 * ui.spacing().item_spacing.y
                            + FOOTER_ROW_HEIGHT;
                        let body_height = (dialog_bounds.height()
                            - fixed_height
                            - error_height
                            - footer_clearance)
                            .max(40.0);
                        let body_rect = ui.available_rect_before_wrap();
                        let gutter = ((ui.spacing().scroll.floating_width
                            + ui.spacing().item_spacing.x)
                            .ceil() as i8)
                            .min(side_padding);
                        let body_right = body_rect.left() + content_width;
                        // The native floating scrollbar uses the frame padding.
                        // Reserve the same gutter in the scroller so the cards
                        // keep the same width and align with the pinned footer.
                        let mut body_ui = ui.new_child(egui::UiBuilder::new().max_rect(
                            egui::Rect::from_min_max(
                                body_rect.min,
                                egui::pos2(body_right + f32::from(gutter), body_rect.bottom()),
                            ),
                        ));
                        body_ui.spacing_mut().scroll.bar_width =
                            egui::style::ScrollStyle::solid().bar_width;
                        let body = egui::ScrollArea::vertical()
                            .id_salt("setup-body")
                            .content_margin(egui::Margin {
                                right: gutter,
                                ..egui::Margin::ZERO
                            })
                            .scroll_bar_visibility(
                                egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                            )
                            .max_height(body_height)
                            .auto_shrink([false, true])
                            .show(&mut body_ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 3.0;
                                let _heading = ui.horizontal(|ui| {
                                    let logo = brand_icon(ui, 40.0);
                                    ui.add_space(8.0);
                                    let heading = ui.vertical(|ui| {
                                        let title = ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(tr(
                                                    "how-would-you-like-to-use-the-app",
                                                ))
                                                .size(24.0)
                                                .strong(),
                                            )
                                            .wrap(),
                                        );
                                        ui.label(
                                            egui::RichText::new(tr(
                                                "choose-an-installation-type-and-shortcuts",
                                            ))
                                            .size(14.0)
                                            .color(ui.visuals().weak_text_color()),
                                        );
                                        title.rect
                                    });
                                    (logo.rect, heading.inner)
                                });
                                #[cfg(test)]
                                if !ui.is_sizing_pass() {
                                    ui.ctx().data_mut(|data| {
                                        data.insert_temp(
                                            egui::Id::unique("first-run-setup-intro"),
                                            (_heading.inner.0, _heading.inner.1, ui.clip_rect()),
                                        )
                                    });
                                }
                                ui.add_space(8.0);
                                ui.add_enabled_ui(self.pending.is_none(), |ui| {
                                    option_card(
                                        ui,
                                        &mut self.mode,
                                        InstallMode::CurrentUser,
                                        tr("current-user"),
                                        tr("install-for-your-user-account"),
                                        0,
                                        true,
                                    );
                                    ui.add_space(5.0);
                                    option_card(
                                        ui,
                                        &mut self.mode,
                                        InstallMode::AllUsers,
                                        tr("all-users"),
                                        tr("administrator-permission-required"),
                                        1,
                                        false,
                                    );
                                    ui.add_space(5.0);
                                    option_card(
                                        ui,
                                        &mut self.mode,
                                        InstallMode::Portable,
                                        tr("portable-current-folder"),
                                        tr("the-app-and-settings-stay-in-the-same"),
                                        2,
                                        false,
                                    );
                                    ui.add_space(11.0);
                                    ui.label(
                                        egui::RichText::new(tr("shortcuts")).size(15.0).strong(),
                                    );
                                    if !compact {
                                        ui.horizontal(|ui| {
                                            crate::widgets::checkbox(
                                                ui,
                                                &mut self.start_menu,
                                                tr("start-menu"),
                                            );
                                            ui.add_space(20.0);
                                            crate::widgets::checkbox(
                                                ui,
                                                &mut self.desktop,
                                                tr("desktop"),
                                            );
                                        });
                                    } else {
                                        crate::widgets::checkbox(
                                            ui,
                                            &mut self.start_menu,
                                            tr("start-menu"),
                                        );
                                        crate::widgets::checkbox(
                                            ui,
                                            &mut self.desktop,
                                            tr("desktop"),
                                        );
                                    }
                                });
                                ui.add_space(14.0);
                                if let Ok(exe) = self.selected_path().clone() {
                                    let data = if self.mode == InstallMode::Portable {
                                        exe.parent().unwrap_or(Path::new(".")).join("config")
                                    } else {
                                        #[cfg(test)]
                                        {
                                            self.visual_data_dir.clone().unwrap_or_else(|| {
                                                crate::settings::default_dirs().1
                                            })
                                        }
                                        #[cfg(not(test))]
                                        {
                                            crate::settings::default_dirs().1
                                        }
                                    };
                                    egui::Frame::new()
                                        .fill(crate::theme::card(&ctx))
                                        .corner_radius(8)
                                        .inner_margin(6)
                                        .show(ui, |ui| {
                                            ui.set_min_width(ui.available_width().max(1.0));
                                            for (label, path) in [
                                                (tr("application"), exe.as_path()),
                                                (tr("settings"), data.as_path()),
                                            ] {
                                                install_path_row(ui, label, path);
                                            }
                                        });
                                }
                            });
                        ui.advance_cursor_after_rect(egui::Rect::from_min_max(
                            body_rect.min,
                            egui::pos2(body_right, body_ui.min_rect().bottom()),
                        ));
                        #[cfg(test)]
                        ctx.data_mut(|data| {
                            data.insert_temp(
                                egui::Id::unique("first-run-setup-body"),
                                (body.id, body.content_size.y - body.inner_rect.height()),
                            );
                        });
                        #[cfg(not(test))]
                        let _ = body;
                        if let Some(error) = self.visible_error() {
                            // Keep the reason for a retry visible even when the
                            // install options need to scroll at high DPI.
                            ui.add_space(crate::ui_design::group_gap(ui));
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(error).color(ui.visuals().error_fg_color),
                                )
                                .wrap(),
                            );
                        }
                        crate::widgets::dialog_footer_with_row_height(
                            ui,
                            FOOTER_ROW_HEIGHT,
                            |ui| {
                                if self.pending.is_some() {
                                    ui.label(tr("installing"));
                                    ui.spinner();
                                } else {
                                    let retry =
                                        self.error.is_some() || self.selected_path.1.is_err();
                                    if retry || self.preview {
                                        let cancel = ui.add(
                                            egui::Button::new(tr("cancel"))
                                                .corner_radius(8)
                                                .min_size(egui::vec2(96.0, FOOTER_ROW_HEIGHT)),
                                        );
                                        crate::keyboard_navigation::register(
                                            &ctx,
                                            crate::keyboard_navigation::INSTALL,
                                            2,
                                            false,
                                            &cancel,
                                        );
                                        if cancel.clicked() {
                                            cancelled = true;
                                        }
                                    }
                                    let button = ui.add(
                                        egui::Button::new(
                                            egui::RichText::new(if retry {
                                                tr("retry")
                                            } else {
                                                tr("continue")
                                            })
                                            .strong()
                                            .color(crate::theme::on_accent(&ctx)),
                                        )
                                        .fill(crate::theme::accent(&ctx))
                                        .corner_radius(8)
                                        .min_size(egui::vec2(152.0, FOOTER_ROW_HEIGHT)),
                                    );
                                    #[cfg(test)]
                                    ctx.data_mut(|data| {
                                        data.insert_temp(
                                            egui::Id::unique("first-run-setup-primary"),
                                            button.rect,
                                        );
                                    });
                                    crate::keyboard_navigation::register(
                                        &ctx,
                                        crate::keyboard_navigation::INSTALL,
                                        2,
                                        false,
                                        &button,
                                    );
                                    let c = egui::pos2(
                                        button.rect.right() - 20.0,
                                        button.rect.center().y,
                                    );
                                    let stroke =
                                        egui::Stroke::new(1.7, crate::theme::on_accent(&ctx));
                                    ui.painter().line_segment(
                                        [c + egui::vec2(-6.0, 0.0), c + egui::vec2(5.0, 0.0)],
                                        stroke,
                                    );
                                    ui.painter().line_segment(
                                        [c + egui::vec2(1.0, -4.0), c + egui::vec2(5.0, 0.0)],
                                        stroke,
                                    );
                                    ui.painter().line_segment(
                                        [c + egui::vec2(1.0, 4.0), c + egui::vec2(5.0, 0.0)],
                                        stroke,
                                    );
                                    if button.clicked() {
                                        if self.preview {
                                            // The preview never starts installation or runs its helper.
                                            if self.error.is_none() {
                                                self.error = Some(
                                                    tr("this-preview-does-not-install-the-app")
                                                        .into(),
                                                );
                                            }
                                            return;
                                        }
                                        if self.selected_path.1.is_err() {
                                            self.refresh_selected_path();
                                        }
                                        if self.selected_path.1.is_err() {
                                            return;
                                        }
                                        let request = InstallRequest {
                                            mode: self.mode,
                                            start_menu_shortcut: self.start_menu,
                                            desktop_shortcut: self.desktop,
                                        };
                                        let (tx, rx) = mpsc::channel();
                                        let control = InstallControl::default();
                                        let worker_control = control.clone();
                                        std::thread::spawn(move || {
                                            let result =
                                                installation::perform(&request, &worker_control)
                                                    .map(|exe| {
                                                        if request.mode == InstallMode::Portable {
                                                            Outcome::Portable
                                                        } else {
                                                            Outcome::Installed(exe)
                                                        }
                                                    });
                                            let _ = tx.send(result);
                                        });
                                        self.pending = Some(PendingInstall {
                                            result: rx,
                                            control,
                                        });
                                        self.error = None;
                                    }
                                }
                            },
                        );
                    });
            });
        if cancelled {
            Outcome::Cancelled
        } else {
            Outcome::Pending
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_tooltip_uses_the_whole_value_area_and_wraps_the_full_display_path() {
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| {
            style.interaction.tooltip_delay = 0.0;
            style.interaction.show_tooltips_only_when_still = false;
        });
        let short = Path::new(r"\\?\C:\app.exe");
        let long = Path::new(
            r"\\?\UNC\server\share\folder\a-very-long-installation-directory-name-with-no-spaces\ATomSoft\ImageViewer\ATomImageViewer.exe",
        );
        let render = |events, time| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(500.0, 400.0),
                    )),
                    events,
                    time: Some(time),
                    ..Default::default()
                },
                |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(250.0);
                        install_path_row(ui, "Aplikace", short);
                        install_path_row(ui, "Nastavení", long);
                    });
                },
            );
            output.textures_delta.clear();
        };
        render(vec![], 0.0);
        for (label, path, rows) in [("Aplikace", short, 1), ("Nastavení", long, 2)] {
            let (value, _) = ctx
                .data(|data| {
                    data.get_temp::<(egui::Rect, egui::Id)>(egui::Id::unique((
                        "setup-path-value",
                        label,
                    )))
                })
                .unwrap();
            // Hover the blank space to the right of the short label.
            let pointer = egui::pos2(value.right() - 2.0, value.center().y);
            for step in 1..=4 {
                render(
                    vec![egui::Event::PointerMoved(pointer)],
                    f64::from(step) + if rows == 1 { 0.0 } else { 10.0 },
                );
            }
            let (shown, wrapped_rows) = ctx
                .data(|data| {
                    data.get_temp::<(String, usize)>(egui::Id::unique((
                        "setup-path-tooltip",
                        label,
                    )))
                })
                .expect("full hover tooltip");
            assert_eq!(shown, crate::path_display::display_path(path));
            assert!(wrapped_rows >= rows);
        }
    }

    #[test]
    fn installation_options_remain_clickable_and_keyboard_accessible() {
        let mut setup = Setup::new();
        let ctx = egui::Context::default();
        let frame = |setup: &mut Setup, events: Vec<egui::Event>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(760.0, 560.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let _ = setup.ui(ui);
                },
            );
            output.textures_delta.clear();
        };
        frame(&mut setup, vec![]);
        frame(&mut setup, vec![]);
        let (rect, _) = ctx.data(|data| {
            data.get_temp::<(egui::Rect, egui::Id)>(egui::Id::unique(("test-setup-option", 1)))
                .unwrap()
        });
        let point = rect.center();
        for pressed in [true, false] {
            frame(
                &mut setup,
                vec![
                    egui::Event::PointerMoved(point),
                    egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(setup.mode, InstallMode::AllUsers);
        let (_, id) = ctx.data(|data| {
            data.get_temp::<(egui::Rect, egui::Id)>(egui::Id::unique(("test-setup-option", 2)))
                .unwrap()
        });
        ctx.memory_mut(|memory| memory.request_focus(id));
        frame(
            &mut setup,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(setup.mode, InstallMode::Portable);
    }

    #[test]
    fn drawing_is_read_only_and_close_can_cancel_before_publishing() {
        let temp = tempfile::tempdir().unwrap();
        let exe = temp.path().join("app.exe");
        let (tx, rx) = mpsc::channel();
        let mut setup = Setup {
            mode: InstallMode::Portable,
            start_menu: false,
            desktop: false,
            selected_path: (InstallMode::Portable, Ok(exe)),
            pending: Some(PendingInstall {
                result: rx,
                control: InstallControl::default(),
            }),
            error: None,
            preview: false,
            visual_paths: None,
            visual_data_dir: None,
        };
        let ctx = egui::Context::default();
        let mut input = egui::RawInput::default();
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .events
            .push(egui::ViewportEvent::Close);
        let mut output = ctx.run_ui(input, |ui| {
            assert!(matches!(setup.ui(ui), Outcome::Cancelled));
        });
        assert!(
            !output.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .iter()
                .any(|command| matches!(command, egui::ViewportCommand::CancelClose))
        );
        assert!(!temp.path().join("config").exists());
        output.textures_delta.clear();
        drop(tx);
    }

    #[test]
    fn wizard_is_skipped_when_opening_a_file_or_folder() {
        let temp = tempfile::tempdir().unwrap();
        assert!(!should_show(Some(temp.path())));
        assert!(!should_show(Some(&temp.path().join("photo.jpg"))));
    }

    #[test]
    fn wizard_decision_covers_existing_and_new_profiles_without_side_effects() {
        use std::cell::Cell;
        assert!(should_show_with(false, false, || false, || false));
        assert!(!should_show_with(false, false, || true, || false));
        assert!(!should_show_with(false, false, || false, || true));
        let probes = Cell::new(0);
        assert!(!should_show_with(
            false,
            true,
            || {
                probes.set(1);
                false
            },
            || false
        ));
        assert_eq!(probes.get(), 0);
        assert!(!should_show_with(
            true,
            false,
            || {
                probes.set(1);
                false
            },
            || false
        ));
        assert_eq!(probes.get(), 0);
    }
}
