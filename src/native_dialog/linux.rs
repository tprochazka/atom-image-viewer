use super::{Owner, choose_crop_destination, crop_copy_name, dialog, run_dialog, tr};
use ashpd::{
    WindowIdentifier,
    desktop::file_chooser::{FileFilter, SelectedFiles},
};
use gio::prelude::FileExt;
use std::ffi::OsString;
use std::io::{self, BufRead, Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

const HELPER: &str = "--internal-linux-picker";

pub(super) enum Kind {
    Image,
    Folder,
    CropCopy,
}

struct Picker {
    child: Option<Child>,
    closing: bool,
}

static PICKER: Mutex<Picker> = Mutex::new(Picker {
    child: None,
    closing: false,
});

pub(super) fn select(
    owner: Owner,
    kind: Kind,
    path: Option<&Path>,
) -> anyhow::Result<Option<PathBuf>> {
    anyhow::ensure!(super::available(), tr("system-file-dialog-unavailable"));
    run_dialog(|| {
        // The Wayland token is valid only while this exported surface remains alive.
        let identifier = if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some() {
            owner.window.as_ref().and_then(|window| {
                let handle = window.window_handle().ok()?.as_raw();
                let display = window.display_handle().ok()?.as_raw();
                pollster::block_on(WindowIdentifier::from_raw_handle(&handle, Some(&display)))
            })
        } else {
            None
        };
        let parent = identifier.as_ref().map(ToString::to_string);
        select_in_helper(kind, path, parent.as_deref()).map_err(|error| {
            crate::support_log::record(crate::support_log::Level::Warn, "Files", || {
                format!("Linux file picker failed: {:?}", error.kind())
            });
            anyhow::anyhow!(tr("system-file-dialog-unavailable"))
        })
    })
}

fn select_in_helper(
    kind: Kind,
    path: Option<&Path>,
    parent: Option<&str>,
) -> io::Result<Option<PathBuf>> {
    let kind = match kind {
        Kind::Image => "image",
        Kind::Folder => "folder",
        Kind::CropCopy => "crop",
    };
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args([
            HELPER,
            kind,
            if crate::localization::english() {
                "en"
            } else {
                "cs"
            },
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .process_group(0);

    let (mut input, mut output) = {
        let mut picker = PICKER.lock().unwrap();
        if picker.closing {
            return Ok(None);
        }
        let mut child = command.spawn()?;
        let input = child.stdin.take().unwrap();
        let output = child.stdout.take().unwrap();
        picker.child = Some(child);
        (input, output)
    };
    // A selected folder may be private. Keep input paths out of the process list.
    let request = input
        .write_all(path.map_or(&[] as &[u8], |path| path.as_os_str().as_bytes()))
        .and_then(|()| input.write_all(&[0]))
        .and_then(|()| input.write_all(parent.unwrap_or_default().as_bytes()))
        .and_then(|()| input.write_all(&[0]));
    // Keeping stdin open lets the helper detect a parent crash via EOF.
    let mut selection = Vec::new();
    let result = match request {
        Ok(()) => output.read_to_end(&mut selection),
        Err(error) => Err(error),
    };
    drop(input);

    let mut picker = PICKER.lock().unwrap();
    // Shutdown may already have stopped and reaped this process.
    let Some(mut child) = picker.child.take() else {
        return Ok(None);
    };
    let status = child.wait()?;
    result?;
    if !status.success() {
        return Err(io::Error::other("file picker helper failed"));
    }
    Ok((!selection.is_empty()).then(|| PathBuf::from(OsString::from_vec(selection))))
}

#[cfg(not(test))]
pub(crate) fn shutdown() {
    let mut picker = PICKER.lock().unwrap();
    picker.closing = true;
    if let Some(mut child) = picker.child.take() {
        // rfd may launch Zenity. This group only contains the helper and its
        // descendants. Keep the leader unreaped until after signaling its group.
        unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
        let _ = child.wait();
    }
}

pub fn dispatch() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new(HELPER)) {
        return None;
    }
    Some(match handle(args) {
        Ok(()) => 0,
        Err(_) => 1,
    })
}

fn handle(mut args: impl Iterator<Item = OsString>) -> anyhow::Result<()> {
    use crate::localization::{LanguagePreference, set_language};

    let operation = args
        .next()
        .ok_or_else(|| anyhow::anyhow!("missing picker operation"))?;
    set_language(
        match args.next().as_deref().and_then(std::ffi::OsStr::to_str) {
            Some("en") => LanguagePreference::English,
            Some("cs") => LanguagePreference::Czech,
            _ => anyhow::bail!("invalid picker language"),
        },
    );
    let mut path = Vec::new();
    anyhow::ensure!(
        unsafe { libc::getpgrp() == libc::getpid() },
        "file picker helper must own its process group"
    );
    let mut parent = Vec::new();
    {
        let mut input = io::stdin().lock();
        input.read_until(0, &mut path)?;
        input.read_until(0, &mut parent)?;
    }
    anyhow::ensure!(
        path.pop() == Some(0) && parent.pop() == Some(0),
        "incomplete picker request"
    );
    // EOF means the viewer exited without running shutdown, for example on a
    // crash. Close Zenity too; the helper's private process group owns it.
    std::thread::Builder::new()
        .name("picker-owner".into())
        .spawn(|| {
            let _ = io::stdin().read(&mut [0]);
            unsafe { libc::kill(0, libc::SIGKILL) };
        })?;
    let path = (!path.is_empty()).then(|| PathBuf::from(OsString::from_vec(path)));
    let kind = match operation.to_str() {
        Some("image") => Kind::Image,
        Some("folder") => Kind::Folder,
        Some("crop") => Kind::CropCopy,
        _ => anyhow::bail!("invalid picker operation"),
    };
    let parent = std::str::from_utf8(&parent)?;
    let parent = if let Some(handle) = parent.strip_prefix("wayland:") {
        Some(WindowIdentifier::from_xdg_foreign_exported(
            handle.to_owned(),
        ))
    } else if let Some(xid) = parent.strip_prefix("x11:") {
        Some(WindowIdentifier::from_xid(
            std::os::raw::c_ulong::from_str_radix(xid, 16)?,
        ))
    } else {
        None
    };
    let portal = parent.and_then(|parent| {
        pollster::block_on(portal_connection())
            .ok()
            .flatten()
            .map(|connection| (parent, connection))
    });
    let selected = if let Some((parent, connection)) = portal {
        match pollster::block_on(choose_with_parent(
            &kind,
            path.as_deref(),
            parent,
            connection,
        )) {
            Ok(path) => path,
            Err(error) if portal_unavailable(&error) => choose_without_parent(kind, path)?,
            Err(error) => return Err(error),
        }
    } else {
        choose_without_parent(kind, path)?
    };
    // Empty output is cancellation; raw bytes preserve paths that are not UTF-8.
    if let Some(path) = selected {
        io::stdout().write_all(path.as_os_str().as_bytes())?;
    }
    Ok(())
}

async fn portal_connection() -> ashpd::Result<Option<ashpd::zbus::Connection>> {
    use ashpd::zbus::{Connection, fdo::DBusProxy, names::BusName};

    let connection = Connection::session().await?;
    let bus = DBusProxy::new(&connection).await?;
    let name =
        BusName::try_from("org.freedesktop.portal.Desktop").expect("fixed D-Bus service name");
    let available = bus.name_has_owner(name.clone()).await?
        || bus
            .list_activatable_names()
            .await?
            .iter()
            .any(|entry| entry.as_str() == name.as_str());
    Ok(available.then_some(connection))
}

fn portal_unavailable(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<ashpd::Error>(),
        Some(ashpd::Error::PortalNotFound(_) | ashpd::Error::RequiresVersion(_, _))
    )
}

fn choose_without_parent(kind: Kind, path: Option<PathBuf>) -> anyhow::Result<Option<PathBuf>> {
    Ok(match kind {
        Kind::Image => dialog(tr("open-image"), path)
            .add_filter(
                tr("images"),
                &crate::image_formats::extensions()
                    .into_iter()
                    .collect::<Vec<_>>(),
            )
            .pick_file(),
        Kind::Folder => dialog(tr("choose-a-folder"), path).pick_folder(),
        Kind::CropCopy => {
            choose_crop_destination(&path.ok_or_else(|| anyhow::anyhow!("missing crop source"))?)?
        }
    })
}

// Portal glob patterns are case-sensitive, even though supported image extensions are not.
fn extension_glob(extension: &str) -> String {
    let mut glob = String::from("*.");
    for ch in extension.chars() {
        if ch.is_ascii_alphabetic() {
            glob.push('[');
            glob.push(ch.to_ascii_lowercase());
            glob.push(ch.to_ascii_uppercase());
            glob.push(']');
        } else {
            if matches!(ch, '[' | ']' | '*' | '?' | '\\') {
                glob.push('\\');
            }
            glob.push(ch);
        }
    }
    glob
}

async fn choose_with_parent(
    kind: &Kind,
    path: Option<&Path>,
    parent: WindowIdentifier,
    connection: ashpd::zbus::Connection,
) -> anyhow::Result<Option<PathBuf>> {
    let request = match kind {
        Kind::Image | Kind::Folder => {
            let folders = matches!(kind, Kind::Folder);
            let mut request = SelectedFiles::open_file()
                .identifier(parent)
                .connection(Some(connection))
                .title(if folders {
                    tr("choose-a-folder")
                } else {
                    tr("open-image")
                })
                .modal(true)
                .directory(folders)
                .current_folder::<&Path>(path)?;
            if !folders {
                let filter = crate::image_formats::extensions()
                    .into_iter()
                    .fold(FileFilter::new(tr("images")), |filter, extension| {
                        filter.glob(&extension_glob(&extension))
                    });
                request = request.filter(filter);
            }
            request.send().await?
        }
        Kind::CropCopy => {
            let source = path.ok_or_else(|| anyhow::anyhow!("missing crop source"))?;
            let (extension, name) = crop_copy_name(source)?;
            SelectedFiles::save_file()
                .identifier(parent)
                .connection(Some(connection))
                .title(tr("save-cropped-copy"))
                .modal(true)
                .filter(FileFilter::new(tr("same-image-format")).glob(&extension_glob(extension)))
                .current_folder::<&Path>(source.parent())?
                .current_name(name.as_str())
                .send()
                .await?
        }
    };
    match request.response() {
        Ok(files) => Ok(files
            .uris()
            .first()
            .and_then(|uri| gio::File::for_uri(uri.as_str()).path())),
        Err(ashpd::Error::Response(ashpd::desktop::ResponseError::Cancelled)) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod extension_filter_tests {
    use super::extension_glob;

    #[test]
    fn portal_globs_match_extension_case_variants() {
        assert_eq!(extension_glob("JpG"), "*.[jJ][pP][gG]");
        assert_eq!(extension_glob("av1"), "*.[aA][vV]1");
        assert_eq!(extension_glob("p[g]"), r"*.[pP]\[[gG]\]");
    }
}
