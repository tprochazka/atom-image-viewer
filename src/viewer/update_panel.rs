use super::*;
#[cfg(not(target_os = "macos"))]
use crate::updates::Package;
use crate::{localization::text as tr, updates::DownloadProgress, widgets};

#[derive(Clone, Copy)]
pub(super) enum UpdateStatus {
    Failed(crate::updates::TransferFailure),
    #[cfg(any(windows, target_os = "macos"))]
    Ready,
    #[cfg(target_os = "linux")]
    InstallerOpen,
}

impl UpdateStatus {
    fn message(self) -> &'static str {
        tr(match self {
            Self::Failed(phase) => match phase {
                crate::updates::TransferFailure::Download => "update-download-failed",
                crate::updates::TransferFailure::Verification => "update-verification-failed",
                crate::updates::TransferFailure::Installation => "update-installation-failed",
            },
            #[cfg(any(windows, target_os = "macos"))]
            Self::Ready => "update-install-on-exit",
            #[cfg(target_os = "linux")]
            Self::InstallerOpen => "update-linux-installer-open",
        })
    }
}

impl Viewer {
    pub(super) fn show_update_check(&mut self, ctx: &egui::Context) {
        self.updates.check(ctx, self.config.allow_beta_updates);
        self.dialog = Dialog::Updates;
    }

    pub(super) fn poll_updates(&mut self, ctx: &egui::Context) {
        let previous = self
            .updates
            .release
            .as_ref()
            .map(|release| release.version.clone());
        if let Some(result) = self.updates.poll(
            ctx,
            self.config.automatic_update_checks,
            self.config.allow_beta_updates,
        ) {
            let failure = self
                .updates
                .download_failure
                .unwrap_or(crate::updates::TransferFailure::Installation);
            self.update_status = Some(
                match result.and_then(|package| self.prepare_update(package)) {
                    Ok(status) => status,
                    Err(error) => {
                        crate::support_log::record(
                            crate::support_log::Level::Warn,
                            "Updates",
                            || error.to_string(),
                        );
                        UpdateStatus::Failed(failure)
                    }
                },
            );
        } else if self
            .updates
            .release
            .as_ref()
            .map(|release| &release.version)
            != previous.as_ref()
        {
            self.update_status = None;
        }
        if self.updates.take_codecs_installed() {
            self.gallery.retry_thumbnails_after_codec_install();
            if !self.gallery.expanded
                && !self.busy
                && self.photo_load_error == self.path
                && let Some(path) = self.path.clone().filter(|path| self.allowed(path))
            {
                self.request(path, Vec::new());
            }
        }
        #[cfg(windows)]
        self.poll_automatic_updates(ctx);
        #[cfg(windows)]
        if self.update_restart
            && self.prepared_update.is_some()
            && self.crop_session.is_none()
            && !self.busy
            && matches!(self.dialog, Dialog::Updates | Dialog::None)
        {
            // Use the ordinary close path so pending settings and edits are flushed.
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    #[cfg(windows)]
    fn poll_automatic_updates(&mut self, ctx: &egui::Context) {
        if self.update_restart {
            return;
        }
        if !(self.config.automatic_update_checks && self.config.automatic_updates) {
            if self.prepared_update.take().is_some() {
                self.update_status = None;
            }
            self.automatic_update_attempt = None;
            return;
        }
        if !cfg!(test)
            && !self.updates.downloading()
            && let Some(release) = self.updates.release.as_ref().filter(|release| {
                self.automatic_update_attempt.as_ref() != Some(&release.version)
                    && release.can_install()
            })
        {
            self.automatic_update_attempt = Some(release.version.clone());
            self.updates.start_download(ctx, release.clone());
        }
    }

    #[cfg(target_os = "macos")]
    fn prepare_update(&mut self, (): ()) -> anyhow::Result<UpdateStatus> {
        Ok(UpdateStatus::Ready)
    }

    #[cfg(not(target_os = "macos"))]
    fn prepare_update(&mut self, package: Package) -> anyhow::Result<UpdateStatus> {
        #[cfg(windows)]
        {
            self.prepared_update = Some(package);
            Ok(UpdateStatus::Ready)
        }
        #[cfg(target_os = "linux")]
        {
            use gio::prelude::FileExt;
            let file = gio::File::for_path(&package.path);
            gio::AppInfo::launch_default_for_uri(&file.uri(), None::<&gio::AppLaunchContext>)?;
            // The desktop installer may read the file after the viewer has closed.
            let _ = package.directory.keep();
            Ok(UpdateStatus::InstallerOpen)
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            drop(package);
            anyhow::bail!("This package is installed outside the viewer")
        }
    }

    pub(super) fn update_panel(&mut self, ctx: &egui::Context) {
        let id = egui::Id::unique("updates-dialog");
        let screen = ctx.content_rect();
        let chrome_bottom = if self.uses_floating_header() {
            ctx.memory(|memory| memory.area_rect(egui::Id::unique("native-header")))
                .map_or(screen.top(), |rect| rect.bottom())
        } else {
            screen.top() + self.window_header_height(ctx)
        };
        let mut bounds = screen.shrink(12.0);
        bounds.min.y = (chrome_bottom + 12.0).min((bounds.bottom() - 120.0).max(screen.top()));
        let width = bounds.width().clamp(1.0, 930.0);
        let mut close = false;
        let release = self.updates.release.as_ref();
        let progress = self.updates.download_progress();
        let checking = self.updates.checking();
        let source = release.map(|release| (release, release.can_install()));
        let mut update = false;
        let mut check_again = false;
        widgets::centered_floating_area_in(ctx, id, egui::vec2(width, 420.0), bounds).show(ctx, |ui| {
            let frame = widgets::dialog_frame(ctx);
            frame.show(ui, |ui| {
                ui.set_width((width - frame.total_margin().sum().x).max(1.0));
                ui.style_mut().text_styles.insert(
                    egui::TextStyle::Heading,
                    egui::FontId::proportional(crate::theme::font_size(ctx, 22.0)),
                );
                close |= widgets::dialog_header(
                    ui,
                    id,
                    tr(if source.is_some() { "update-available" } else { "updates" }),
                ).clicked();
                ui.add_space(crate::ui_design::group_gap(ui));

                if source.is_some() {
                    if progress.is_none() && let Some(status) = self.update_status {
                        ui.weak(status.message());
                    }
                    #[cfg(windows)]
                    if source.is_some_and(|(_, available)| available) && crate::installation::update_needs_elevation() {
                        ui.weak(tr("update-windows-elevation"));
                    }
                }
                let footer = ui.spacing().interact_size.y
                    + 2.0 * crate::ui_design::group_gap(ui)
                    + 3.0 * ui.spacing().item_spacing.y;
                let available = (bounds.height()
                    - frame.total_margin().sum().y
                    - ui.min_rect().height()
                    - footer - 4.0).max(24.0);
                let notes_scroll = egui::ScrollArea::vertical().id_salt("notes").max_height(available).show(ui, |ui| {
                    if let Some((release, _)) = source {
                        ui.label(egui::RichText::new(trf("update-versions", &[
                            ("current", env!("ATOM_BUILD_VERSION").into()),
                            ("new", release.version.to_string()),
                        ])).size(crate::theme::font_size(ctx, 16.0)).strong());
                        ui.add_space(crate::ui_design::group_gap(ui));
                        ui.label(egui::RichText::new(tr("update-release-notes"))
                            .size(crate::theme::font_size(ctx, 18.0)).strong());
                        let czech = crate::localization::is_czech();
                        let all_notes: Vec<_> = release.notes.iter()
                            .filter_map(|(version, body)| {
                                let notes = release_notes(body, czech);
                                (!notes.is_empty()).then_some((version, notes))
                            }).collect();
                        if all_notes.is_empty() {
                            ui.weak(tr("update-release-notes-unavailable"));
                        }
                        let show_versions = all_notes.len() > 1
                            || all_notes.first().is_some_and(|(version, _)| **version != release.version);
                        for (index, (version, notes)) in all_notes.into_iter().enumerate() {
                            if index > 0 {
                                ui.add_space(crate::ui_design::group_gap(ui));
                                ui.separator();
                                ui.add_space(ui.spacing().item_spacing.y);
                            }
                            if show_versions {
                                ui.heading(
                                    egui::RichText::new(version.to_string()).color(crate::theme::accent_text(ctx))
                                );
                            }
                            for line in notes {
                                release_note_line(ui, line);
                            }
                        }

                    } else if checking {
                        ui.label(tr("update-checking"));
                    } else if self.updates.check_failed {
                        ui.label(tr("update-check-failed"));
                    } else {
                        ui.label(tr("update-current"));
                    }
                });
                #[cfg(test)]
                ctx.data_mut(|data| data.insert_temp(id.with("notes-height"), notes_scroll.inner_rect.height()));
                #[cfg(not(test))]
                let _ = notes_scroll;
                widgets::dialog_footer(ui, |ui| {
                    close |= ui.button(tr("close")).clicked();
                    if matches!(source, Some((_, true))) || progress.is_some() {
                        let ready = matches!(self.update_status, Some(status) if !matches!(status, UpdateStatus::Failed(_)));
                        update |= download_action_button(ui, tr("update-action"), progress, !ready || cfg!(windows));
                    } else if source.is_none() && !checking {
                        check_again |= ui.button(tr("check-for-updates")).clicked();
                    }
                    if let Some((release, _)) = source {
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            let name = if ui.available_width() < 140.0 {
                                "GitHub"
                            } else {
                                tr("update-view-on-github")
                            };
                            let link = ui.hyperlink_to(name, release.release_url());
                            #[cfg(test)]
                            ctx.data_mut(|data| data.insert_temp(id.with("github-link"), link.rect));
                            #[cfg(not(test))]
                            let _ = link;
                        });
                    }
                });
            });
        });
        if update && let Some((release, true)) = source {
            #[cfg(windows)]
            {
                self.update_restart = true;
            }
            #[cfg(windows)]
            let needs_download = self
                .prepared_update
                .as_ref()
                .is_none_or(|package| package.version != release.version);
            #[cfg(not(windows))]
            let needs_download = true;
            if needs_download {
                #[cfg(windows)]
                {
                    self.prepared_update = None;
                }
                self.update_status = None;
                self.updates.start_download(ctx, release.clone());
            }
        }
        if check_again {
            self.updates.check(ctx, self.config.allow_beta_updates);
        }
        if close {
            self.dialog = Dialog::None;
        }
    }
}

pub(super) fn download_action_button(
    ui: &mut egui::Ui,
    action: &str,
    progress: Option<DownloadProgress>,
    enabled: bool,
) -> bool {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let padding = ui.spacing().button_padding * 2.0;
    let widest = [
        action.to_owned(),
        trf("update-download-percent", &[("percent", "100".into())]),
        tr("update-verifying-package").to_owned(),
        tr("update-preparing-codecs").to_owned(),
    ];
    let width = widest
        .iter()
        .map(|label| {
            ui.painter()
                .layout_no_wrap(label.clone(), font.clone(), egui::Color32::PLACEHOLDER)
                .size()
                .x
        })
        .fold(0.0, f32::max);
    let size = (egui::vec2(width, ui.text_style_height(&egui::TextStyle::Button)) + padding)
        .max(ui.spacing().interact_size);
    let Some(progress) = progress else {
        return ui
            .add_enabled(enabled, egui::Button::new(action).min_size(size))
            .clicked();
    };
    let (label, fraction) = match progress {
        DownloadProgress::Receiving(fraction) => (
            trf(
                "update-download-percent",
                &[("percent", ((fraction * 100.0).floor() as u32).to_string())],
            ),
            fraction as f32,
        ),
        DownloadProgress::Verifying => (tr("update-verifying-package").into(), 1.0),
        DownloadProgress::PreparingCodecs => (tr("update-preparing-codecs").into(), 1.0),
        #[cfg(target_os = "macos")]
        DownloadProgress::Working => (tr("update-downloading").into(), 0.0),
    };
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, false, &label));
    let painter = ui.painter();
    let visuals = ui.visuals();
    let radius = visuals.widgets.inactive.corner_radius;
    let galley = painter.layout_no_wrap(label, font, egui::Color32::PLACEHOLDER);
    let origin = rect.center() - galley.size() * 0.5;
    painter.rect_filled(rect, radius, visuals.widgets.inactive.weak_bg_fill);
    painter.galley(origin, galley.clone(), visuals.text_color());
    if fraction > 0.0 {
        let fill = egui::Rect::from_min_max(
            rect.min,
            egui::pos2(rect.left() + fraction * rect.width(), rect.bottom()),
        );
        let painter = painter.with_clip_rect(fill);
        painter.rect_filled(rect, radius, crate::theme::accent(ui.ctx()));
        painter.galley(origin, galley, crate::theme::on_accent(ui.ctx()));
    }
    false
}

fn release_note_line(ui: &mut egui::Ui, line: &str) {
    if line.is_empty() {
        ui.add_space(ui.spacing().item_spacing.y * 0.5);
        return;
    }
    if line.starts_with('#')
        && let Some((_, heading)) = line.split_once(' ')
    {
        ui.add_space(ui.spacing().item_spacing.y * 0.5);
        ui.label(
            egui::RichText::new(heading)
                .size(crate::theme::font_size(ui.ctx(), 19.0))
                .strong()
                .color(crate::theme::accent_text(ui.ctx())),
        );
        return;
    }
    let bullet = line.strip_prefix("- ").or_else(|| line.strip_prefix("* "));
    let text = bullet.unwrap_or(line);
    let font = egui::FontId::proportional(crate::theme::font_size(ui.ctx(), 16.0));
    let mut job = egui::text::LayoutJob::default();
    for (index, segment) in text.split("**").enumerate() {
        let color = if index % 2 == 1 {
            ui.visuals().strong_text_color()
        } else {
            ui.visuals().weak_text_color()
        };
        job.append(
            segment,
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color,
                line_height: Some(font.size * 1.28),
                ..Default::default()
            },
        );
    }

    if bullet.is_some() {
        ui.horizontal_top(|ui| {
            let (dot, _) =
                ui.allocate_exact_size(egui::vec2(8.0, font.size + 2.0), egui::Sense::hover());
            ui.painter()
                .circle_filled(dot.center(), 2.3, crate::theme::accent_text(ui.ctx()));
            ui.add(egui::Label::new(job).wrap());
        });
    } else {
        ui.add(egui::Label::new(job).wrap());
    }
}

fn release_notes(notes: &str, czech: bool) -> Vec<&str> {
    let czech_notes = czech
        .then(|| notes.split_once("<summary>Česká verze</summary>"))
        .flatten()
        .and_then(|(_, notes)| notes.split_once("</details>"));
    let notes = czech_notes.map(|(notes, _)| notes).unwrap_or_else(|| {
        notes
            .split_once("<details>")
            .map_or(notes, |(english, _)| english)
    });
    let content = if notes.trim_start().starts_with("<!-- atomviewer-build:") {
        notes
            .find("\n## ")
            .map_or(notes, |intro| &notes[intro + 1..])
    } else {
        notes
    };
    content
        .trim()
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with("<!--"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_dialog_grows_with_window_height_and_keeps_actions_in_reach() {
        let temp = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let config = Settings {
            fullscreen: false,
            ..Default::default()
        };
        let policy = Arc::new(RwLock::new(privacy::snapshot(&config.privacy, false)));
        let mut viewer = Viewer::new_in_context(
            ctx.clone(),
            0,
            String::new(),
            None,
            false,
            config,
            policy.clone(),
            media::Worker::start(policy),
            temp.path().join("settings.json"),
        );
        viewer.dialog = Dialog::Updates;
        let mut release = crate::updates::test_release();
        release.notes[0].1 = "- A long release note with important changes.\n".repeat(80);
        viewer.updates.release = Some(release);
        let id = egui::Id::unique("updates-dialog");
        let mut body_heights = Vec::new();
        for height in [470.0, 900.0] {
            let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(820.0, height));
            for _ in 0..4 {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(rect),
                        ..Default::default()
                    },
                    |_| viewer.update_panel(&ctx),
                );
                output.textures_delta.clear();
            }
            body_heights.push(
                ctx.data(|data| data.get_temp::<f32>(id.with("notes-height")))
                    .unwrap(),
            );
            let footer = ctx
                .data(|data| data.get_temp::<egui::Rect>(id.with("dialog-footer-test")))
                .unwrap();
            assert!(
                rect.contains_rect(footer),
                "footer {footer:?}, screen {rect:?}"
            );
            let github = ctx
                .data(|data| data.get_temp::<egui::Rect>(id.with("github-link")))
                .unwrap();
            assert!(
                footer.contains_rect(github),
                "link {github:?}, footer {footer:?}"
            );
            let panel = ctx.memory(|memory| memory.area_rect(id)).unwrap();
            let header_bottom = rect.top() + viewer.window_header_height(&ctx);
            assert!(
                panel.top() >= header_bottom + 11.0,
                "{panel:?}, header={header_bottom}"
            );
        }
        assert!(
            body_heights[1] > body_heights[0] + 350.0,
            "{body_heights:?}"
        );
    }

    #[test]
    fn release_notes_select_the_czech_section_and_preserve_english_fallback() {
        let bilingual = concat!(
            "<!-- atomviewer-build: timestamp -->\n\n[Corresponding source](https://github.com/)\n\n",
            "## First heading\n\n- English details\n\n## Second heading\n\n",
            "<details>\n<summary>Česká verze</summary>\n\n",
            "## Czech heading\n\n- Czech details\n\n</details>",
        );
        let cs = release_notes(bilingual, true);
        assert!(cs.contains(&"- Czech details"));
        assert!(!cs.contains(&"- English details"));
        let en = release_notes(bilingual, false);
        assert_eq!(en.first(), Some(&"## First heading"));
        assert!(en.contains(&"## Second heading"));
        assert!(!en.contains(&"- Czech details"));
        let plain = "## First heading\n\n- Text\n\n## Second heading";
        assert_eq!(
            release_notes(plain, true).first(),
            Some(&"## First heading")
        );
    }
}
