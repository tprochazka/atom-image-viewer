use crate::installation::{self, InstallControl, InstallMode, InstallRequest};
use eframe::egui;
use std::path::PathBuf;
use std::{path::Path, sync::mpsc};

const SHORTCUT_ROW_MIN_WIDTH: f32 = 440.0;

pub(crate) fn should_show() -> bool {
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
pub(crate) fn brand_icon(ui: &mut egui::Ui, size: f32) {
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
    ui.add(egui::Image::new((texture.id(), egui::vec2(size, size))));
}

fn tint(base: egui::Color32, accent: egui::Color32, amount: f32) -> egui::Color32 {
    let mix = |a: u8, b: u8| ((a as f32) * (1.0 - amount) + (b as f32) * amount).round() as u8;
    egui::Color32::from_rgb(
        mix(base.r(), accent.r()),
        mix(base.g(), accent.g()),
        mix(base.b(), accent.b()),
    )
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
    let badge_text = "Doporučeno";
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
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
            let stroke = egui::Stroke::new(
                1.6,
                if selected {
                    accent
                } else {
                    ui.visuals().weak_text_color()
                },
            );
            let p = ui.painter();
            if icon == 2 {
                // USB connector and rounded drive body.
                let body = egui::Rect::from_center_size(
                    r.center() + egui::vec2(0.0, 3.0),
                    egui::vec2(15.0, 17.0),
                );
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
                    person(r.center() + egui::vec2(-5.0, 1.0), 0.78);
                    person(r.center() + egui::vec2(6.0, 1.0), 0.78);
                } else {
                    person(r.center(), 1.0);
                }
            }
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
                    ui.add(egui::Label::new(egui::RichText::new(title).size(15.0).strong()).wrap());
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
        });
        if badge_on_own_row {
            ui.add_space(badge_size.y + 3.0);
        }
    });
    if recommended {
        let card = shown.response.rect;
        let badge_center_y = if badge_on_own_row {
            card.bottom() - 5.0 - badge_size.y / 2.0
        } else {
            card.center().y
        };
        let badge_rect = egui::Rect::from_center_size(
            egui::pos2(card.right() - 14.0 - badge_size.x / 2.0, badge_center_y),
            badge_size,
        );
        let painter = ui.painter().with_clip_rect(card);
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
            #[cfg(test)]
            visual_paths: None,
            #[cfg(test)]
            visual_data_dir: None,
        }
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
        self.error = Some(format!(
            "Instalace byla dokončena, ale aplikaci se nepodařilo spustit: {error}"
        ));
    }
    fn visible_error(&self) -> Option<&String> {
        self.error.as_ref().or(self.selected_path.1.as_ref().err())
    }
    #[cfg(test)]
    pub(crate) fn set_test_error(&mut self, error: &str) {
        self.error = Some(error.to_owned());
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
                    self.error = Some("Instalace byla přerušena.".into());
                }
                Err(mpsc::TryRecvError::Empty) => ui
                    .ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100)),
            }
        }
        let ctx = ui.ctx().clone();
        let mut cancelled = false;
        let bounds = ctx.content_rect();
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(ui.visuals().extreme_bg_color))
            .show(ui, |_| {});
        egui::Area::new(egui::Id::unique("first-run-setup"))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(&ctx, |ui| {
                let width = 680.0_f32.min((bounds.width() - 24.0).max(1.0));
                egui::Frame::new()
                    .fill(crate::theme::surface(&ctx))
                    .corner_radius(16)
                    .inner_margin(egui::Margin::symmetric(22, 18))
                    .show(ui, |ui| {
                        let content_width = (width - 44.0).max(1.0);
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
                        let body_height =
                            (bounds.height() - 100.0 - error_height - footer_clearance).max(70.0);
                        let body = egui::ScrollArea::vertical()
                            .id_salt("setup-body")
                            .scroll_bar_visibility(
                                egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                            )
                            .max_height(body_height)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 3.0;
                                ui.horizontal(|ui| {
                                    brand_icon(ui, 40.0);
                                    ui.add_space(8.0);
                                    ui.vertical(|ui| {
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(
                                                    "Jak chcete aplikaci používat?",
                                                )
                                                .size(24.0)
                                                .strong(),
                                            )
                                            .wrap(),
                                        );
                                        ui.label(
                                            egui::RichText::new(
                                                "Vyberte způsob instalace a nastavení zástupců.",
                                            )
                                            .size(14.0)
                                            .color(ui.visuals().weak_text_color()),
                                        );
                                    });
                                });
                                ui.add_space(8.0);
                                ui.add_enabled_ui(self.pending.is_none(), |ui| {
                                    option_card(
                                        ui,
                                        &mut self.mode,
                                        InstallMode::CurrentUser,
                                        "Aktuální uživatel",
                                        "Instalace pro váš uživatelský účet",
                                        0,
                                        true,
                                    );
                                    ui.add_space(5.0);
                                    option_card(
                                        ui,
                                        &mut self.mode,
                                        InstallMode::AllUsers,
                                        "Pro všechny uživatele",
                                        "Vyžaduje oprávnění správce",
                                        1,
                                        false,
                                    );
                                    ui.add_space(5.0);
                                    option_card(
                                        ui,
                                        &mut self.mode,
                                        InstallMode::Portable,
                                        "Přenosná verze (aktuální složka)",
                                        "Aplikace a nastavení zůstanou ve stejné složce",
                                        2,
                                        false,
                                    );
                                    ui.add_space(11.0);
                                    ui.label(egui::RichText::new("Zástupci").size(15.0).strong());
                                    if !compact {
                                        ui.horizontal(|ui| {
                                            crate::widgets::checkbox(
                                                ui,
                                                &mut self.start_menu,
                                                "Nabídka Start",
                                            );
                                            ui.add_space(20.0);
                                            crate::widgets::checkbox(
                                                ui,
                                                &mut self.desktop,
                                                "Plocha",
                                            );
                                        });
                                    } else {
                                        crate::widgets::checkbox(
                                            ui,
                                            &mut self.start_menu,
                                            "Nabídka Start",
                                        );
                                        crate::widgets::checkbox(ui, &mut self.desktop, "Plocha");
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
                                                ("Aplikace", exe.as_path()),
                                                ("Nastavení", data.as_path()),
                                            ] {
                                                let display =
                                                    crate::path_display::display_path(path);
                                                let font = egui::FontId::proportional(14.0);
                                                let chars: Vec<_> = display.chars().collect();
                                                let available =
                                                    (ui.available_width() - 90.0).max(1.0);
                                                let measure = |text: String| {
                                                    ui.painter()
                                                        .layout_no_wrap(
                                                            text,
                                                            font.clone(),
                                                            ui.visuals().text_color(),
                                                        )
                                                        .size()
                                                        .x
                                                };
                                                let shortened = if measure(display.clone())
                                                    <= available
                                                {
                                                    display.clone()
                                                } else {
                                                    let mut low = 0usize;
                                                    let mut high = chars.len();
                                                    while low < high {
                                                        let mid = (low + high).div_ceil(2);
                                                        let left = mid / 2;
                                                        let right = mid - left;
                                                        let candidate = format!(
                                                            "{}…{}",
                                                            chars[..left]
                                                                .iter()
                                                                .collect::<String>(),
                                                            chars[chars.len() - right..]
                                                                .iter()
                                                                .collect::<String>()
                                                        );
                                                        if measure(candidate) <= available {
                                                            low = mid;
                                                        } else {
                                                            high = mid - 1;
                                                        }
                                                    }
                                                    let left = low / 2;
                                                    let right = low - left;
                                                    format!(
                                                        "{}…{}",
                                                        chars[..left].iter().collect::<String>(),
                                                        chars[chars.len() - right..]
                                                            .iter()
                                                            .collect::<String>()
                                                    )
                                                };
                                                ui.horizontal_top(|ui| {
                                                    ui.add_sized(
                                                        [75.0, 18.0],
                                                        egui::Label::new(
                                                            egui::RichText::new(label)
                                                                .size(14.0)
                                                                .strong()
                                                                .color(
                                                                    ui.visuals().weak_text_color(),
                                                                ),
                                                        ),
                                                    );
                                                    ui.add(
                                                        egui::Label::new(
                                                            egui::RichText::new(&shortened)
                                                                .size(14.0),
                                                        )
                                                        .truncate(),
                                                    )
                                                    .on_hover_text(&display);
                                                });
                                            }
                                        });
                                }
                            });
                        #[cfg(test)]
                        ctx.data_mut(|data| {
                            data.insert_temp(
                                egui::Id::unique("first-run-setup-body-overflow"),
                                body.content_size.y - body.inner_rect.height(),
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
                        crate::widgets::dialog_footer(ui, |ui| {
                            if self.pending.is_some() {
                                ui.label("Probíhá instalace…");
                                ui.spinner();
                            } else {
                                let retry = self.error.is_some() || self.selected_path.1.is_err();
                                if retry {
                                    let cancel = ui.add(
                                        egui::Button::new("Zrušit")
                                            .corner_radius(8)
                                            .min_size(egui::vec2(96.0, 36.0)),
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
                                            "Opakovat     "
                                        } else {
                                            "Pokračovat     "
                                        })
                                        .strong()
                                        .color(crate::theme::on_accent(&ctx)),
                                    )
                                    .fill(crate::theme::accent(&ctx))
                                    .corner_radius(8)
                                    .min_size(egui::vec2(152.0, 36.0)),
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
                                let c =
                                    egui::pos2(button.rect.right() - 20.0, button.rect.center().y);
                                let stroke = egui::Stroke::new(1.7, crate::theme::on_accent(&ctx));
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
                                            installation::perform(&request, &worker_control).map(
                                                |exe| {
                                                    if request.mode == InstallMode::Portable {
                                                        Outcome::Portable
                                                    } else {
                                                        Outcome::Installed(exe)
                                                    }
                                                },
                                            );
                                        let _ = tx.send(result);
                                    });
                                    self.pending = Some(PendingInstall {
                                        result: rx,
                                        control,
                                    });
                                    self.error = None;
                                }
                            }
                        });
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
