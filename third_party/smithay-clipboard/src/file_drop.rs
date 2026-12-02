// The bounded URI parser was adapted from the application's Apache-2.0
// Wayland patch to winit. Its license is in third_party/winit/LICENSE.
use std::ffi::OsString;
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use sctk::data_device_manager::data_offer::DragOffer;
use sctk::reexports::client::{Connection, Proxy};

pub(crate) const MIME: &str = "text/uri-list";
const BYTE_LIMIT: usize = 1024 * 1024;
const READ_TIMEOUT: Duration = Duration::from_secs(2);

pub(crate) type Handler = Arc<dyn Fn(usize, Vec<PathBuf>) + Send + Sync>;

#[derive(Default)]
pub(crate) struct FileDrops {
    pub(crate) handler: Option<Handler>,
    transfer: Option<JoinHandle<()>>,
}

impl FileDrops {
    pub(crate) fn accepts(&self, offer: &DragOffer) -> bool {
        self.handler.is_some()
            && self.transfer.as_ref().is_none_or(JoinHandle::is_finished)
            && offer.inner().version() >= 3
            && offer.with_mime_types(|types| types.iter().any(|mime| mime == MIME))
    }

    pub(crate) fn receive(&mut self, connection: &Connection, offer: DragOffer) -> io::Result<()> {
        let handler = self.handler.clone().ok_or_else(|| io::Error::other("no drop handler"))?;
        let pipe = offer.receive(MIME.into())?;
        let connection = connection.clone();
        let transfer =
            std::thread::Builder::new().name("wayland-file-drop".into()).spawn(move || {
                let paths = read_offer(pipe).unwrap_or_default();
                if !paths.is_empty() && offer.surface.is_alive() && offer.inner().is_alive() {
                    offer.finish();
                    handler(offer.surface.id().as_ptr() as usize, paths);
                }
                if offer.inner().is_alive() {
                    offer.destroy();
                }
                let _ = connection.flush();
            })?;
        if let Some(previous) = self.transfer.replace(transfer) {
            let _ = previous.join();
        }
        Ok(())
    }
}

impl Drop for FileDrops {
    fn drop(&mut self) {
        // The Wayland display is borrowed. Wait for the bounded transfer
        // before its surface and connection can be released by winit.
        if let Some(transfer) = self.transfer.take() {
            let _ = transfer.join();
        }
    }
}

fn read_offer(mut pipe: impl Read + AsRawFd) -> io::Result<Vec<PathBuf>> {
    let deadline = Instant::now() + READ_TIMEOUT;
    let mut bytes = Vec::new();
    let mut buffer = [0; 8192];
    let mut fd = libc::pollfd { fd: pipe.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        // Only this worker owns the read pipe. poll bounds waits even when the
        // source keeps the transfer open without sending any more data.
        let ready = unsafe { libc::poll(&mut fd, 1, remaining.as_millis().max(1) as i32) };
        if ready == 0 {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if ready < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        let size = pipe.read(&mut buffer)?;
        if size == 0 {
            return Ok(local_paths(&bytes));
        }
        if size > BYTE_LIMIT - bytes.len() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        bytes.extend_from_slice(&buffer[..size]);
    }
}

fn local_paths(bytes: &[u8]) -> Vec<PathBuf> {
    bytes.split(|byte| *byte == b'\n').filter_map(local_path).take(4096).collect()
}

fn local_path(line: &[u8]) -> Option<PathBuf> {
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    let path = line.strip_prefix(b"file:")?;
    let path = if let Some(host_path) = path.strip_prefix(b"//") {
        let separator = host_path.iter().position(|byte| *byte == b'/')?;
        let (host, path) = host_path.split_at(separator);
        if !host.is_empty() && !host.eq_ignore_ascii_case(b"localhost") {
            return None;
        }
        path
    } else {
        path
    };
    if !path.starts_with(b"/") || path.contains(&b'?') || path.contains(&b'#') {
        return None;
    }
    for (index, _) in path.iter().enumerate().filter(|(_, byte)| **byte == b'%') {
        if !path
            .get(index + 1..index + 3)
            .is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit))
        {
            return None;
        }
    }
    let decoded: Vec<_> = percent_encoding::percent_decode(path).collect();
    if decoded.contains(&0) {
        return None;
    }
    Some(PathBuf::from(OsString::from_vec(decoded)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write, os::unix::net::UnixStream};

    #[test]
    fn only_valid_local_file_uris_become_absolute_paths() {
        let list = b"# picture\r\nfile:///tmp/%C5%BE%20%23.png\r\nfile://localhost/tmp/folder/\nfile:/tmp/%FF\nfile://server/path\nhttps://server/path\nfile:relative\nfile:///tmp/%00\nfile:///tmp/bad%6x\nfile:///tmp/bad#fragment\n";
        let paths = local_paths(list);
        assert_eq!(
            paths,
            [
                PathBuf::from("/tmp/ž #.png"),
                PathBuf::from("/tmp/folder/"),
                PathBuf::from(OsString::from_vec(b"/tmp/\xff".to_vec())),
            ]
        );
    }

    #[test]
    fn incoming_drop_rejects_an_oversized_transfer() {
        let (reader, mut writer) = UnixStream::pair().unwrap();
        let source = std::thread::spawn(move || writer.write_all(&vec![b'a'; BYTE_LIMIT + 1]));
        assert_eq!(read_offer(reader).unwrap_err().kind(), io::ErrorKind::InvalidData);
        let _ = source.join().unwrap();
    }
}
