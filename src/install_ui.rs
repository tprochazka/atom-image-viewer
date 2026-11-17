use crate::installation::{self, InstallMode, InstallRequest};
use eframe::egui;
#[cfg(test)]
use std::path::PathBuf;
use std::{ffi::OsString, path::Path, sync::mpsc};

pub(crate) fn should_show() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let roots: Vec<_> = ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"]
        .iter()
        .filter_map(std::env::var_os)
        .map(std::path::PathBuf::from)
        .collect();
    should_show_with(
        &exe,
        &roots,
        crate::settings::config_override().is_some(),
        || crate::settings::portable_config_dir().is_some(),
        || {
            let (legacy, current) = crate::settings::default_dirs();
            legacy.is_dir() || current.is_dir()
        },
    )
}
fn should_show_with(
    exe: &Path,
    roots: &[std::path::PathBuf],
    override_present: bool,
    portable: impl FnOnce() -> bool,
    profile: impl FnOnce() -> bool,
) -> bool {
    if override_present || roots.iter().any(|root| is_under(exe, root)) {
        return false;
    }
    !portable() && !profile()
}

fn is_under(path: &Path, root: &Path) -> bool {
    fn normalize(path: &Path) -> String {
        let text = path.to_string_lossy().replace('/', "\\").to_lowercase();
        if let Some(unc) = text.strip_prefix(r"\\?\unc\") {
            format!(r"\\{unc}")
        } else if let Some(local) = text.strip_prefix(r"\\?\") {
            local.to_owned()
        } else {
            text
        }
    }
    let path = normalize(path);
    let root = normalize(root);
    let root = root.trim_end_matches('\\');
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|suffix| suffix.starts_with('\\'))
}

pub(crate) enum Outcome {
    Pending,
    Portable,
    Launched,
}

pub(crate) struct Setup {
    mode: InstallMode,
    start_menu: bool,
    desktop: bool,
    args: Vec<OsString>,
    paths: Result<installation::InstallPaths, String>,
    pending: Option<mpsc::Receiver<Result<Outcome, String>>>,
    error: Option<String>,
    #[cfg(test)]
    visual_data_dir: Option<PathBuf>,
}
impl Setup {
    pub(crate) fn new(args: Vec<OsString>) -> Self {
        Self {
            mode: InstallMode::CurrentUser,
            start_menu: true,
            desktop: false,
            args,
            paths: installation::paths(),
            pending: None,
            error: None,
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
        self.paths = Ok(paths);
        self.visual_data_dir = Some(data_dir);
    }
    pub(crate) fn ui(&mut self, ui: &mut egui::Ui) -> Outcome {
        if self.pending.is_some() && ui.ctx().input(|i| i.viewport().close_requested()) {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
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
        egui::CentralPanel::default().show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.set_max_width(620.0);
                ui.add_space(24.0);
                ui.heading("Vítejte v ATomImageVieweru");
                ui.label("Vyberte, jak chcete aplikaci používat.");
                ui.add_space(14.0);
                egui::Frame::group(ui.style())
                    .inner_margin(16.0)
                    .show(ui, |ui| {
                        ui.set_min_width((ui.available_width() - 32.0).max(0.0));
                        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.add_enabled_ui(self.pending.is_none(), |ui| {
                                ui.radio_value(
                                    &mut self.mode,
                                    InstallMode::CurrentUser,
                                    "Nainstalovat pro aktuálního uživatele",
                                );
                                ui.radio_value(
                                &mut self.mode,
                                InstallMode::AllUsers,
                                "Nainstalovat pro všechny uživatele (vyžaduje oprávnění správce)",
                            );
                                ui.radio_value(
                                    &mut self.mode,
                                    InstallMode::Portable,
                                    "Přenosná verze (data vedle aplikace)",
                                );
                                ui.add_space(10.0);
                                crate::widgets::checkbox(
                                    ui,
                                    &mut self.start_menu,
                                    "Zástupce v nabídce Start",
                                );
                                crate::widgets::checkbox(
                                    ui,
                                    &mut self.desktop,
                                    "Zástupce na ploše",
                                );
                            });
                        });
                    });
                ui.add_space(12.0);
                match &self.paths {
                    Ok(paths) => {
                        let exe = match self.mode {
                            InstallMode::CurrentUser => &paths.current_user,
                            InstallMode::AllUsers => &paths.all_users,
                            InstallMode::Portable => &paths.portable,
                        };
                        let data = if self.mode == InstallMode::Portable {
                            exe.parent().unwrap_or(Path::new(".")).join("config")
                        } else {
                            #[cfg(test)]
                            {
                                self.visual_data_dir
                                    .clone()
                                    .unwrap_or_else(|| crate::settings::default_dirs().1)
                            }
                            #[cfg(not(test))]
                            {
                                crate::settings::default_dirs().1
                            }
                        };
                        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.set_max_width(580.0);
                            ui.add(
                                egui::Label::new(format!(
                                    "Aplikace: {}",
                                    crate::path_display::display_path(exe)
                                ))
                                .wrap(),
                            );
                            ui.add(
                                egui::Label::new(format!(
                                    "Data: {}",
                                    crate::path_display::display_path(&data)
                                ))
                                .wrap(),
                            );
                        });
                    }
                    Err(error) => {
                        ui.colored_label(egui::Color32::LIGHT_RED, error);
                    }
                }
                if let Some(error) = &self.error {
                    ui.colored_label(egui::Color32::LIGHT_RED, error);
                }
                if self.pending.is_some() {
                    ui.spinner();
                    ui.label("Probíhá příprava…");
                } else if ui
                    .add_enabled(
                        self.paths.is_ok(),
                        egui::Button::new(egui::RichText::new("Pokračovat").strong())
                            .min_size(egui::vec2(150.0, 36.0)),
                    )
                    .clicked()
                {
                    let request = InstallRequest {
                        mode: self.mode,
                        start_menu_shortcut: self.start_menu,
                        desktop_shortcut: self.desktop,
                    };
                    let args = self.args.clone();
                    let (tx, rx) = mpsc::channel();
                    std::thread::spawn(move || {
                        let result = installation::perform(&request).and_then(|exe| {
                            if request.mode == InstallMode::Portable {
                                Ok(Outcome::Portable)
                            } else {
                                std::process::Command::new(exe)
                                    .args(args)
                                    .spawn()
                                    .map(|_| Outcome::Launched)
                                    .map_err(|e| format!("Aplikaci se nepodařilo spustit: {e}"))
                            }
                        });
                        let _ = tx.send(result);
                    });
                    self.pending = Some(rx);
                    self.error = None;
                }
            });
        });
        Outcome::Pending
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawing_is_read_only_and_close_is_cancelled_while_pending() {
        let temp = tempfile::tempdir().unwrap();
        let exe = temp.path().join("app.exe");
        let paths = installation::InstallPaths {
            current_user: exe.clone(),
            all_users: exe.clone(),
            portable: exe,
        };
        let (tx, rx) = mpsc::channel();
        let mut setup = Setup {
            mode: InstallMode::Portable,
            start_menu: false,
            desktop: false,
            args: vec![],
            paths: Ok(paths),
            pending: Some(rx),
            error: None,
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
            let _ = setup.ui(ui);
        });
        assert!(
            output.viewport_output[&egui::ViewportId::ROOT]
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
        let exe = Path::new(r"D:\Downloads\app.exe");
        let roots = vec![std::path::PathBuf::from(r"C:\Users\user\AppData\Local")];
        assert!(should_show_with(exe, &roots, false, || false, || false));
        assert!(!should_show_with(exe, &roots, false, || true, || false));
        assert!(!should_show_with(exe, &roots, false, || false, || true));
        let probes = Cell::new(0);
        assert!(!should_show_with(
            exe,
            &roots,
            true,
            || {
                probes.set(1);
                false
            },
            || false
        ));
        assert_eq!(probes.get(), 0);
        assert!(!should_show_with(
            Path::new(r"C:\Users\user\AppData\Local\Programs\app.exe"),
            &roots,
            false,
            || {
                probes.set(1);
                false
            },
            || false
        ));
        assert_eq!(probes.get(), 0);
    }
    #[test]
    fn installed_path_check_respects_directory_boundary_and_case() {
        assert!(is_under(
            Path::new(r"C:\Program Files\ATom\app.exe"),
            Path::new(r"c:\program files")
        ));
        assert!(is_under(
            Path::new(r"\\?\C:\Program Files\ATom\app.exe"),
            Path::new(r"C:\Program Files")
        ));
        assert!(is_under(
            Path::new(r"\\?\UNC\server\share\app.exe"),
            Path::new(r"\\server\share")
        ));
        assert!(!is_under(
            Path::new(r"C:\Program Files old\app.exe"),
            Path::new(r"C:\Program Files")
        ));
    }
}
