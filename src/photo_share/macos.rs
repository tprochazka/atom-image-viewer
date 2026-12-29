use crate::{native_dialog::PlatformWindow, privacy::PrivacySnapshot};
use anyhow::{Context, ensure};
use eframe::egui;
use objc2::{AnyThread, MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSSharingServicePicker, NSView};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSRectEdge, NSSize, NSURL};
use raw_window_handle::RawWindowHandle;
use std::{
    path::{Path, PathBuf},
    sync::RwLock,
};

pub(crate) struct PreparedFile {
    path: PathBuf,
    epoch: u64,
}

pub(crate) fn prepare(
    path: &Path,
    policy: &RwLock<PrivacySnapshot>,
) -> anyhow::Result<PreparedFile> {
    let epoch = policy
        .read()
        .map_err(|_| anyhow::anyhow!("Privacy state unavailable"))?
        .epoch;
    ensure!(crate::privacy::allows_worker(policy, path), "Access denied");
    // Stat on the worker so an unavailable volume does not stall the UI.
    ensure!(path.metadata()?.is_file(), "The shared file is unavailable");
    Ok(PreparedFile {
        path: path.to_owned(),
        epoch,
    })
}

#[derive(Default)]
pub(crate) struct ShareSheet {
    picker: Option<Retained<NSSharingServicePicker>>,
}

impl ShareSheet {
    pub(crate) fn show(
        &mut self,
        file: PreparedFile,
        policy: &RwLock<PrivacySnapshot>,
        window: Option<&dyn PlatformWindow>,
        anchor: egui::Rect,
        viewport: egui::Rect,
    ) -> anyhow::Result<()> {
        let _main_thread =
            MainThreadMarker::new().context("Share picker requires the main thread")?;
        let handle = window
            .context("Share picker requires a window")?
            .window_handle()
            .map_err(|error| anyhow::anyhow!("AppKit view unavailable: {error}"))?;
        let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
            anyhow::bail!("Share picker requires an AppKit view");
        };
        ensure!(
            policy.read().is_ok_and(|policy| policy.epoch == file.epoch),
            "Access changed while preparing the shared file"
        );

        // The borrowed window owns its NSView and AppKit calls run on the main thread.
        let view = unsafe { raw.ns_view.cast::<NSView>().as_ref() };
        let url = NSURL::from_file_path(&file.path).context("Unsupported file path")?;
        let items: Retained<NSArray> = NSArray::from_slice(&[&url]);
        // AppKit accepts NSURL items and shares the original contents of a file URL.
        let picker = unsafe {
            NSSharingServicePicker::initWithItems(NSSharingServicePicker::alloc(), &items)
        };
        let (rect, edge) = picker_anchor(view, anchor, viewport);
        picker.showRelativeToRect_ofView_preferredEdge(rect, view, edge);
        self.picker = Some(picker);
        Ok(())
    }
}

fn picker_anchor(view: &NSView, anchor: egui::Rect, viewport: egui::Rect) -> (NSRect, NSRectEdge) {
    let bounds = view.bounds();
    let anchor = anchor.intersect(viewport);
    let (x, y, width, height) = if anchor.is_positive() {
        let scale_x = bounds.size.width / f64::from(viewport.width());
        let scale_y = bounds.size.height / f64::from(viewport.height());
        (
            f64::from(anchor.min.x - viewport.min.x) * scale_x,
            f64::from(anchor.min.y - viewport.min.y) * scale_y,
            f64::from(anchor.width()) * scale_x,
            f64::from(anchor.height()) * scale_y,
        )
    } else {
        (bounds.size.width / 2.0, bounds.size.height / 2.0, 1.0, 1.0)
    };
    // egui starts at the top, while an unflipped NSView starts at the bottom.
    let (y, edge) = if view.isFlipped() {
        (y, NSRectEdge::MinY)
    } else {
        (bounds.size.height - y - height, NSRectEdge::MaxY)
    };
    (
        NSRect::new(
            NSPoint::new(bounds.origin.x + x, bounds.origin.y + y),
            NSSize::new(width, height),
        ),
        edge,
    )
}
