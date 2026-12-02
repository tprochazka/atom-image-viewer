use super::{Handler, SharedPolicy, authorized_commit, sort_handlers, tr};
use objc2::rc::{Retained, autoreleasepool};
use objc2_app_kit::{NSRunningApplication, NSWorkspace, NSWorkspaceOpenConfiguration};
use objc2_foundation::{NSArray, NSBundle, NSError, NSFileManager, NSURL};
use std::path::Path;

fn candidates(workspace: &NSWorkspace, file: &NSURL) -> Vec<(String, Retained<NSURL>)> {
    let own_id = NSBundle::mainBundle().bundleIdentifier();
    workspace
        .URLsForApplicationsToOpenURL(file)
        .iter()
        .filter_map(|url| {
            let bundle = NSBundle::bundleWithURL(&url)?;
            if own_id.is_some() && bundle.bundleIdentifier() == own_id {
                return None;
            }
            let id = url.absoluteString()?.to_string();
            Some((id, url))
        })
        .collect()
}

pub fn enumerate(path: &Path) -> Result<Vec<Handler>, String> {
    autoreleasepool(|_| {
        let file = NSURL::from_file_path(path)
            .ok_or_else(|| tr("the-folder-or-file-is-unavailable").to_owned())?;
        let workspace = NSWorkspace::sharedWorkspace();
        let preferred = workspace
            .URLForApplicationToOpenURL(&file)
            .and_then(|url| url.absoluteString())
            .map(|url| url.to_string());
        let manager = NSFileManager::defaultManager();
        let mut handlers: Vec<_> = candidates(&workspace, &file)
            .into_iter()
            .filter_map(|(id, url)| {
                let app_path = url.path()?;
                let name = manager.displayNameAtPath(&app_path).to_string();
                let icon = workspace
                    .iconForFile(&app_path)
                    .TIFFRepresentation()
                    .and_then(|bytes| super::read_icon(std::io::Cursor::new(bytes.to_vec())));
                Some(Handler {
                    recommended: preferred.as_deref() == Some(id.as_str()),
                    id,
                    name,
                    icon,
                })
            })
            .collect();
        sort_handlers(&mut handlers);
        Ok(handlers)
    })
}

pub fn invoke(path: &Path, id: &str, policy: &SharedPolicy) -> Result<(), String> {
    autoreleasepool(|_| {
        let file = NSURL::from_file_path(path)
            .ok_or_else(|| tr("the-folder-or-file-is-unavailable").to_owned())?;
        let workspace = NSWorkspace::sharedWorkspace();
        let (_, app) = candidates(&workspace, &file)
            .into_iter()
            .find(|(candidate, _)| candidate == id)
            .ok_or_else(|| tr("the-application-is-no-longer-registered").to_owned())?;
        let urls = NSArray::from_slice(&[&*file]);
        let configuration = NSWorkspaceOpenConfiguration::configuration();
        let (send, receive) = std::sync::mpsc::channel();
        let result =
            block2::RcBlock::new(move |app: *mut NSRunningApplication, _: *mut NSError| {
                let _ = send.send(!app.is_null());
            });
        authorized_commit(policy, path, || {
            workspace.openURLs_withApplicationAtURL_configuration_completionHandler(
                &urls,
                &app,
                &configuration,
                Some(&result),
            );
            if receive.recv_timeout(std::time::Duration::from_secs(30)) == Ok(true) {
                Ok(())
            } else {
                Err(tr("the-application-could-not-open-the-image").into())
            }
        })
    })
}
