use eframe::egui;
use std::{
    io::BufReader,
    path::{Path, PathBuf},
    sync::mpsc,
};

pub struct Info {
    pub basic: Vec<(String, String)>,
    pub exif: Result<Vec<(String, String)>, String>,
}
type Request = (u64, PathBuf);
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
    pub result: Option<Result<Info, String>>,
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
            result: None,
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
                    let result = reader(&request.1);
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
    pub fn has_path(&self) -> bool {
        self.path.is_some()
    }
    pub fn select(&mut self, path: Option<PathBuf>, ctx: &egui::Context) {
        if self.path != path {
            self.generation = self.generation.wrapping_add(1);
            self.path = path.clone();
            self.result = None;
            // Invalidate queued work in both lanes, including on a privacy lock.
            for lane in self.lanes.iter().flatten() {
                lane.state.lock().unwrap().pending = None;
            }
            if let Some(path) = path {
                let generation = self.generation;
                let lane = self.lane(lane_index(&path), ctx);
                lane.state.lock().unwrap().pending = Some((generation, path));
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
        v.map(|v| {
            chrono::DateTime::<chrono::Local>::from(v)
                .format("%d.%m.%Y %H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|_| "Nedostupné".into())
    };
    let mut basic = vec![
        (
            "Název".into(),
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        ),
        ("Cesta".into(), crate::path_display::display_path(path)),
        (
            "Velikost".into(),
            format!("{} B", crate::number_format::integer(meta.len())),
        ),
        ("Změněno".into(), time(meta.modified())),
        ("Vytvořeno".into(), time(meta.created())),
    ];
    match image::ImageReader::open(path).and_then(|r| r.with_guessed_format()) {
        Ok(reader) => {
            basic.push((
                "Formát".into(),
                reader
                    .format()
                    .map_or_else(|| "Neznámý".into(), |f| format!("{f:?}")),
            ));
            basic.push((
                "Rozlišení (uložená data)".into(),
                reader.into_dimensions().map_or_else(
                    |e| format!("Nedostupné: {e}"),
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
        Err(e) => basic.push(("Rozlišení".into(), format!("Nedostupné: {e}"))),
    }
    let exif = std::fs::File::open(path)
        .map_err(|e| e.to_string())
        .and_then(|file| {
            match exif::Reader::new().read_from_container(&mut BufReader::new(file)) {
                Ok(data) => Ok(data
                    .fields()
                    .map(|field| {
                        (
                            format!("{} ({:?})", field.tag, field.ifd_num),
                            field.display_value().with_unit(&data).to_string(),
                        )
                    })
                    .collect()),
                Err(exif::Error::NotFound(_)) => Ok(Vec::new()),
                Err(e) => Err(e.to_string()),
            }
        });
    Ok(Info { basic, exif })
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
                .any(|(name, _)| name.contains("Orientation"))
        );
    }
    #[test]
    fn selection_change_clears_result_immediately() {
        let ctx = egui::Context::default();
        let mut loader = Loader::default();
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
        let mut loader = Loader::with_reader(std::sync::Arc::new(|_| Err("read".into())));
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
}
