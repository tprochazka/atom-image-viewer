//! Receive local file drops on the existing Wayland event queue.
use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{self, Read};
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use sctk::reexports::calloop::{channel, LoopHandle};
use sctk::reexports::client::backend::ObjectId;
use sctk::reexports::client::globals::GlobalList;
use sctk::reexports::client::protocol::{
    wl_data_device::{self, WlDataDevice},
    wl_data_device_manager::{self, DndAction, WlDataDeviceManager},
    wl_data_offer::{self, WlDataOffer},
    wl_seat::WlSeat,
};
use sctk::reexports::client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};

use super::{make_wid, state::WinitState, WindowId};
use crate::event::WindowEvent;

const FILES: &str = "text/uri-list";
const BYTE_LIMIT: usize = 1024 * 1024;
const READ_TIMEOUT: Duration = Duration::from_secs(2);

pub(super) struct FileDropState {
    manager: WlDataDeviceManager,
    devices: HashMap<ObjectId, WlDataDevice>,
    completed: channel::Sender<(Drag, Vec<PathBuf>)>,
    receiving: bool,
}

impl FileDropState {
    pub(super) fn new(
        globals: &GlobalList,
        queue: &QueueHandle<WinitState>,
        loop_handle: &LoopHandle<'static, WinitState>,
        seats: impl Iterator<Item = WlSeat>,
    ) -> Option<Self> {
        // Version 3 is needed to negotiate copy-only and acknowledge completion.
        let manager = globals.bind(queue, 3..=3, ()).ok()?;
        let (completed, receiver) = channel::channel::<(Drag, Vec<PathBuf>)>();
        loop_handle
            .insert_source(receiver, |event, (), state| {
                if let channel::Event::Msg((drag, paths)) = event {
                    if let Some(drop_state) = &mut state.file_drop {
                        drop_state.receiving = false;
                    }
                    if !paths.is_empty() && state.windows.get_mut().contains_key(&drag.window) {
                        drag.offer.finish();
                    state.dispatched_events = true;
                        for path in paths {
                            state
                                .events_sink
                                .push_window_event(WindowEvent::DroppedFile(path), drag.window);
                        }
                    }
                    drag.offer.destroy();
                }
            })
            .ok()?;
        let mut state = Self {
            manager,
            devices: HashMap::new(),
            completed,
            receiving: false,
        };
        for seat in seats {
            state.add_seat(queue, &seat);
        }
        Some(state)
    }

    pub(super) fn add_seat(&mut self, queue: &QueueHandle<WinitState>, seat: &WlSeat) {
        self.devices.entry(seat.id()).or_insert_with(|| {
            self.manager
                .get_data_device(seat, queue, DeviceData::default())
        });
    }

    pub(super) fn remove_seat(&mut self, seat: &WlSeat) {
        if let Some(device) = self.devices.remove(&seat.id()) {
            if let Some(data) = device.data::<DeviceData>() {
                data.clear_drag();
            }
            device.release();
        }
    }

    fn receive(&mut self, drag: Drag) -> io::Result<()> {
        let (read, write) = UnixStream::pair()?;
        drag.offer.receive(FILES.into(), write.as_fd());
        let completed = self.completed.clone();
        let worker_drag = drag.clone();
        std::thread::Builder::new()
            .name("wayland-file-drop".into())
            .spawn(move || {
                // A source can stop writing or send an unbounded payload. The UI only
                // gets notified after a bounded read of the entire transfer.
                let paths = read_offer(read).unwrap_or_default();
                let _ = completed.send((worker_drag, paths));
            })?;
        self.receiving = true;
        Ok(())
    }
}

#[derive(Clone)]
struct Drag {
    window: WindowId,
    offer: WlDataOffer,
}

#[derive(Default)]
struct DeviceData(Mutex<Option<Drag>>);

impl DeviceData {
    fn take_drag(&self) -> Option<Drag> {
        self.0.lock().unwrap().take()
    }

    fn clear_drag(&self) {
        if let Some(drag) = self.take_drag() {
            drag.offer.destroy();
        }
    }
}

#[derive(Default)]
struct OfferData {
    files: AtomicBool,
    copied: AtomicBool,
}

impl Dispatch<WlDataDeviceManager, ()> for WinitState {
    fn event(
        _: &mut Self,
        _: &WlDataDeviceManager,
        _: wl_data_device_manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlDataDevice, DeviceData> for WinitState {
    sctk::reexports::client::event_created_child!(Self, WlDataDevice, [
        0 => (WlDataOffer, OfferData::default())
    ]);

    fn event(
        state: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        data: &DeviceData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::Enter {
                serial,
                surface,
                id: Some(offer),
                ..
            } => {
                data.clear_drag();
                let window = make_wid(&surface);
                let accept = state.windows.get_mut().contains_key(&window)
                    && state
                        .file_drop
                        .as_ref()
                        .is_some_and(|state| !state.receiving)
                    && offer
                        .data::<OfferData>()
                        .is_some_and(|offer| offer.files.load(Ordering::Relaxed));
                if accept {
                    offer.accept(serial, Some(FILES.into()));
                    offer.set_actions(DndAction::Copy, DndAction::Copy);
                    *data.0.lock().unwrap() = Some(Drag { window, offer });
                } else {
                    offer.accept(serial, None);
                    offer.destroy();
                }
            }
            wl_data_device::Event::Drop => {
                let Some(drag) = data.take_drag() else { return };
                let copy = drag
                    .offer
                    .data::<OfferData>()
                    .is_some_and(|offer| offer.copied.load(Ordering::Relaxed));
                if copy
                    && state.file_drop.as_mut().is_some_and(|state| {
                        !state.receiving && state.receive(drag.clone()).is_ok()
                    })
                {
                    return;
                }
                drag.offer.destroy();
            }
            wl_data_device::Event::Leave => data.clear_drag(),
            // The application owns its clipboard separately. Release ordinary
            // selection offers without reading them.
            wl_data_device::Event::Selection { id: Some(offer) } => offer.destroy(),
            _ => (),
        }
    }
}

impl Dispatch<WlDataOffer, OfferData> for WinitState {
    fn event(
        _: &mut Self,
        _: &WlDataOffer,
        event: wl_data_offer::Event,
        data: &OfferData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_offer::Event::Offer { mime_type } if mime_type == FILES => {
                data.files.store(true, Ordering::Relaxed);
            }
            wl_data_offer::Event::Action { dnd_action } => {
                data.copied.store(
                    dnd_action == WEnum::Value(DndAction::Copy),
                    Ordering::Relaxed,
                );
            }
            _ => (),
        }
    }
}

fn read_offer(mut read: UnixStream) -> io::Result<Vec<PathBuf>> {
    let deadline = Instant::now() + READ_TIMEOUT;
    let mut bytes = Vec::new();
    let mut buffer = [0; 8192];
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        read.set_read_timeout(Some(remaining))?;
        let size = read.read(&mut buffer)?;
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
    bytes
        .split(|byte| *byte == b'\n')
        .filter_map(local_path)
        .take(4096)
        .collect()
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
    fn read_waits_for_eof_and_rejects_an_oversized_transfer() {
        use std::io::Write;
        let (reader, mut writer) = UnixStream::pair().unwrap();
        let source = std::thread::spawn(move || writer.write_all(&vec![b'a'; BYTE_LIMIT + 1]));
        assert_eq!(
            read_offer(reader).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        let _ = source.join().unwrap();
    }
}
