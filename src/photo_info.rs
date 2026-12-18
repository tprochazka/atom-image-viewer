use crate::localization::{format as trf, text as tr};
use eframe::egui;
use std::{
    io::BufReader,
    path::{Path, PathBuf},
    sync::mpsc,
};

pub struct ExifSection {
    pub ifd: u16,
    pub fields: Vec<(String, String)>,
}
pub struct Info {
    pub basic: Vec<(String, String)>,
    pub exif: Result<Vec<ExifSection>, String>,
}
type Policy = std::sync::Arc<std::sync::RwLock<crate::privacy::PrivacySnapshot>>;
type PolicyIdentity = (u64, bool, Vec<PathBuf>);
type Request = (
    u64,
    PathBuf,
    Option<(Policy, crate::privacy::PrivacySnapshot)>,
);
type Reply = (u64, PathBuf, Result<Info, String>);
type Read = dyn Fn(&Path) -> Result<Info, String> + Send + Sync;

#[derive(Default)]
struct LaneState {
    pending: Option<Request>,
    closed: bool,
}
struct Lane {
    state: std::sync::Mutex<LaneState>,
    wake: std::sync::Condvar,
}

pub struct Loader {
    lanes: [Option<std::sync::Arc<Lane>>; 27],
    replies: mpsc::Sender<Reply>,
    reader: std::sync::Arc<Read>,
    rx: mpsc::Receiver<Reply>,
    generation: u64,
    path: Option<PathBuf>,
    policy_identity: Option<PolicyIdentity>,
    pub result: Option<Result<Info, String>>,
    loading_started: Option<std::time::Instant>,
}
impl Default for Loader {
    fn default() -> Self {
        Self::with_reader(std::sync::Arc::new(read))
    }
}
impl Loader {
    fn with_reader(reader: std::sync::Arc<Read>) -> Self {
        let (replies, rx) = mpsc::channel();
        Self {
            lanes: std::array::from_fn(|_| None),
            replies,
            reader,
            rx,
            generation: 0,
            path: None,
            policy_identity: None,
            result: None,
            loading_started: None,
        }
    }
    fn lane(&mut self, index: usize, ctx: &egui::Context) -> &std::sync::Arc<Lane> {
        self.lanes[index].get_or_insert_with(|| {
            let lane = std::sync::Arc::new(Lane {
                state: std::sync::Mutex::new(LaneState::default()),
                wake: std::sync::Condvar::new(),
            });
            let worker = lane.clone();
            let replies = self.replies.clone();
            let reader = self.reader.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                loop {
                    let request = {
                        let mut state = worker.state.lock().unwrap();
                        while state.pending.is_none() && !state.closed {
                            state = worker.wake.wait(state).unwrap();
                        }
                        if state.closed {
                            break;
                        }
                        state.pending.take().unwrap()
                    };
                    let authorized = || {
                        request.2.as_ref().is_none_or(|(policy, expected)| {
                            let current = policy.read().ok().map(|p| p.clone());
                            current.is_some_and(|current| {
                                policy_identity(&current) == policy_identity(expected)
                                    && current.allows(&request.1)
                            })
                        })
                    };
                    let result = if authorized() {
                        let result = reader(&request.1);
                        if authorized() {
                            result
                        } else {
                            Err(tr("information-is-unavailable").into())
                        }
                    } else {
                        Err(tr("information-is-unavailable").into())
                    };
                    if replies.send((request.0, request.1, result)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            });
            lane
        })
    }
    fn accept(&mut self, (generation, path, result): Reply) {
        if generation == self.generation && self.path.as_ref() == Some(&path) {
            self.result = Some(result);
        }
    }
    fn loading_visible_at(&self, now: std::time::Instant) -> bool {
        self.result.is_none()
            && self.loading_started.is_some_and(|started| {
                now.saturating_duration_since(started) >= std::time::Duration::from_millis(200)
            })
    }
    pub fn loading_visible(&self) -> bool {
        self.loading_visible_at(std::time::Instant::now())
    }
    pub fn has_path(&self) -> bool {
        self.path.is_some()
    }
    pub fn select(&mut self, path: Option<PathBuf>, ctx: &egui::Context) {
        self.select_inner(path, ctx, None);
    }
    pub fn select_authorized(
        &mut self,
        path: Option<PathBuf>,
        ctx: &egui::Context,
        policy: Policy,
    ) {
        let snapshot = policy.read().ok().map(|p| p.clone());
        if let Some(snapshot) = snapshot {
            self.select_inner(path, ctx, Some((policy, snapshot)));
        } else {
            self.select_inner(None, ctx, None);
        }
    }
    fn select_inner(
        &mut self,
        path: Option<PathBuf>,
        ctx: &egui::Context,
        policy: Option<(Policy, crate::privacy::PrivacySnapshot)>,
    ) {
        let identity = policy
            .as_ref()
            .map(|(_, snapshot)| policy_identity(snapshot));
        if self.path != path || self.policy_identity != identity {
            self.generation = self.generation.wrapping_add(1);
            self.path = path.clone();
            self.policy_identity = identity;
            self.result = None;
            self.loading_started = path.as_ref().map(|_| std::time::Instant::now());
            if path.is_some() {
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
            }
            for lane in self.lanes.iter().flatten() {
                lane.state.lock().unwrap().pending = None;
            }
            if let Some(path) = path {
                let generation = self.generation;
                let lane = self.lane(lane_index(&path), ctx);
                lane.state.lock().unwrap().pending = Some((generation, path, policy));
                lane.wake.notify_one();
            }
        }
        while let Ok(reply) = self.rx.try_recv() {
            self.accept(reply);
        }
    }
}
impl Drop for Loader {
    fn drop(&mut self) {
        for lane in self.lanes.iter().flatten() {
            let mut state = lane.state.lock().unwrap();
            state.pending = None;
            state.closed = true;
            lane.wake.notify_one();
        }
    }
}
fn policy_identity(snapshot: &crate::privacy::PrivacySnapshot) -> PolicyIdentity {
    (snapshot.epoch, snapshot.unlocked, snapshot.folders.clone())
}
// Purely lexical: even querying a mapped drive's type can stall the UI.
fn lane_index(path: &Path) -> usize {
    let text = path.as_os_str().to_string_lossy();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
    let bytes = text.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        usize::from(bytes[0].to_ascii_uppercase() - b'A')
    } else {
        26
    }
}
fn read(path: &Path) -> Result<Info, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    let time = |v: std::io::Result<std::time::SystemTime>| {
        v.ok()
            .and_then(crate::date_format::local_file_time)
            .unwrap_or_else(|| tr("unavailable").into())
    };
    let mut basic = vec![
        (
            tr("name").into(),
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        ),
        (tr("path").into(), crate::path_display::display_path(path)),
        (
            tr("size").into(),
            format!("{} B", crate::number_format::integer(meta.len())),
        ),
        (tr("modified").into(), time(meta.modified())),
        (tr("created").into(), time(meta.created())),
    ];
    match image::ImageReader::open(path).and_then(|r| r.with_guessed_format()) {
        Ok(reader) => {
            basic.push((
                tr("format").into(),
                reader
                    .format()
                    .map_or_else(|| tr("unknown").into(), |f| format!("{f:?}")),
            ));
            basic.push((
                tr("dimensions-stored-data").into(),
                reader.into_dimensions().map_or_else(
                    |e| trf("unavailable-2", &[("e", (e).to_string())]),
                    |(w, h)| {
                        format!(
                            "{} × {} px",
                            crate::number_format::integer(u64::from(w)),
                            crate::number_format::integer(u64::from(h))
                        )
                    },
                ),
            ));
        }
        Err(e) => basic.push((
            tr("dimensions").into(),
            trf("unavailable-2", &[("e", (e).to_string())]),
        )),
    }
    let exif = std::fs::File::open(path)
        .map_err(|e| e.to_string())
        .and_then(|file| {
            match exif::Reader::new().read_from_container(&mut BufReader::new(file)) {
                Ok(data) => Ok(exif_sections(&data)),
                Err(exif::Error::NotFound(_)) => Ok(Vec::new()),
                Err(e) => Err(e.to_string()),
            }
        });
    Ok(Info { basic, exif })
}

fn exif_label(tag: exif::Tag) -> String {
    use exif::Tag;
    let label = match tag {
        Tag::ImageWidth => tr("image-width"),
        Tag::ImageLength => tr("image-height"),
        Tag::BitsPerSample => tr("bits-per-sample"),
        Tag::PhotometricInterpretation => tr("color-model"),
        Tag::SamplesPerPixel => tr("samples-per-pixel"),
        Tag::PixelXDimension => tr("photo-width"),
        Tag::PixelYDimension => tr("photo-height"),
        Tag::Make => tr("camera-manufacturer"),
        Tag::Model => tr("camera-model"),
        Tag::DateTime => tr("date-modified"),
        Tag::DateTimeOriginal => tr("date-taken"),
        Tag::DateTimeDigitized => tr("date-digitized"),
        Tag::ExposureTime => tr("exposure-time"),
        Tag::FNumber => tr("aperture"),
        Tag::PhotographicSensitivity => tr("iso-speed"),
        Tag::FocalLength => tr("focal-length"),
        Tag::Orientation => tr("orientation"),
        Tag::Software => "Software",
        Tag::Artist => tr("author"),
        Tag::Copyright => tr("copyright"),
        _ => return tag.to_string(),
    };
    label.to_owned()
}

fn exif_sections(data: &exif::Exif) -> Vec<ExifSection> {
    let mut sections: Vec<ExifSection> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for field in data.fields() {
        let value = match &field.value {
            exif::Value::Ascii(parts) => parts
                .iter()
                .map(|part| {
                    String::from_utf8_lossy(
                        &part[..part
                            .iter()
                            .rposition(|byte| *byte != 0)
                            .map_or(0, |index| index + 1)],
                    )
                    .into_owned()
                })
                .collect::<Vec<_>>()
                .join(", "),
            _ => field.display_value().with_unit(data).to_string(),
        };
        let ifd = field.ifd_num.0;
        if !seen.insert((ifd, field.tag, value.clone())) {
            continue;
        }
        let value = if matches!(
            field.tag,
            exif::Tag::DateTime | exif::Tag::DateTimeOriginal | exif::Tag::DateTimeDigitized
        ) {
            crate::date_format::exif_datetime(&value)
        } else {
            value
        };
        let index = sections
            .iter()
            .position(|section| section.ifd == ifd)
            .unwrap_or_else(|| {
                sections.push(ExifSection {
                    ifd,
                    fields: Vec::new(),
                });
                sections.len() - 1
            });
        sections[index].fields.push((exif_label(field.tag), value));
    }
    sections
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_real_exif_and_header_dimensions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        image::RgbImage::new(4, 8).save(&path).unwrap();
        let encoded = std::fs::read(&path).unwrap();
        let exif = [
            0xff, 0xe1, 0x00, 0x22, b'E', b'x', b'i', b'f', 0, 0, b'I', b'I', 0x2a, 0, 8, 0, 0, 0,
            1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0,
        ];
        let mut bytes = encoded[..2].to_vec();
        bytes.extend(exif);
        bytes.extend(&encoded[2..]);
        std::fs::write(&path, bytes).unwrap();
        let info = read(&path).unwrap();
        assert!(info.basic.iter().any(|(_, value)| value == "4 × 8 px"));
        assert!(
            info.exif
                .unwrap()
                .iter()
                .flat_map(|section| &section.fields)
                .any(|(name, _)| name == "Orientace")
        );
    }
    fn pending_loader() -> (Loader, mpsc::Sender<()>) {
        let (release, wait) = mpsc::channel::<()>();
        let wait = std::sync::Mutex::new(wait);
        let loader = Loader::with_reader(std::sync::Arc::new(move |_| {
            let _ = wait.lock().unwrap().recv();
            Err("finished".into())
        }));
        (loader, release)
    }

    #[test]
    fn loading_indicator_waits_for_current_request_and_stops_after_result() {
        let ctx = egui::Context::default();
        let (mut loader, _release) = pending_loader();
        loader.select(Some(PathBuf::from("first")), &ctx);
        let start = loader.loading_started.unwrap();
        assert!(!loader.loading_visible_at(start + std::time::Duration::from_millis(199)));
        assert!(loader.loading_visible_at(start + std::time::Duration::from_millis(200)));
        let generation = loader.generation;
        loader.accept((generation, PathBuf::from("first"), Err("done".into())));
        assert!(!loader.loading_visible_at(start + std::time::Duration::from_secs(1)));
        loader.select(Some(PathBuf::from("second")), &ctx);
        let next = loader.loading_started.unwrap();
        assert!(!loader.loading_visible_at(next));
        loader.select(None, &ctx);
        assert!(!loader.loading_visible_at(next + std::time::Duration::from_secs(1)));
    }
    #[test]
    fn real_exif_ascii_and_thumbnail_ifds_keep_distinct_values() {
        fn entry(bytes: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: u32) {
            bytes.extend(tag.to_le_bytes());
            bytes.extend(kind.to_le_bytes());
            bytes.extend(count.to_le_bytes());
            bytes.extend(value.to_le_bytes());
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("metadata.jpg");
        image::RgbImage::new(4, 8).save(&path).unwrap();
        let jpeg = std::fs::read(&path).unwrap();
        let mut tiff = b"II\x2a\x00\x08\x00\x00\x00".to_vec();
        tiff.extend(4u16.to_le_bytes());
        entry(&mut tiff, 0x0100, 4, 1, 4000);
        entry(&mut tiff, 0x0100, 4, 1, 4000);
        entry(&mut tiff, 0x0100, 4, 1, 4001);
        entry(&mut tiff, 0x010f, 2, 7, 92);
        tiff.extend(62u32.to_le_bytes());
        tiff.extend(2u16.to_le_bytes());
        entry(&mut tiff, 0x0100, 4, 1, 400);
        entry(&mut tiff, 0x010f, 2, 6, 99);
        tiff.extend(0u32.to_le_bytes());
        tiff.extend(b"C\"anon\0Nikon\0");
        let mut exif = b"Exif\0\0".to_vec();
        exif.extend(tiff);
        let mut result = jpeg[..2].to_vec();
        result.extend([0xff, 0xe1]);
        result.extend(((exif.len() + 2) as u16).to_be_bytes());
        result.extend(exif);
        result.extend(&jpeg[2..]);
        std::fs::write(&path, result).unwrap();
        let sections = read(&path).unwrap().exif.unwrap();
        let primary = sections.iter().find(|section| section.ifd == 0).unwrap();
        let thumbnail = sections.iter().find(|section| section.ifd == 1).unwrap();
        assert!(
            primary
                .fields
                .contains(&("Výrobce fotoaparátu".into(), "C\"anon".into()))
        );
        assert!(
            thumbnail
                .fields
                .contains(&("Výrobce fotoaparátu".into(), "Nikon".into()))
        );
        assert!(
            primary
                .fields
                .contains(&("Šířka obrázku".into(), "4000 pixels".into()))
        );
        assert!(
            thumbnail
                .fields
                .contains(&("Šířka obrázku".into(), "400 pixels".into()))
        );
        assert_eq!(
            primary
                .fields
                .iter()
                .filter(|(key, value)| key == "Šířka obrázku" && value == "4000 pixels")
                .count(),
            1
        );
        assert!(
            primary
                .fields
                .contains(&("Šířka obrázku".into(), "4001 pixels".into()))
        );
        assert!(
            sections
                .iter()
                .flat_map(|s| &s.fields)
                .all(|(label, _)| !label.contains("In("))
        );
    }
    #[test]
    fn selection_change_clears_result_immediately() {
        let ctx = egui::Context::default();
        let (mut loader, _release) = pending_loader();
        loader.select(Some(PathBuf::from("first")), &ctx);
        loader.result = Some(Err("old".into()));
        loader.select(Some(PathBuf::from("second")), &ctx);
        assert!(loader.result.is_none());
        loader.result = Some(Err("private".into()));
        loader.select(None, &ctx);
        assert!(loader.result.is_none());
    }
    fn assert_blocked_volume_does_not_block_local(blocked: &str) {
        use std::sync::{Arc, Mutex};
        use std::time::Duration;
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let release_rx = Mutex::new(release_rx);
        let reader = Arc::new(move |path: &Path| {
            if lane_index(path) == 26 || lane_index(path) == 25 {
                started_tx.send(()).unwrap();
                release_rx.lock().unwrap().recv().unwrap();
            }
            Err(path.to_string_lossy().into_owned())
        });
        let ctx = egui::Context::default();
        let mut loader = Loader::with_reader(reader);
        loader.select(Some(PathBuf::from(blocked)), &ctx);
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        loader.select(Some(PathBuf::from(r"C:\local.jpg")), &ctx);
        let reply = loader.rx.recv_timeout(Duration::from_secs(2)).unwrap();
        loader.accept(reply);
        assert!(matches!(&loader.result, Some(Err(text)) if text == r"C:\local.jpg"));
        release_tx.send(()).unwrap();
        let stale = loader.rx.recv_timeout(Duration::from_secs(2)).unwrap();
        loader.accept(stale);
        assert!(matches!(&loader.result, Some(Err(text)) if text == r"C:\local.jpg"));
    }
    #[test]
    fn blocked_unc_does_not_block_local_selection() {
        assert_blocked_volume_does_not_block_local(r"\\server\share\photo.jpg");
    }
    #[test]
    fn blocked_mapped_drive_does_not_block_local_selection() {
        assert_blocked_volume_does_not_block_local(r"Z:\photo.jpg");
    }
    #[test]
    fn volume_routing_is_lexical() {
        assert_eq!(lane_index(Path::new(r"\\?\C:\photo.jpg")), 2);
        assert_eq!(lane_index(Path::new(r"c:\photo.jpg")), 2);
        assert_eq!(lane_index(Path::new(r"\\?\UNC\server\share\photo.jpg")), 26);
        assert_eq!(lane_index(Path::new("relative.jpg")), 26);
    }
    #[test]
    fn stale_same_path_and_lock_replies_are_rejected() {
        let ctx = egui::Context::default();
        let (mut loader, _release) = pending_loader();
        let path = PathBuf::from("same.jpg");
        loader.select(Some(path.clone()), &ctx);
        let old = loader.generation;
        loader.select(Some(PathBuf::from("other.jpg")), &ctx);
        loader.select(Some(path.clone()), &ctx);
        loader.accept((old, path.clone(), Err("stale".into())));
        assert!(loader.result.is_none());
        let current = loader.generation;
        loader.select(None, &ctx);
        loader.accept((current, path, Err("private".into())));
        assert!(loader.result.is_none());
        assert!(!loader.has_path());
    }
    #[test]
    fn policy_change_clears_result_and_denied_path_is_never_read() {
        use std::sync::{
            Arc, RwLock,
            atomic::{AtomicUsize, Ordering},
        };
        use std::time::Duration;
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("protected.jpg");
        std::fs::write(&path, b"fixture").unwrap();
        let root = temp.path().canonicalize().unwrap();
        let path = path.canonicalize().unwrap();
        let policy = Arc::new(RwLock::new(crate::privacy::PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![root],
            unlocked: true,
        }));
        let calls = Arc::new(AtomicUsize::new(0));
        let reader_calls = calls.clone();
        let mut loader = Loader::with_reader(Arc::new(move |_| {
            reader_calls.fetch_add(1, Ordering::SeqCst);
            Ok(Info {
                basic: vec![("Name".into(), "protected.jpg".into())],
                exif: Ok(Vec::new()),
            })
        }));
        let ctx = egui::Context::default();
        loader.select_authorized(Some(path.clone()), &ctx, policy.clone());
        let reply = loader.rx.recv_timeout(Duration::from_secs(2)).unwrap();
        loader.accept(reply);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(matches!(loader.result, Some(Ok(_))));
        policy.write().unwrap().unlocked = false;
        loader.select_authorized(Some(path), &ctx, policy);
        assert!(
            !matches!(loader.result, Some(Ok(_))),
            "changed policy clears old data immediately"
        );
        // The worker can report denial before select_authorized drains its replies.
        if loader.result.is_none() {
            let denied = loader.rx.recv_timeout(Duration::from_secs(2)).unwrap();
            loader.accept(denied);
        }
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "denied file must not be read"
        );
        assert!(matches!(loader.result, Some(Err(_))));
    }
    #[test]
    fn policy_change_during_read_discards_sensitive_result() {
        use std::sync::{Arc, Mutex, RwLock};
        use std::time::Duration;
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("secret.jpg");
        std::fs::write(&path, b"fixture").unwrap();
        let policy = Arc::new(RwLock::new(crate::privacy::PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![temp.path().canonicalize().unwrap()],
            unlocked: true,
        }));
        let (started, running) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let released = Mutex::new(released);
        let mut loader = Loader::with_reader(Arc::new(move |_| {
            started.send(()).unwrap();
            released.lock().unwrap().recv().unwrap();
            Ok(Info {
                basic: vec![("secret".into(), "sensitive".into())],
                exif: Ok(vec![]),
            })
        }));
        let ctx = egui::Context::default();
        loader.select_authorized(Some(path), &ctx, policy.clone());
        running.recv_timeout(Duration::from_secs(2)).unwrap();
        policy.write().unwrap().unlocked = false;
        release.send(()).unwrap();
        let reply = loader.rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(matches!(&reply.2, Err(text) if text == "Informace nejsou dostupné."));
    }
}
