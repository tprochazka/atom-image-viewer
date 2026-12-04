use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::mem;
use std::os::unix::io::{AsRawFd, RawFd};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;

use sctk::data_device_manager::data_device::{DataDevice, DataDeviceData, DataDeviceHandler};
use sctk::data_device_manager::data_offer::{DataOfferError, DataOfferHandler, DragOffer};
use sctk::data_device_manager::data_source::{CopyPasteSource, DataSourceHandler};
use sctk::data_device_manager::{DataDeviceManagerState, WritePipe};
use sctk::primary_selection::PrimarySelectionManagerState;
use sctk::primary_selection::device::{PrimarySelectionDevice, PrimarySelectionDeviceHandler};
use sctk::primary_selection::selection::{PrimarySelectionSource, PrimarySelectionSourceHandler};
use sctk::registry::{ProvidesRegistryState, RegistryState};
use sctk::seat::pointer::{PointerData, PointerEvent, PointerEventKind, PointerHandler};
use sctk::seat::{Capability, SeatHandler, SeatState};
use sctk::{
    delegate_data_device, delegate_pointer, delegate_primary_selection, delegate_registry,
    delegate_seat, registry_handlers,
};

use sctk::reexports::calloop::{LoopHandle, PostAction};
use sctk::reexports::client::globals::GlobalList;
use sctk::reexports::client::protocol::wl_callback::WlCallback;
use sctk::reexports::client::protocol::wl_data_device::WlDataDevice;
use sctk::reexports::client::protocol::wl_data_device_manager::DndAction;
use sctk::reexports::client::protocol::wl_data_source::WlDataSource;
use sctk::reexports::client::protocol::wl_keyboard::WlKeyboard;
use sctk::reexports::client::protocol::wl_pointer::WlPointer;
use sctk::reexports::client::protocol::wl_seat::WlSeat;
use sctk::reexports::client::protocol::wl_surface::WlSurface;
use sctk::reexports::client::{Connection, Dispatch, Proxy, QueueHandle};
use sctk::reexports::protocols::wp::primary_selection::zv1::client::{
    zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1,
    zwp_primary_selection_source_v1::ZwpPrimarySelectionSourceV1,
};
use wayland_backend::client::ObjectId;

use crate::mime::{ALLOWED_MIME_TYPES, MimeType, normalize_to_lf};

type SelectionFormats = Vec<(&'static str, Rc<[u8]>)>;

// Limit unresolved submissions on a seat that changes focus before every round trip.
const MAX_PENDING_SOURCES: usize = 8;
static NEXT_SELECTION: AtomicU64 = AtomicU64::new(1);

struct DataSource {
    source: CopyPasteSource,
    formats: SelectionFormats,
    seat: ObjectId,
    serial: u64,
    marker: String,
}

struct SelectionSync {
    seat: ObjectId,
    serial: u64,
}

#[derive(Debug, Default)]
enum ObservedSelection {
    #[default]
    Unknown,
    External,
    Own(u64),
}

pub struct State {
    pub primary_selection_manager_state: Option<PrimarySelectionManagerState>,
    pub data_device_manager_state: Option<DataDeviceManagerState>,
    pub reply_tx: Sender<Result<String>>,
    pub exit: bool,
    pub(crate) file_drops: crate::file_drop::FileDrops,

    registry_state: RegistryState,
    seat_state: SeatState,

    seats: HashMap<ObjectId, ClipboardSeatState>,
    /// The latest seat which got an event.
    latest_seat: Option<ObjectId>,

    loop_handle: LoopHandle<'static, Self>,
    queue_handle: QueueHandle<Self>,

    primary_sources: Vec<PrimarySelectionSource>,
    primary_selection_content: Rc<[u8]>,

    data_sources: Vec<DataSource>,
    retention_probe_publications: u64,
    retention_probe_cancellations: u64,
    pause_probe_used: bool,
}

impl State {
    #[must_use]
    pub fn new(
        globals: &GlobalList,
        queue_handle: &QueueHandle<Self>,
        loop_handle: LoopHandle<'static, Self>,
        reply_tx: Sender<Result<String>>,
    ) -> Option<Self> {
        // NOTE: while it's mutable, it's not part of the hash compute.
        #[allow(clippy::mutable_key_type)]
        let mut seats = HashMap::new();

        let data_device_manager_state = DataDeviceManagerState::bind(globals, queue_handle).ok();
        let primary_selection_manager_state =
            PrimarySelectionManagerState::bind(globals, queue_handle).ok();

        // When both globals are not available nothing could be done.
        if data_device_manager_state.is_none() && primary_selection_manager_state.is_none() {
            return None;
        }

        let seat_state = SeatState::new(globals, queue_handle);
        for seat in seat_state.seats() {
            seats.insert(seat.id(), Default::default());
        }

        Some(Self {
            registry_state: RegistryState::new(globals),
            primary_selection_content: Rc::from([]),
            queue_handle: queue_handle.clone(),
            primary_selection_manager_state,
            primary_sources: Vec::new(),
            data_device_manager_state,
            data_sources: Vec::new(),
            retention_probe_publications: 0,
            retention_probe_cancellations: 0,
            pause_probe_used: false,
            latest_seat: None,
            loop_handle,
            exit: false,
            file_drops: Default::default(),
            seat_state,
            reply_tx,
            seats,
        })
    }

    /// Store selection for the given target.
    ///
    /// Selection source is only created when `Some(())` is returned.
    pub fn store_selection(&mut self, ty: SelectionTarget, contents: String) -> Option<()> {
        let contents: Rc<[u8]> = Rc::from(contents.into_bytes());
        if matches!(ty, SelectionTarget::Clipboard) {
            return self.store_formats(
                ALLOWED_MIME_TYPES.iter().map(|&mime| (mime, Rc::clone(&contents))).collect(),
            );
        }
        let seat = self.seats.get(self.latest_seat.as_ref()?)?;
        if !seat.has_focus {
            return None;
        }
        let manager = self.primary_selection_manager_state.as_ref()?;
        let device = seat.primary_device.as_ref()?;
        self.primary_selection_content = contents;
        let source = manager.create_selection_source(&self.queue_handle, ALLOWED_MIME_TYPES.iter());
        source.set_selection(device, seat.latest_serial);
        self.primary_sources.push(source);
        Some(())
    }

    pub(crate) fn store_formats(&mut self, formats: SelectionFormats) -> Option<()> {
        let seat_id = self.latest_seat.as_ref()?;
        let seat = self.seats.get(seat_id)?;
        if !seat.has_focus
            || formats.is_empty()
            || self.data_sources.iter().filter(|source| &source.seat == seat_id).count()
                >= MAX_PENDING_SOURCES
        {
            return None;
        }
        let device = seat.data_device.as_ref()?;
        let connection = Connection::from_backend(device.inner().backend().upgrade()?);
        let manager = self.data_device_manager_state.as_ref()?;
        let serial = NEXT_SELECTION.fetch_add(1, Ordering::Relaxed);
        // The core protocol has no acknowledgement for set_selection. An extra
        // MIME type identifies our own offer in the compositor's selection event.
        let marker =
            format!("application/x-atomviewer-wayland-selection-{}-{serial}", std::process::id());
        let mime_types =
            formats.iter().map(|(mime, _)| *mime).chain(std::iter::once(marker.as_str()));
        let source = manager.create_copy_paste_source(&self.queue_handle, mime_types);
        Self::pause_for_selection_probe(&mut self.pause_probe_used);
        source.set_selection(device, seat.latest_serial);
        self.data_sources.push(DataSource {
            source,
            formats,
            seat: seat_id.clone(),
            serial,
            marker,
        });
        // Keep earlier payloads available until the compositor has processed this request.
        connection
            .display()
            .sync(&self.queue_handle, SelectionSync { seat: seat_id.clone(), serial });
        self.retention_probe_publications += 1;
        self.write_retention_probe();
        Some(())
    }

    fn retire_inactive_sources(&mut self, seat_id: &ObjectId) {
        let Some(seat) = self.seats.get(seat_id) else {
            return;
        };
        let current = match seat.selection {
            ObservedSelection::Unknown => return,
            ObservedSelection::External => None,
            ObservedSelection::Own(serial) => Some(serial),
        };
        // Writes that have already started own an Rc independently of the source.
        self.data_sources.retain(|source| {
            &source.seat != seat_id
                || source.serial > seat.synced_selection
                || Some(source.serial) == current
        });
        self.write_retention_probe();
    }

    // Test-only scheduling hook. A normal UI copy requests one bounded pause
    // before set_selection; no serials or clipboard contents are synthesized.
    fn pause_for_selection_probe(pause_used: &mut bool) {
        if *pause_used {
            return;
        }
        let Ok(directory) = std::env::var("ATOMIMAGEVIEWER_SMITHAY_PAUSE_SELECTION") else {
            return;
        };
        let directory = std::path::Path::new(&directory);
        let request = directory.join("request");
        if !request.is_file() {
            return;
        }
        *pause_used = true;
        let reached = directory.join("reached");
        let resume = directory.join("resume");
        if std::fs::write(&reached, b"ready").is_err() {
            return;
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
        while !resume.is_file() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let _ = std::fs::write(directory.join("resumed"), resume.is_file().to_string());
    }

    // Test-only observation hook used by the isolated Wayland smoke test.
    // The opt-in file contains sizes and counts only, never clipboard bytes.
    fn write_retention_probe(&self) {
        let Ok(path) = std::env::var("ATOMIMAGEVIEWER_SMITHAY_RETENTION_PROBE") else {
            return;
        };
        let mut payloads = HashSet::new();
        let payload_bytes: usize = self
            .data_sources
            .iter()
            .flat_map(|source| source.formats.iter())
            .filter(|(_, payload)| payloads.insert(Rc::as_ptr(payload)))
            .map(|(_, payload)| payload.len())
            .sum();
        let snapshot = format!(
            "{{\"retained_sources\":{retained_sources},\"retained_payload_bytes\":{retained_payload_bytes},\"publications\":{publications},\"cancellations\":{cancellations}}}\n",
            retained_sources = self.data_sources.len(),
            retained_payload_bytes = payload_bytes,
            publications = self.retention_probe_publications,
            cancellations = self.retention_probe_cancellations,
        );
        let _ = std::fs::write(path, snapshot);
    }

    fn accept_file_drop(&self, device: &WlDataDevice) {
        if let Some(offer) = device.data::<DataDeviceData>().and_then(|data| data.drag_offer()) {
            if self.file_drops.accepts(&offer) {
                offer.accept_mime_type(offer.serial, Some(crate::file_drop::MIME.into()));
                offer.set_actions(DndAction::Copy, DndAction::Copy);
            }
        }
    }

    /// Load selection for the given target.
    pub fn load_selection(&mut self, ty: SelectionTarget) -> Result<()> {
        let latest = self
            .latest_seat
            .as_ref()
            .ok_or_else(|| Error::other("no events received on any seat"))?;
        let seat = self.seats.get_mut(latest).ok_or_else(|| Error::other("active seat lost"))?;

        if !seat.has_focus {
            return Err(Error::other("client doesn't have focus"));
        }

        let (read_pipe, mime_type) = match ty {
            SelectionTarget::Clipboard => {
                let selection = seat
                    .data_device
                    .as_ref()
                    .and_then(|data| data.data().selection_offer())
                    .ok_or_else(|| Error::other("selection is empty"))?;

                let mime_type =
                    selection.with_mime_types(MimeType::find_allowed).ok_or_else(|| {
                        Error::new(ErrorKind::NotFound, "supported mime-type is not found")
                    })?;

                (
                    selection.receive(mime_type.to_string()).map_err(|err| match err {
                        DataOfferError::InvalidReceive => Error::other("offer is not ready yet"),
                        DataOfferError::Io(err) => err,
                    })?,
                    mime_type,
                )
            },
            SelectionTarget::Primary => {
                let selection = seat
                    .primary_device
                    .as_ref()
                    .and_then(|data| data.data().selection_offer())
                    .ok_or_else(|| Error::other("selection is empty"))?;

                let mime_type =
                    selection.with_mime_types(MimeType::find_allowed).ok_or_else(|| {
                        Error::new(ErrorKind::NotFound, "supported mime-type is not found")
                    })?;

                (selection.receive(mime_type.to_string())?, mime_type)
            },
        };

        // Mark FD as non-blocking so we won't block ourselves.
        set_non_blocking(read_pipe.as_raw_fd())?;

        let mut reader_buffer = [0; 4096];
        let mut content = Vec::new();
        let _ = self.loop_handle.insert_source(read_pipe, move |_, file, state| {
            let file = unsafe { file.get_mut() };
            loop {
                match file.read(&mut reader_buffer) {
                    Ok(0) => {
                        let utf8 = String::from_utf8_lossy(&content);
                        let content = match utf8 {
                            Cow::Borrowed(_) => {
                                // Don't clone the read data.
                                let mut to_send = Vec::new();
                                mem::swap(&mut content, &mut to_send);
                                String::from_utf8(to_send).unwrap()
                            },
                            Cow::Owned(content) => content,
                        };

                        // Post-process the content according to mime type.
                        let content = match mime_type {
                            MimeType::TextPlainUtf8 | MimeType::TextPlain => {
                                normalize_to_lf(content)
                            },
                            MimeType::Utf8String => content,
                        };

                        let _ = state.reply_tx.send(Ok(content));
                        break PostAction::Remove;
                    },
                    Ok(n) => content.extend_from_slice(&reader_buffer[..n]),
                    Err(err) if err.kind() == ErrorKind::WouldBlock => break PostAction::Continue,
                    Err(err) => {
                        let _ = state.reply_tx.send(Err(err));
                        break PostAction::Remove;
                    },
                };
            }
        });

        Ok(())
    }

    fn write_contents(&self, write_pipe: WritePipe, contents: Rc<[u8]>) {
        // Mark FD as non-blocking so we won't block ourselves.
        if set_non_blocking(write_pipe.as_raw_fd()).is_err() {
            return;
        }

        let mut written = 0;
        let _ = self.loop_handle.insert_source(write_pipe, move |_, file, _| {
            let file = unsafe { file.get_mut() };
            loop {
                match file.write(&contents[written..]) {
                    Ok(n) if written + n == contents.len() => {
                        written += n;
                        break PostAction::Remove;
                    },
                    Ok(n) => written += n,
                    Err(err) if err.kind() == ErrorKind::WouldBlock => break PostAction::Continue,
                    Err(_) => break PostAction::Remove,
                }
            }
        });
    }
}

impl SeatHandler for State {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, seat: WlSeat) {
        self.seats.insert(seat.id(), Default::default());
    }

    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: WlSeat,
        capability: Capability,
    ) {
        let seat_state = self.seats.get_mut(&seat.id()).unwrap();

        match capability {
            Capability::Keyboard => {
                seat_state.keyboard = Some(seat.get_keyboard(qh, seat.id()));

                // Selection sources are tied to the keyboard, so add/remove decives
                // when we gain/loss capability.

                if seat_state.data_device.is_none() && self.data_device_manager_state.is_some() {
                    seat_state.data_device = self
                        .data_device_manager_state
                        .as_ref()
                        .map(|mgr| mgr.get_data_device(qh, &seat));
                }

                if seat_state.primary_device.is_none()
                    && self.primary_selection_manager_state.is_some()
                {
                    seat_state.primary_device = self
                        .primary_selection_manager_state
                        .as_ref()
                        .map(|mgr| mgr.get_selection_device(qh, &seat));
                }
            },
            Capability::Pointer => {
                seat_state.pointer = self.seat_state.get_pointer(qh, &seat).ok();
            },
            _ => (),
        }
    }

    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        seat: WlSeat,
        capability: Capability,
    ) {
        let seat_state = self.seats.get_mut(&seat.id()).unwrap();
        match capability {
            Capability::Keyboard => {
                seat_state.data_device = None;
                seat_state.primary_device = None;

                if let Some(keyboard) = seat_state.keyboard.take() {
                    if keyboard.version() >= 3 {
                        keyboard.release()
                    }
                }
            },
            Capability::Pointer => {
                if let Some(pointer) = seat_state.pointer.take() {
                    if pointer.version() >= 3 {
                        pointer.release()
                    }
                }
            },
            _ => (),
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, seat: WlSeat) {
        let seat_id = seat.id();
        self.seats.remove(&seat_id);
        self.data_sources.retain(|source| source.seat != seat_id);
    }
}

impl PointerHandler for State {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        pointer: &WlPointer,
        events: &[PointerEvent],
    ) {
        let seat = pointer.data::<PointerData>().unwrap().seat();
        let seat_id = seat.id();
        let seat_state = match self.seats.get_mut(&seat_id) {
            Some(seat_state) => seat_state,
            None => return,
        };

        let mut updated_serial = false;
        for event in events {
            match event.kind {
                PointerEventKind::Press { serial, .. }
                | PointerEventKind::Release { serial, .. } => {
                    updated_serial = true;
                    seat_state.latest_serial = serial;
                },
                _ => (),
            }
        }

        // Only update the seat we're using when the serial got updated.
        if updated_serial {
            self.latest_seat = Some(seat_id);
        }
    }
}

impl DataDeviceHandler for State {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        device: &WlDataDevice,
        _: f64,
        _: f64,
        _: &WlSurface,
    ) {
        // Mutter can send drag events only to the selection device when a
        // client registers multiple devices for the same seat.
        self.accept_file_drop(device);
    }

    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {}

    fn motion(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        device: &WlDataDevice,
        _: f64,
        _: f64,
    ) {
        // Refresh acceptance as the pointer moves. A source leaving its own
        // GTK view can still send updates for the preceding target.
        self.accept_file_drop(device);
    }

    fn drop_performed(
        &mut self,
        connection: &Connection,
        _: &QueueHandle<Self>,
        device: &WlDataDevice,
    ) {
        if let Some(offer) = device.data::<DataDeviceData>().and_then(|data| data.drag_offer()) {
            if offer.selected_action == DndAction::Copy
                && self.file_drops.accepts(&offer)
                && self.file_drops.receive(connection, offer.clone()).is_ok()
            {
                return;
            }
            offer.destroy();
        }
    }

    fn selection(&mut self, _: &Connection, _: &QueueHandle<Self>, device: &WlDataDevice) {
        let Some(data) = device.data::<DataDeviceData>() else {
            return;
        };
        let seat_id = data.seat().id();
        let Some(seat) = self.seats.get_mut(&seat_id) else {
            return;
        };
        let source = data.selection_offer().and_then(|offer| {
            offer.with_mime_types(|types| {
                self.data_sources
                    .iter()
                    .find(|source| source.seat == seat_id && types.contains(&source.marker))
                    .map(|source| source.serial)
            })
        });
        seat.selection = source.map_or(ObservedSelection::External, ObservedSelection::Own);
        self.retire_inactive_sources(&seat_id);
    }
}

impl Dispatch<WlCallback, SelectionSync> for State {
    fn event(
        state: &mut State,
        _: &WlCallback,
        _: <WlCallback as Proxy>::Event,
        sync: &SelectionSync,
        _: &Connection,
        _: &QueueHandle<State>,
    ) {
        if let Some(seat) = state.seats.get_mut(&sync.seat) {
            seat.synced_selection = sync.serial;
            state.retire_inactive_sources(&sync.seat);
        }
    }
}

impl DataSourceHandler for State {
    fn send_request(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        source: &WlDataSource,
        mime: String,
        write_pipe: WritePipe,
    ) {
        if let Some(contents) = self
            .data_sources
            .iter()
            .find(|data| data.source.inner() == source)
            .and_then(|data| data.formats.iter().find(|(format, _)| *format == mime))
            .map(|(_, contents)| Rc::clone(contents))
        {
            self.write_contents(write_pipe, contents);
        }
    }

    fn cancelled(&mut self, _: &Connection, _: &QueueHandle<Self>, deleted: &WlDataSource) {
        self.data_sources.retain(|data| data.source.inner() != deleted);
        self.retention_probe_cancellations += 1;
        self.write_retention_probe();
    }

    fn accept_mime(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlDataSource,
        _: Option<String>,
    ) {
    }

    fn dnd_dropped(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}

    fn action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: DndAction) {}

    fn dnd_finished(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}
}

impl DataOfferHandler for State {
    fn source_actions(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &mut DragOffer,
        _: DndAction,
    ) {
    }

    fn selected_action(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &mut DragOffer,
        _: DndAction,
    ) {
    }
}

impl ProvidesRegistryState for State {
    registry_handlers![SeatState];

    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
}

impl PrimarySelectionDeviceHandler for State {
    fn selection(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &ZwpPrimarySelectionDeviceV1,
    ) {
    }
}

impl PrimarySelectionSourceHandler for State {
    fn send_request(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &ZwpPrimarySelectionSourceV1,
        mime: String,
        write_pipe: WritePipe,
    ) {
        if MimeType::find_allowed(&[mime]).is_some() {
            self.write_contents(write_pipe, Rc::clone(&self.primary_selection_content));
        }
    }

    fn cancelled(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        deleted: &ZwpPrimarySelectionSourceV1,
    ) {
        self.primary_sources.retain(|source| source.inner() != deleted)
    }
}

impl Dispatch<WlKeyboard, ObjectId, State> for State {
    fn event(
        state: &mut State,
        _: &WlKeyboard,
        event: <WlKeyboard as sctk::reexports::client::Proxy>::Event,
        data: &ObjectId,
        _: &Connection,
        _: &QueueHandle<State>,
    ) {
        use sctk::reexports::client::protocol::wl_keyboard::Event as WlKeyboardEvent;
        let seat_state = match state.seats.get_mut(data) {
            Some(seat_state) => seat_state,
            None => return,
        };
        match event {
            WlKeyboardEvent::Key { serial, .. } | WlKeyboardEvent::Modifiers { serial, .. } => {
                seat_state.latest_serial = serial;
                state.latest_seat = Some(data.clone());
            },
            // NOTE both selections rely on keyboard focus.
            WlKeyboardEvent::Enter { serial, .. } => {
                seat_state.latest_serial = serial;
                seat_state.has_focus = true;
            },
            WlKeyboardEvent::Leave { .. } => {
                seat_state.latest_serial = 0;
                seat_state.has_focus = false;
                seat_state.selection = ObservedSelection::Unknown;
            },
            _ => (),
        }
    }
}

delegate_seat!(State);
delegate_pointer!(State);
delegate_data_device!(State);
delegate_primary_selection!(State);
delegate_registry!(State);

#[derive(Debug, Clone, Copy)]
pub enum SelectionTarget {
    /// The target is clipboard selection.
    Clipboard,
    /// The target is primary selection.
    Primary,
}

#[derive(Debug, Default)]
struct ClipboardSeatState {
    keyboard: Option<WlKeyboard>,
    pointer: Option<WlPointer>,
    data_device: Option<DataDevice>,
    primary_device: Option<PrimarySelectionDevice>,
    has_focus: bool,
    selection: ObservedSelection,
    synced_selection: u64,

    /// The latest serial used to set the selection content.
    latest_serial: u32,
}

impl Drop for ClipboardSeatState {
    fn drop(&mut self) {
        if let Some(keyboard) = self.keyboard.take() {
            if keyboard.version() >= 3 {
                keyboard.release();
            }
        }

        if let Some(pointer) = self.pointer.take() {
            if pointer.version() >= 3 {
                pointer.release();
            }
        }
    }
}

fn set_non_blocking(raw_fd: RawFd) -> std::io::Result<()> {
    let flags = unsafe { libc::fcntl(raw_fd, libc::F_GETFL) };

    if flags < 0 {
        return Err(std::io::Error::last_os_error());
    }

    let result = unsafe { libc::fcntl(raw_fd, libc::F_SETFL, flags | libc::O_NONBLOCK) };
    if result < 0 {
        return Err(std::io::Error::last_os_error());
    }

    Ok(())
}
