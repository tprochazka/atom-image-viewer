use serde::{Deserialize, Serialize};
use std::{io::Write, path::PathBuf};
#[derive(Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Settings {
    pub ui_zoom: f32,
    pub move_folders: Vec<PathBuf>,
    pub slideshow_roots: Vec<PathBuf>,
    pub slideshow_seconds: f32,
    pub sort: String,
    pub descending: bool,
    pub favorites: Vec<PathBuf>,
    pub privacy: crate::privacy::PrivacyConfig,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            ui_zoom: 1.0,
            move_folders: vec![],
            slideshow_roots: vec![],
            slideshow_seconds: 4.0,
            sort: "name".into(),
            descending: false,
            favorites: vec![],
            privacy: Default::default(),
        }
    }
}
impl Settings {
    pub fn path() -> PathBuf {
        if let Some(root) = std::env::var_os("LUMENVIEW_CONFIG_DIR") {
            return PathBuf::from(root).join("settings.json");
        }
        directories::ProjectDirs::from("", "LumenView", "LumenView")
            .map(|d| d.config_dir().join("settings.json"))
            .unwrap_or_else(|| std::env::temp_dir().join("lumenview/settings.json"))
    }
    pub fn load() -> Self {
        std::fs::read(Self::path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub fn save(&self) -> anyhow::Result<()> {
        let path = Self::path();
        let dir = path.parent().unwrap();
        std::fs::create_dir_all(dir)?;
        let mut f = tempfile::NamedTempFile::new_in(dir)?;
        f.write_all(&serde_json::to_vec_pretty(self)?)?;
        f.as_file().sync_all()?;
        f.persist(path).map_err(|e| e.error)?;
        Ok(())
    }
    pub fn remember(list: &mut Vec<PathBuf>, path: PathBuf) {
        list.retain(|p| *p != path);
        list.insert(0, path);
        list.truncate(12);
    }
}
