use crate::slideshow_options::SlideshowOrder;
use serde::{Deserialize, Serialize};
use std::{
    io::Write,
    path::{Path, PathBuf},
};
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(default)]
pub struct SlideshowSource {
    pub root: PathBuf,
    pub weight: u32,
    pub enabled: bool,
    #[serde(default = "legacy_slideshow_order")]
    pub order: SlideshowOrder,
    pub descending: bool,
}
fn legacy_slideshow_order() -> SlideshowOrder {
    SlideshowOrder::Stored
}
impl Default for SlideshowSource {
    fn default() -> Self {
        Self {
            root: PathBuf::new(),
            weight: 50,
            enabled: true,
            order: SlideshowOrder::Name,
            descending: false,
        }
    }
}
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SlideshowMode {
    #[default]
    Manual,
    Automatic,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RendererPreference {
    #[default]
    Auto,
    OpenGL,
    DirectX12,
}
impl RendererPreference {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Automaticky (OpenGL)",
            Self::OpenGL => "OpenGL",
            Self::DirectX12 => "DirectX 12",
        }
    }
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Settings {
    pub renderer: RendererPreference,
    pub fullscreen: bool,
    pub ui_zoom: f32,
    pub animate_opening: bool,
    pub transition_style: crate::motion::TransitionStyle,
    pub transition_ms: u32,
    pub reduce_motion: bool,
    pub move_folders: Vec<PathBuf>,
    pub slideshow_roots: Vec<PathBuf>,
    pub slideshow_seconds: f32,
    pub slideshow_sources: Vec<SlideshowSource>,
    pub slideshow_mode: SlideshowMode,
    pub sort: String,
    pub descending: bool,
    pub favorites: Vec<PathBuf>,
    pub delete_permanently: bool,
    pub privacy: crate::privacy::PrivacyConfig,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            renderer: RendererPreference::Auto,
            fullscreen: true,
            ui_zoom: 1.0,
            animate_opening: true,
            transition_style: Default::default(),
            transition_ms: 250,
            reduce_motion: false,
            move_folders: vec![],
            slideshow_roots: vec![],
            slideshow_seconds: 4.0,
            slideshow_sources: vec![],
            slideshow_mode: SlideshowMode::Manual,
            sort: "name".into(),
            descending: false,
            favorites: vec![],
            delete_permanently: false,
            privacy: Default::default(),
        }
    }
}
impl Settings {
    pub fn path() -> PathBuf {
        if let Some(root) = config_override() {
            return root.join("settings.json");
        }
        let (legacy, current) = default_dirs();
        settings_path(&legacy, &current)
    }
    pub fn load() -> Self {
        if config_override().is_none() {
            let (legacy, current) = default_dirs();
            // If migration fails, path() continues to use the legacy settings until
            // a new settings file exists. Never discard the original files.
            let _ = migrate_between(&legacy, &current);
        }
        let mut settings: Self = std::fs::read(Self::path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if settings.merge_slideshow_roots() {
            let _ = settings.save();
        }
        settings
    }
    pub fn merge_slideshow_roots(&mut self) -> bool {
        let mut changed = false;
        for root in &self.slideshow_roots {
            if !self
                .slideshow_sources
                .iter()
                .any(|s| same_folder(&s.root, root))
            {
                self.slideshow_sources.push(SlideshowSource {
                    root: root.clone(),
                    enabled: false,
                    order: SlideshowOrder::Stored,
                    ..Default::default()
                });
                changed = true;
            }
        }
        changed
    }
    pub fn save(&self) -> anyhow::Result<()> {
        self.save_to(&Self::path())
    }
    pub fn save_to(&self, path: &std::path::Path) -> anyhow::Result<()> {
        let dir = path.parent().unwrap();
        std::fs::create_dir_all(dir)?;
        let mut f = tempfile::NamedTempFile::new_in(dir)?;
        f.write_all(&serde_json::to_vec_pretty(self)?)?;
        f.as_file().sync_all()?;
        crate::files::persist_replacing(f, path, || Ok(()))
    }
    pub fn remember(list: &mut Vec<PathBuf>, path: PathBuf) {
        list.retain(|p| *p != path);
        list.insert(0, path);
        list.truncate(12);
    }
}

// Compare stored Windows paths without touching the filesystem or a network share.
pub fn same_folder(a: &Path, b: &Path) -> bool {
    #[cfg(not(windows))]
    {
        a == b
    }
    #[cfg(windows)]
    {
        fn key(path: &Path) -> String {
            let text = crate::path_display::display_path(path)
                .replace('/', "\\")
                .to_lowercase();
            let text = if let Some(rest) = text.strip_prefix(r"\\?\unc\") {
                format!(r"\\{rest}")
            } else if text.starts_with(r"\\?\") && text.as_bytes().get(5) == Some(&b':') {
                text[4..].to_owned()
            } else {
                text
            };
            let trimmed = text.trim_end_matches('\\');
            if text.len() > trimmed.len()
                && trimmed.len() == 2
                && trimmed.as_bytes()[0].is_ascii_alphabetic()
                && trimmed.as_bytes()[1] == b':'
            {
                return format!("{trimmed}\\");
            }
            if trimmed.is_empty() {
                text
            } else {
                trimmed.to_owned()
            }
        }
        key(a) == key(b)
    }
}

fn config_override() -> Option<PathBuf> {
    std::env::var_os("ATOMIMAGEVIEWER_CONFIG_DIR")
        .or_else(|| std::env::var_os("LUMENVIEW_CONFIG_DIR"))
        .map(PathBuf::from)
}

fn default_dirs() -> (PathBuf, PathBuf) {
    let legacy = directories::ProjectDirs::from("", "LumenView", "LumenView")
        .map(|d| d.config_dir().to_path_buf())
        .unwrap_or_else(|| std::env::temp_dir().join("lumenview"));
    let current = directories::ProjectDirs::from("", "ATomSoft", "ImageViewer")
        .map(|d| d.config_dir().to_path_buf())
        .unwrap_or_else(|| std::env::temp_dir().join("atomimageviewer"));
    (legacy, current)
}

fn settings_path(legacy: &Path, current: &Path) -> PathBuf {
    let new_settings = current.join("settings.json");
    if !new_settings.exists() && legacy.join("settings.json").is_file() {
        legacy.join("settings.json")
    } else {
        new_settings
    }
}

// Copy only the settings and cursor files, committing settings last so that it
// acts as the marker for a completed migration. Existing destination files win.
fn migrate_between(legacy: &Path, current: &Path) -> anyhow::Result<()> {
    let source = legacy.join("settings.json");
    if current.join("settings.json").exists() {
        return Ok(());
    }
    match std::fs::symlink_metadata(&source) {
        Ok(meta) if meta.file_type().is_file() => {}
        Ok(_) => return Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    }
    let settings = std::fs::read(&source)?;
    let _: serde_json::Value = serde_json::from_slice(&settings)?;
    std::fs::create_dir_all(current)?;
    for entry in std::fs::read_dir(legacy)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("cursor-") && name.ends_with(".json") && entry.file_type()?.is_file() {
            let destination = current.join(entry.file_name());
            if !destination.exists() {
                copy_noclobber(&destination, &std::fs::read(entry.path())?)?;
            }
        }
    }
    copy_noclobber(&current.join("settings.json"), &settings)?;
    Ok(())
}

fn copy_noclobber(destination: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(destination.parent().unwrap())?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    match file.persist_noclobber(destination) {
        Ok(_) => Ok(()),
        Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e.error.into()),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn animation_defaults_preserve_legacy_settings_and_modes_round_trip() {
        use crate::motion::TransitionStyle;
        let mut settings: super::Settings =
            serde_json::from_str(r#"{"ui_zoom":1.5,"fullscreen":false}"#).unwrap();
        assert_eq!(settings.ui_zoom, 1.5);
        assert!(!settings.fullscreen);
        assert!(settings.animate_opening);
        assert!(!settings.reduce_motion);
        assert_eq!(settings.transition_style, TransitionStyle::CrossFade);
        assert_eq!(settings.transition_ms, 250);
        for style in TransitionStyle::ALL {
            settings.transition_style = style;
            settings.transition_ms = 700;
            settings.reduce_motion = true;
            let restored: super::Settings =
                serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
            assert_eq!(restored.transition_style, style);
            assert_eq!(restored.transition_ms, 700);
            assert!(restored.reduce_motion);
        }
    }
    #[test]
    fn delete_mode_defaults_to_recycle_and_round_trips() {
        let mut settings: super::Settings = serde_json::from_str("{}").unwrap();
        assert!(!settings.delete_permanently);
        settings.delete_permanently = true;
        let restored: super::Settings =
            serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert!(restored.delete_permanently);
    }
    use super::*;

    #[test]
    fn slideshow_defaults_for_legacy_settings() {
        let settings: Settings =
            serde_json::from_str(r#"{"slideshow_roots":["old"],"slideshow_seconds":5.0}"#).unwrap();
        assert!(settings.slideshow_sources.is_empty());
        assert_eq!(settings.slideshow_mode, SlideshowMode::Manual);
        assert_eq!(settings.slideshow_roots, vec![PathBuf::from("old")]);
    }

    #[test]
    fn slideshow_sources_and_mode_round_trip() {
        let settings = Settings {
            slideshow_sources: vec![SlideshowSource {
                root: PathBuf::from("photos"),
                weight: 123,
                enabled: false,
                order: SlideshowOrder::Random,
                descending: true,
            }],
            slideshow_mode: SlideshowMode::Automatic,
            ..Settings::default()
        };
        let restored: Settings =
            serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert_eq!(restored.slideshow_mode, SlideshowMode::Automatic);
        assert_eq!(restored.slideshow_sources.len(), 1);
        assert_eq!(restored.slideshow_sources[0].root, PathBuf::from("photos"));
        assert_eq!(restored.slideshow_sources[0].weight, 123);
        assert!(!restored.slideshow_sources[0].enabled);
        assert_eq!(restored.slideshow_sources[0].order, SlideshowOrder::Random);
        assert!(restored.slideshow_sources[0].descending);
    }

    #[cfg(windows)]
    #[test]
    fn merges_legacy_roots_without_overwriting_sources() {
        let mut settings: Settings = serde_json::from_str(r#"{"slideshow_roots":["C:\\Photos\\", "c:\\photos", "D:\\Other"],"slideshow_sources":[{"root":"\\\\?\\C:\\PHOTOS","weight":123,"enabled":true}]}"#).unwrap();
        assert!(settings.merge_slideshow_roots());
        assert_eq!(settings.slideshow_sources.len(), 2);
        assert_eq!(settings.slideshow_sources[0].weight, 123);
        assert!(settings.slideshow_sources[0].enabled);
        assert_eq!(settings.slideshow_sources[0].order, SlideshowOrder::Stored);
        assert!(!settings.slideshow_sources[0].descending);
        assert!(!settings.slideshow_sources[1].enabled);
        assert_eq!(settings.slideshow_sources[1].weight, 50);
        assert!(!settings.merge_slideshow_roots());
    }

    #[cfg(windows)]
    #[test]
    fn drive_root_is_not_drive_relative() {
        assert!(!same_folder(Path::new(r"C:\"), Path::new("C:")));
        assert!(same_folder(Path::new(r"C:\"), Path::new(r"c:\")));
    }

    #[test]
    fn fullscreen_defaults_to_true_for_existing_settings() {
        let settings: Settings = serde_json::from_str(r#"{"ui_zoom": 1.2}"#).unwrap();
        assert!(settings.fullscreen);
    }

    #[test]
    fn windowed_mode_survives_settings_round_trip() {
        let settings = Settings {
            fullscreen: false,
            ..Settings::default()
        };
        let json = serde_json::to_vec(&settings).unwrap();
        let restored: Settings = serde_json::from_slice(&json).unwrap();
        assert!(!restored.fullscreen);
    }

    #[test]
    fn migrates_settings_and_cursor_without_altering_bytes() {
        let root = tempfile::tempdir().unwrap();
        let old = root.path().join("old");
        let new = root.path().join("new");
        std::fs::create_dir(&old).unwrap();
        let settings = br#"{ "favorites": ["favorite"], "privacy": {"pin_hash": "secret"} }"#;
        std::fs::write(old.join("settings.json"), settings).unwrap();
        std::fs::write(old.join("cursor-one.json"), b"cursor bytes").unwrap();
        std::fs::write(old.join("other.json"), b"other").unwrap();
        migrate_between(&old, &new).unwrap();
        assert_eq!(std::fs::read(new.join("settings.json")).unwrap(), settings);
        assert_eq!(
            std::fs::read(new.join("cursor-one.json")).unwrap(),
            b"cursor bytes"
        );
        assert!(!new.join("other.json").exists());
        assert_eq!(std::fs::read(old.join("settings.json")).unwrap(), settings);
    }

    #[test]
    fn existing_destination_files_are_authoritative() {
        let root = tempfile::tempdir().unwrap();
        let old = root.path().join("old");
        let new = root.path().join("new");
        std::fs::create_dir(&old).unwrap();
        std::fs::create_dir(&new).unwrap();
        std::fs::write(old.join("settings.json"), b"{}").unwrap();
        std::fs::write(old.join("cursor-one.json"), b"old").unwrap();
        std::fs::write(new.join("cursor-one.json"), b"new").unwrap();
        migrate_between(&old, &new).unwrap();
        assert_eq!(std::fs::read(new.join("cursor-one.json")).unwrap(), b"new");
        std::fs::write(old.join("settings.json"), b"{\"changed\":true}").unwrap();
        migrate_between(&old, &new).unwrap();
        assert_eq!(std::fs::read(new.join("settings.json")).unwrap(), b"{}");
        assert_eq!(settings_path(&old, &new), new.join("settings.json"));
    }

    #[test]
    fn missing_source_uses_new_path_and_failure_keeps_old_path() {
        let root = tempfile::tempdir().unwrap();
        let old = root.path().join("old");
        let new = root.path().join("new");
        migrate_between(&old, &new).unwrap();
        assert_eq!(settings_path(&old, &new), new.join("settings.json"));
        std::fs::create_dir(&old).unwrap();
        std::fs::write(old.join("settings.json"), b"invalid json").unwrap();
        assert!(migrate_between(&old, &new).is_err());
        assert_eq!(settings_path(&old, &new), old.join("settings.json"));
        assert!(!new.join("settings.json").exists());
    }
}
