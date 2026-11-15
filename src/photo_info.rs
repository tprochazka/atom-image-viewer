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
pub struct Loader {
    tx: mpsc::Sender<(u64, PathBuf)>,
    rx: mpsc::Receiver<(u64, PathBuf, Result<Info, String>)>,
    generation: u64,
    path: Option<PathBuf>,
    pub result: Option<Result<Info, String>>,
}
impl Default for Loader {
    fn default() -> Self {
        let (tx, requests) = mpsc::channel::<(u64, PathBuf)>();
        let (replies, rx) = mpsc::channel();
        std::thread::spawn(move || {
            while let Ok(mut request) = requests.recv() {
                while let Ok(newer) = requests.try_recv() {
                    request = newer;
                }
                let result = read(&request.1);
                if replies.send((request.0, request.1, result)).is_err() {
                    break;
                }
            }
        });
        Self {
            tx,
            rx,
            generation: 0,
            path: None,
            result: None,
        }
    }
}
impl Loader {
    pub fn has_path(&self) -> bool {
        self.path.is_some()
    }
    pub fn select(&mut self, path: Option<PathBuf>, ctx: &egui::Context) {
        if self.path != path {
            self.generation = self.generation.wrapping_add(1);
            self.path = path.clone();
            self.result = None;
            if let Some(path) = path {
                let _ = self.tx.send((self.generation, path));
            }
        }
        while let Ok((generation, path, result)) = self.rx.try_recv() {
            if generation == self.generation && self.path.as_ref() == Some(&path) {
                self.result = Some(result);
            }
        }
        if self.path.is_some() && self.result.is_none() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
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
        ("Cesta".into(), path.to_string_lossy().into_owned()),
        ("Velikost".into(), format!("{} B", meta.len())),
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
                    |(w, h)| format!("{w} × {h} px"),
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
}
