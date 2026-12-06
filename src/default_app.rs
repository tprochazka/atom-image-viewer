use std::sync::LazyLock;

static IMAGE_TYPES: LazyLock<Vec<(String, String)>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../image-document-types.json"))
        .expect("Invalid packaged image document types")
});

#[cfg(target_os = "linux")]
fn image_types() -> std::collections::BTreeSet<&'static str> {
    IMAGE_TYPES
        .iter()
        .map(|(_, mime)| mime.as_str())
        .chain(["image/x-icon"])
        .chain(crate::image_formats::system_associations())
        .collect()
}

#[cfg(target_os = "macos")]
fn image_types() -> Vec<&'static str> {
    // macOS may stop the sequence at a consent prompt. Offer the packaged
    // formats before formats supplied only by the current system.
    let mut seen = std::collections::BTreeSet::new();
    IMAGE_TYPES
        .iter()
        .map(|(uti, _)| uti.as_str())
        .chain(crate::image_formats::system_associations())
        .filter(|uti| seen.insert(*uti))
        .collect()
}

#[derive(Clone, Copy)]
pub(crate) struct Report {
    pub changed: usize,
    pub total: usize,
}

#[cfg(target_os = "linux")]
pub(crate) fn set() -> Result<Report, &'static str> {
    use gio::prelude::*;

    let id = format!("{}.desktop", crate::identity::app().app_id);
    let launcher = gio::AppInfo::all()
        .into_iter()
        .find(|app| app.id().as_deref() == Some(id.as_str()))
        .ok_or("default-image-app-install-first")?;
    let types = image_types();
    let mut report = Report {
        changed: 0,
        total: types.len(),
    };
    for mime in types {
        if launcher.set_as_default_for_type(mime).is_ok() {
            report.changed += 1;
        }
    }
    Ok(report)
}

#[cfg(target_os = "macos")]
pub(crate) fn set() -> Result<Report, &'static str> {
    use objc2::{rc::autoreleasepool, sel};
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSBundle, NSError, NSObjectProtocol, NSString};
    use objc2_uniform_type_identifiers::UTType;
    use std::{sync::mpsc, time::Duration};

    autoreleasepool(|_| {
        let bundle = NSBundle::mainBundle();
        let url = bundle.bundleURL();
        let expected_id = format!("cz.{}", crate::identity::app().app_id.to_lowercase());
        if bundle.bundleIdentifier().as_deref() != Some(&*NSString::from_str(&expected_id))
            || url
                .to_file_path()
                .and_then(|path| path.extension().map(|ext| ext == "app"))
                != Some(true)
        {
            return Err("default-image-app-install-first");
        }
        let workspace = NSWorkspace::sharedWorkspace();
        if !workspace.respondsToSelector(sel!(
            setDefaultApplicationAtURL:toOpenContentType:completionHandler:
        )) {
            return Err("default-image-app-use-finder");
        }
        let types = image_types();
        let mut report = Report {
            changed: 0,
            total: types.len(),
        };
        for identifier in types {
            let Some(content_type) = UTType::typeWithIdentifier(&NSString::from_str(identifier))
            else {
                continue;
            };
            if workspace
                .URLForApplicationToOpenContentType(&content_type)
                .as_deref()
                == Some(&*url)
            {
                report.changed += 1;
                continue;
            }
            let (send, receive) = mpsc::channel();
            let complete = block2::RcBlock::new(move |error: *mut NSError| {
                let _ = send.send(error.is_null());
            });
            workspace.setDefaultApplicationAtURL_toOpenContentType_completionHandler(
                &url,
                &content_type,
                Some(&complete),
            );
            // macOS may ask for consent. After a denial or a pending prompt, do
            // not stack more requests for the remaining formats.
            if receive.recv_timeout(Duration::from_secs(60)) != Ok(true) {
                break;
            }
            report.changed += 1;
        }
        Ok(report)
    })
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use gio::prelude::*;

    #[test]
    #[ignore = "changes MIME defaults; run only with a disposable XDG profile and installed fixture"]
    fn packaged_launcher_becomes_default_for_every_image_type() {
        let report = super::set().expect("installed viewer launcher");
        assert_eq!(report.changed, report.total);
        let id = format!("{}.desktop", crate::identity::app().app_id);
        for mime in super::image_types() {
            let handler = gio::AppInfo::default_for_type(mime, false).expect(mime);
            assert_eq!(handler.id().as_deref(), Some(id.as_str()), "{mime}");
        }
    }
}
