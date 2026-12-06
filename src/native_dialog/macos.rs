#[cfg(feature = "native-dialog-probe")]
pub(super) mod probe;

use super::{Owner, run_dialog, tr};
use block2::RcBlock;
use objc2::rc::{Retained, autoreleasepool};
use objc2_app_kit::{
    NSModalResponse, NSModalResponseOK, NSOpenPanel, NSSavePanel, NSView, NSWindow,
};
use objc2_foundation::{NSArray, NSString, NSURL};
use objc2_uniform_type_identifiers::UTType;
use raw_window_handle::RawWindowHandle;
use std::{path::PathBuf, sync::mpsc};

pub(super) enum Kind {
    Image,
    Folder,
    CropCopy { extension: String, name: String },
}

pub(super) fn select(
    owner: Owner,
    kind: Kind,
    initial: Option<PathBuf>,
) -> anyhow::Result<Option<PathBuf>> {
    run_dialog(|| {
        let extensions = matches!(kind, Kind::Image).then(crate::image_formats::extensions);
        let (send, receive) = mpsc::channel();
        dispatch2::run_on_main(move |mtm| {
            autoreleasepool(|_| {
                let (panel, title) = match kind {
                    Kind::Image | Kind::Folder => {
                        let folder = matches!(kind, Kind::Folder);
                        let panel = NSOpenPanel::openPanel(mtm);
                        panel.setCanChooseDirectories(folder);
                        panel.setCanChooseFiles(!folder);
                        panel.setAllowsMultipleSelection(false);
                        if let Some(extensions) = &extensions {
                            let formats = content_types(extensions.iter().map(String::as_str));
                            panel.setAllowedContentTypes(&formats);
                        }
                        let title = if folder {
                            tr("choose-a-folder")
                        } else {
                            tr("open-image")
                        };
                        (Retained::into_super(panel), title)
                    }
                    Kind::CropCopy { extension, name } => {
                        let panel = NSSavePanel::savePanel(mtm);
                        panel.setAllowedContentTypes(&content_types([extension.as_str()]));
                        panel.setAllowsOtherFileTypes(false);
                        panel.setCanCreateDirectories(true);
                        panel.setNameFieldStringValue(&NSString::from_str(&name));
                        (panel, tr("save-cropped-copy"))
                    }
                };
                panel.setTitle(Some(&NSString::from_str(title)));
                if let Some(directory) = initial.as_ref().and_then(NSURL::from_file_path) {
                    panel.setDirectoryURL(Some(&directory));
                }

                if let Some(parent) = parent_window(&owner) {
                    // The sheet returns control to AppKit. Only the picker worker
                    // waits for the completion callback; the main thread stays live.
                    let selected_panel = panel.clone();
                    let completed = RcBlock::new(move |response: NSModalResponse| {
                        let _ = send.send(selected_path(&selected_panel, response));
                    });
                    panel.beginSheetModalForWindow_completionHandler(&parent, &completed);
                } else {
                    let response = panel.runModal();
                    let _ = send.send(selected_path(&panel, response));
                }
            });
        });
        receive.recv().map_err(Into::into)
    })
}

fn content_types<'a>(extensions: impl IntoIterator<Item = &'a str>) -> Retained<NSArray<UTType>> {
    let formats: Vec<_> = extensions
        .into_iter()
        .filter_map(|extension| UTType::typeWithFilenameExtension(&NSString::from_str(extension)))
        .collect();
    NSArray::from_retained_slice(&formats)
}

fn parent_window(owner: &Owner) -> Option<Retained<NSWindow>> {
    let native = owner.window.as_ref()?;
    let handle = native.window_handle().ok()?;
    let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
        return None;
    };
    // AppKit lookups run on the main thread while the owning winit window
    // and its borrowed view handle are still alive.
    let view = unsafe { raw.ns_view.cast::<NSView>().as_ref() };
    view.window()
}

fn selected_path(panel: &NSSavePanel, response: NSModalResponse) -> Option<PathBuf> {
    if response == NSModalResponseOK {
        panel.URL()?.to_file_path()
    } else {
        None
    }
}
