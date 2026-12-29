use super::{Kind, Owner, parent_window, select};
use crate::photo_share::{self, ShareSheet};
use eframe::egui;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSSavePanel};
use std::{
    collections::HashSet,
    io,
    path::PathBuf,
    sync::{Arc, RwLock, mpsc},
    time::{Duration, Instant},
};

type ResultPath = anyhow::Result<Option<PathBuf>>;

struct Probe {
    owner: Owner,
    folder: PathBuf,
    pending: Option<mpsc::Receiver<ResultPath>>,
    saw_sheet: bool,
    completed: usize,
    share: Option<ShareProbe>,
    deadline: Instant,
    report: mpsc::Sender<Result<(), &'static str>>,
}

#[derive(Default)]
struct ShareProbe {
    sheet: ShareSheet,
    baseline: Option<HashSet<isize>>,
}

impl ShareProbe {
    fn step(
        &mut self,
        owner: &Owner,
        folder: &std::path::Path,
        ui: &mut egui::Ui,
    ) -> Result<bool, &'static str> {
        let parent = parent_window(owner).ok_or("native viewer window missing")?;
        if !parent.isVisible() {
            return Ok(false);
        }
        let app =
            NSApplication::sharedApplication(MainThreadMarker::new().ok_or("not on main thread")?);
        let visible_windows = app
            .windows()
            .iter()
            .filter(|window| window.isVisible())
            .map(|window| window.windowNumber())
            .collect::<HashSet<_>>();
        if let Some(baseline) = &self.baseline {
            return Ok(!visible_windows.is_subset(baseline));
        }

        let path = folder.join("Žlutá fotka.png");
        image::RgbImage::from_pixel(32, 32, image::Rgb([255, 220, 0]))
            .save(&path)
            .map_err(|_| "could not write share fixture")?;
        let policy = RwLock::new(crate::privacy::snapshot(&Default::default(), false));
        let file =
            photo_share::prepare(&path, &policy).map_err(|_| "could not prepare share fixture")?;
        let anchor = ui.button("Share").rect;
        self.sheet
            .show(
                file,
                &policy,
                owner.window.as_deref(),
                anchor,
                ui.ctx().viewport_rect(),
            )
            .map_err(|_| "could not request AppKit share picker")?;
        self.baseline = Some(visible_windows);
        Ok(false)
    }
}

impl Probe {
    fn step(&mut self) -> Result<bool, &'static str> {
        if Instant::now() >= self.deadline {
            return Err("timed out waiting for the AppKit sheet or its cancellation");
        }
        let parent = parent_window(&self.owner).ok_or("native viewer window missing")?;
        if let Some(result) = &self.pending {
            match result.try_recv() {
                Ok(Ok(None)) if self.saw_sheet => {
                    self.completed += 1;
                    self.pending = None;
                }
                Ok(_) | Err(mpsc::TryRecvError::Disconnected) => {
                    return Err("picker did not return cancellation from an attached sheet");
                }
                Err(mpsc::TryRecvError::Empty) if !self.saw_sheet => {
                    if let Some(sheet) = parent.attachedSheet() {
                        let panel = sheet
                            .downcast::<NSSavePanel>()
                            .map_err(|_| "unexpected sheet class")?;
                        self.saw_sheet = true;
                        // This automated probe is the caller; no Cocoa sender object is needed.
                        unsafe { panel.cancel(None) };
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
            return Ok(false);
        }
        if parent.attachedSheet().is_some() {
            return Ok(false);
        }
        let kind = match self.completed {
            0 => Kind::Image,
            1 => Kind::Folder,
            2 => Kind::CropCopy {
                extension: "png".into(),
                name: "crop.png".into(),
            },
            _ => return Ok(true),
        };
        let owner = Owner {
            window: self.owner.window.clone(),
        };
        let folder = self.folder.clone();
        let (send, receive) = mpsc::channel();
        self.saw_sheet = false;
        self.pending = Some(receive);
        std::thread::spawn(move || {
            let _ = send.send(select(owner, kind, Some(folder)));
        });
        Ok(false)
    }
}

impl eframe::App for Probe {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let result = if let Some(share) = &mut self.share {
            if Instant::now() >= self.deadline {
                Err("AppKit share picker did not become visible")
            } else {
                share.step(&self.owner, &self.folder, ui)
            }
        } else {
            self.step()
        };
        match result {
            Ok(false) => ui.ctx().request_repaint_after(Duration::from_millis(50)),
            result => {
                let _ = self.report.send(result.map(|_| ()));
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}

pub fn run() -> eframe::Result {
    let fail = |message: &'static str| eframe::Error::AppCreation(io::Error::other(message).into());
    if std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true") {
        return Err(fail("run the AppKit probe only on its isolated CI runner"));
    }

    let scratch = tempfile::tempdir().map_err(|error| eframe::Error::AppCreation(error.into()))?;
    let folder = scratch.path().to_owned();
    let check_share = std::env::args_os().any(|arg| arg == "--share");
    let (report, result) = mpsc::channel();
    eframe::run_native(
        "ATomImageViewer file panel probe",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default().with_inner_size([640.0, 480.0]),
            ..Default::default()
        },
        Box::new(move |cc| {
            let owner = Owner {
                window: cc
                    .winit_window()
                    .map(|window| window.clone() as Arc<dyn super::super::PlatformWindow>),
            };
            Ok(Box::new(Probe {
                owner,
                folder,
                pending: None,
                saw_sheet: false,
                completed: 0,
                share: check_share.then(ShareProbe::default),
                deadline: Instant::now() + Duration::from_secs(30),
                report,
            }))
        }),
    )?;
    result
        .try_recv()
        .map_err(|_| fail("probe window closed before the check completed"))?
        .map_err(fail)?;
    if check_share {
        println!("AppKit displayed the native share picker for the original PNG file");
    } else {
        println!(
            "AppKit attached the image, folder and crop destination panels and returned cancellation"
        );
    }
    Ok(())
}
