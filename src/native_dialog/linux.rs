use super::{choose_crop_destination, dialog, run_dialog, tr};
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

pub(super) fn select(kind: Kind, path: Option<&Path>) -> anyhow::Result<Option<PathBuf>> {
    anyhow::ensure!(super::available(), tr("system-file-dialog-unavailable"));
    run_dialog(|| {
        select_in_helper(kind, path).map_err(|error| {
            crate::support_log::record(crate::support_log::Level::Warn, "Files", || {
                format!("Linux file picker failed: {:?}", error.kind())
            });
            anyhow::anyhow!(tr("system-file-dialog-unavailable"))
        })
    })
}

fn select_in_helper(kind: Kind, path: Option<&Path>) -> io::Result<Option<PathBuf>> {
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
    io::stdin().lock().read_until(0, &mut path)?;
    anyhow::ensure!(path.pop() == Some(0), "incomplete picker request");
    // EOF means the viewer exited without running shutdown, for example on a
    // crash. Close Zenity too; the helper's private process group owns it.
    std::thread::Builder::new()
        .name("picker-owner".into())
        .spawn(|| {
            let _ = io::stdin().read(&mut [0]);
            unsafe { libc::kill(0, libc::SIGKILL) };
        })?;
    let path = (!path.is_empty()).then(|| PathBuf::from(OsString::from_vec(path)));
    let selected = match operation.to_str() {
        Some("image") => dialog(tr("open-image"), path)
            .add_filter(tr("images"), crate::files::EXTENSIONS)
            .pick_file(),
        Some("folder") => dialog(tr("choose-a-folder"), path).pick_folder(),
        Some("crop") => {
            choose_crop_destination(&path.ok_or_else(|| anyhow::anyhow!("missing crop source"))?)?
        }
        _ => anyhow::bail!("invalid picker operation"),
    };
    // Empty output is cancellation; raw bytes preserve paths that are not UTF-8.
    if let Some(path) = selected {
        io::stdout().write_all(path.as_os_str().as_bytes())?;
    }
    Ok(())
}
