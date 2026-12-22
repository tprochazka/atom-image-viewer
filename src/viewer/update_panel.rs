use super::*;
#[cfg(not(target_os = "macos"))]
use crate::updates::Package;
use crate::{localization::text as tr, widgets};

#[derive(Clone, Copy)]
pub(super) enum UpdateStatus {
    Failed,
    #[cfg(any(windows, target_os = "macos"))]
    Ready,
    #[cfg(target_os = "linux")]
    InstallerOpen,
}

impl UpdateStatus {
    fn message(self) -> &'static str {
        tr(match self {
            Self::Failed => "update-download-failed",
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
            self.update_status = Some(
                match result.and_then(|package| self.prepare_update(package)) {
                    Ok(status) => status,
                    Err(error) => {
                        crate::support_log::record(
                            crate::support_log::Level::Warn,
                            "Updates",
                            || error.to_string(),
                        );
                        UpdateStatus::Failed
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
        let width = (ctx.content_rect().width() - 24.0).clamp(1.0, 620.0);
        let mut close = false;
        let release = self.updates.release.as_ref();
        let working = self.updates.downloading();
        let checking = self.updates.checking();
        let source = release.map(|release| (release, release.can_install()));
        let mut update = false;
        let mut check_again = false;
        widgets::centered_floating_area(ctx, id, egui::vec2(width, 420.0)).show(ctx, |ui| {
            let frame = widgets::dialog_frame(ctx);
            frame.show(ui, |ui| {
                ui.set_width((width - frame.total_margin().sum().x).max(1.0));
                close |= widgets::dialog_header(
                    ui,
                    id,
                    tr(if source.is_some() { "update-available" } else { "updates" }),
                ).clicked();
                ui.add_space(crate::ui_design::group_gap(ui));

                if let Some((_, can_install)) = source {
                    if working {
                        ui.weak(tr("update-downloading"));
                    } else if let Some(status) = self.update_status {
                        ui.weak(status.message());
                    }
                    #[cfg(windows)]
                    if can_install && crate::installation::update_needs_elevation() {
                        ui.weak(tr("update-windows-elevation"));
                    }
                }
                let footer = ui.spacing().interact_size.y
                    + 2.0 * crate::ui_design::group_gap(ui)
                    + 3.0 * ui.spacing().item_spacing.y;
                let available = (ctx.content_rect().height()
                    - frame.total_margin().sum().y
                    - ui.min_rect().height()
                    - footer - 24.0).clamp(24.0, 385.0);
                egui::ScrollArea::vertical().id_salt("notes").max_height(available).show(ui, |ui| {
                    if let Some((release, _)) = source {
                        ui.strong(trf("update-versions", &[
                            ("current", env!("ATOM_BUILD_VERSION").into()),
                            ("new", release.version.to_string()),
                        ]));
                        ui.add_space(crate::ui_design::group_gap(ui));
                        ui.heading(tr("update-release-notes"));
                        let notes = release_notes(&release.notes, crate::localization::is_czech());
                        if notes.is_empty() {
                            ui.weak(tr("update-release-notes-unavailable"));
                        } else {
                            for line in notes {
                                if line.is_empty() {
                                    ui.add_space(ui.spacing().item_spacing.y * 0.5);
                                } else if let Some(heading) = line.strip_prefix("## ") {
                                    ui.strong(heading);
                                } else {
                                    ui.add(egui::Label::new(line.replace("**", "")).wrap());
                                }
                            }
                        }
                        ui.add_space(crate::ui_design::group_gap(ui));
                        ui.hyperlink_to(tr("update-view-on-github"), release.release_url());
                    } else if checking {
                        ui.label(tr("update-checking"));
                    } else if self.updates.check_failed {
                        ui.label(tr("update-check-failed"));
                    } else {
                        ui.label(tr("update-current"));
                    }
                });
                widgets::dialog_footer(ui, |ui| {
                    close |= ui.button(tr("close")).clicked();
                    if matches!(source, Some((_, true))) {
                        let ready = matches!(self.update_status, Some(status) if !matches!(status, UpdateStatus::Failed));
                        update |= ui.add_enabled(!working && !ready, egui::Button::new(tr("update-action"))).clicked();
                    } else if source.is_none() && !checking {
                        check_again |= ui.button(tr("check-for-updates")).clicked();
                    }
                });
            });
        });
        if update && let Some((release, true)) = source {
            self.update_status = None;
            self.updates.start_download(ctx, release.clone());
        }
        if check_again {
            self.updates.check(ctx, self.config.allow_beta_updates);
        }
        if close {
            self.dialog = Dialog::None;
        }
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
    use super::release_notes;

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
