use super::*;
use crate::{
    localization::{format as localize, text as tr},
    widgets,
};

impl Viewer {
    pub(super) fn show_missing_codec(&mut self, ui: &mut egui::Ui, bounds: egui::Rect) -> bool {
        let Some(plugin) = self
            .path
            .as_deref()
            .and_then(crate::codec_plugins::missing_for)
        else {
            return false;
        };
        let beta = self.config.allow_beta_updates;
        if !cfg!(test) && !self.updates.checking() && !self.updates.completed_check {
            self.updates.check(ui.ctx(), beta);
        }

        let ctx = ui.ctx().clone();
        let pack = self.updates.codec_release.as_ref();
        let checking = self.updates.checking();
        let failure = pack.and_then(|pack| self.updates.codec_failure(&pack.version));
        let documentation =
            failure.is_some() || !checking && pack.is_none_or(|pack| !pack.can_install());
        let mut retry = false;
        let mut download = None;
        let width = bounds.width().min(522.0);
        let inner = (width - 56.0).max(0.0);
        egui::Area::new(egui::Id::unique("missing-codec"))
            .order(egui::Order::Middle)
            .pivot(egui::Align2::CENTER_CENTER)
            .fixed_pos(bounds.center())
            .show(&ctx, |ui| {
                let frame = widgets::dialog_frame(&ctx);
                let body_height = (bounds.height()
                    - frame.total_margin().sum().y
                    - ui.spacing().interact_size.y
                    - 2.0 * crate::ui_design::group_gap(ui)
                    - 4.0 * ui.spacing().item_spacing.y)
                    .max(16.0);
                let progress = self.updates.codec_download_progress();
                frame.show(ui, |ui| {
                    ui.set_width(inner);
                    egui::ScrollArea::vertical()
                        .max_height(body_height)
                        .show(ui, |ui| {
                            ui.heading(localize(
                                "codec-missing-title",
                                &[("format", plugin.name.to_owned())],
                            ));
                            ui.add_space(crate::ui_design::group_gap(ui));
                            ui.label(tr("codec-missing-description"));
                            let formats = crate::codec_plugins::PLUGINS
                                .iter()
                                .map(|plugin| plugin.name)
                                .collect::<Vec<_>>()
                                .join(", ");
                            ui.weak(formats);
                            ui.add_space(crate::ui_design::group_gap(ui));
                            match pack {
                                Some(_) if failure.is_some() => {
                                    use crate::updates::TransferFailure;
                                    ui.colored_label(
                                        ui.visuals().error_fg_color,
                                        tr(match failure.unwrap() {
                                            TransferFailure::Download => "codec-transfer-failed",
                                            TransferFailure::Verification => {
                                                "codec-verification-failed"
                                            }
                                            TransferFailure::Installation => {
                                                "codec-download-failed"
                                            }
                                        }),
                                    );
                                }
                                Some(pack) if pack.can_install() => {
                                    ui.weak(localize(
                                        "codec-package-size",
                                        &[("size", crate::number_format::file_size(pack.size))],
                                    ));
                                }
                                Some(_) => {
                                    ui.weak(tr("codec-package-unverified"));
                                }
                                None if checking => {
                                    ui.weak(tr("codec-checking"));
                                }
                                None => {
                                    ui.weak(tr("codec-package-unavailable"));
                                }
                            }
                        });
                    if documentation {
                        ui.hyperlink_to(
                            tr("codec-installation-guide"),
                            "https://github.com/tprochazka/atom-image-viewer#optional-codecs",
                        );
                    }
                    if let Some(pack) = pack {
                        widgets::dialog_footer(ui, |ui| {
                            if super::update_panel::download_action_button(
                                ui,
                                tr("codec-download"),
                                progress,
                                pack.can_install(),
                            ) {
                                download = Some(pack.clone());
                            }
                        });
                    } else if !checking {
                        widgets::dialog_footer(ui, |ui| {
                            retry = ui.button(tr("codec-retry")).clicked();
                        });
                    }
                });
            });
        if retry {
            self.updates.check(&ctx, beta);
        }
        if let Some(release) = download {
            self.updates.start_codec_download(&ctx, release);
        }
        true
    }
}

#[cfg(test)]
#[test]
#[ignore = "downloads the pinned historical codec bundle into an isolated test executable's directory"]
fn install_codec_and_retry_photo_in_the_same_viewer() {
    let path = PathBuf::from(
        std::env::var_os("ATOM_CODEC_INSTALL_SMOKE_IMAGE")
            .expect("Provide the optional-codec test image"),
    );
    let path = std::fs::canonicalize(path).unwrap();
    let root = std::fs::canonicalize(".local/updates-codecs").unwrap();
    let executable = crate::codec_plugins::executable_directory().unwrap();
    assert!(executable.starts_with(&root));
    let directories = crate::codec_plugins::codec_directories();
    let destination = directories.first().unwrap().join("codecs");
    #[cfg(not(windows))]
    assert!(
        std::fs::canonicalize(
            destination
                .parent()
                .unwrap()
                .ancestors()
                .find(|path| path.exists())
                .unwrap()
        )
        .unwrap()
        .starts_with(&root),
        "The per-user codec directory must be isolated: {destination:?}"
    );
    assert!(!destination.exists());
    let release = crate::updates::test_codec_release();
    assert!(
        release.can_install(),
        "Build the smoke test with the published trial digest"
    );

    let profile = tempfile::tempdir().unwrap();
    let settings = Settings::default();
    let ctx = egui::Context::default();
    let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
    let worker = media::Worker::start(policy.clone());
    let mut viewer = Viewer::new_in_context(
        ctx.clone(),
        0,
        String::new(),
        None,
        false,
        settings,
        policy,
        worker,
        profile.path().join("settings.json"),
    );
    viewer.request(path.clone(), Vec::new());
    let deadline = Instant::now() + Duration::from_secs(8);
    while viewer.busy && Instant::now() < deadline {
        viewer.drain();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(viewer.photo_load_error.as_ref(), Some(&path));
    let before = viewer.photo_request;
    viewer.updates.start_codec_download(&ctx, release.clone());
    let deadline = Instant::now() + Duration::from_secs(45);
    while viewer.displayed_path.as_ref() != Some(&path) && Instant::now() < deadline {
        viewer.poll_updates(&ctx);
        viewer.drain();
        assert!(
            viewer.updates.codec_failure(&release.version).is_none(),
            "Codec install failed"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(viewer.photo_request, before + 1);
    assert_eq!(viewer.displayed_path.as_ref(), Some(&path));
    assert!(
        viewer
            .photo
            .as_ref()
            .is_some_and(|photo| photo.original[0] > 0)
    );
    assert_eq!(
        std::fs::read_dir(destination).unwrap().count(),
        crate::codec_plugins::PLUGINS.len()
    );
}
