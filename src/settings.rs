use crate::localization::{format as trf, text as tr};
use crate::slideshow_options::SlideshowOrder;
use anyhow::Context;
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
    #[serde(alias = "Angle")]
    DirectX11,
    Vulkan,
}
impl RendererPreference {
    pub fn selectable_options() -> &'static [Self] {
        if cfg!(windows) {
            &[Self::Auto, Self::OpenGL, Self::DirectX12, Self::DirectX11]
        } else if cfg!(target_os = "linux") {
            &[Self::Auto, Self::Vulkan, Self::OpenGL]
        } else {
            &[]
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => tr("automatic"),
            Self::OpenGL => "OpenGL",
            Self::DirectX12 => "DirectX 12",
            Self::DirectX11 => "DirectX 11",
            Self::Vulkan => "Vulkan",
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    #[default]
    System,
    Dark,
    Light,
}
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PaletteSource {
    Original,
    #[default]
    System,
    Custom,
}
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitialScaleMode {
    ActualSize,
    Canvas,
    BetweenPanels,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StartupWindowMode {
    #[default]
    LastUsed,
    Windowed,
    Fullscreen,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StartupPanelVisibility {
    #[default]
    LastUsed,
    Pinned,
    Hidden,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct WindowPosition {
    pub logical: [f32; 2],
    pub scale: f32,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExifRotation {
    #[default]
    LossyOnly,
    Always,
    Never,
}

impl ExifRotation {
    pub const ALL: [Self; 3] = [Self::LossyOnly, Self::Always, Self::Never];

    pub fn label(self) -> &'static str {
        tr(match self {
            Self::LossyOnly => "exif-rotation-lossy-only",
            Self::Always => "exif-rotation-always",
            Self::Never => "exif-rotation-never",
        })
    }
}

#[cfg(test)]
#[test]
fn exif_rotation_defaults_for_existing_settings_and_round_trips() {
    let legacy: Settings = serde_json::from_str("{}").unwrap();
    assert_eq!(legacy.exif_rotation, ExifRotation::LossyOnly);
    for mode in ExifRotation::ALL {
        let settings = Settings {
            exif_rotation: mode,
            ..Settings::default()
        };
        let stored = serde_json::to_string(&settings).unwrap();
        let restored: Settings = serde_json::from_str(&stored).unwrap();
        assert_eq!(restored.exif_rotation, mode);
    }
}
fn deserialize_font_size<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<f32, D::Error> {
    let value = f32::deserialize(deserializer)?;
    Ok(if value.is_finite() {
        value.clamp(11.0, 24.0)
    } else {
        14.0
    })
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(default)]
pub struct Settings {
    pub language: crate::localization::LanguagePreference,
    #[serde(default = "legacy_association_prompt_seen")]
    pub association_prompt_seen: bool,
    pub renderer: RendererPreference,
    #[cfg(all(windows, feature = "gui"))]
    pub(crate) renderer_history: crate::gpu_options::RendererHistory,
    pub fullscreen: bool,
    pub window_maximized: bool,
    pub pinned_controls: bool,
    pub startup_window_mode: StartupWindowMode,
    pub startup_panel_visibility: StartupPanelVisibility,
    pub remember_window_position: bool,
    pub window_position: Option<WindowPosition>,
    pub window_inner_size: Option<[f32; 2]>,
    pub ui_zoom: f32,
    pub grid_thumbnail_scale: f32,
    pub grid_show_names: bool,
    #[serde(deserialize_with = "deserialize_font_size")]
    pub grid_filename_font_size: f32,
    pub theme_mode: ThemeMode,
    pub palette_source: PaletteSource,
    pub base_color: [u8; 3],
    #[serde(deserialize_with = "deserialize_font_size")]
    pub font_size: f32,
    pub shortcuts: crate::shortcuts::Overrides,
    pub animate_opening: bool,
    pub transition_style: crate::motion::TransitionStyle,
    pub transition_ms: u32,
    /// Legacy storage key: disables UI animation, independently of photo transitions.
    pub reduce_motion: bool,
    pub thumbnail_fill: bool,
    pub fit_between_panels: bool,
    pub initial_scale_mode: Option<InitialScaleMode>,
    pub thumbnail_cache_auto: bool,
    pub thumbnail_cache_mib: u32,
    pub automatic_update_checks: bool,
    pub automatic_updates: bool,
    pub allow_beta_updates: bool,
    pub support_logging: bool,
    pub support_log_photo_names: bool,
    pub glass_panels: bool,
    pub auto_reveal_panels: bool,
    pub controls_hint_learned: bool,
    pub show_controls_button: bool,
    pub bottom_action_labels: bool,
    pub move_folders: Vec<PathBuf>,
    pub open_with_recent: Vec<String>,
    pub slideshow_roots: Vec<PathBuf>,
    pub slideshow_seconds: f32,
    pub slideshow_sources: Vec<SlideshowSource>,
    pub slideshow_mode: SlideshowMode,
    pub slideshow_repeat: bool,
    pub sort: String,
    pub descending: bool,
    // Legacy JSON import only. New photo favorites are stored in favorites.sqlite.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub favorites: Vec<PathBuf>,
    pub favorite_folders: Vec<PathBuf>,
    pub favorite_sort: String,
    pub favorite_descending: bool,
    pub folder_recursive: bool,
    pub folder_repeat: bool,
    pub delete_permanently: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub permanent_delete_sources: Vec<String>,
    pub exif_rotation: ExifRotation,
    pub privacy: crate::privacy::PrivacyConfig,
}
fn legacy_association_prompt_seen() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: Default::default(),
            association_prompt_seen: false,
            renderer: RendererPreference::Auto,
            #[cfg(all(windows, feature = "gui"))]
            renderer_history: Default::default(),
            fullscreen: true,
            window_maximized: false,
            pinned_controls: false,
            startup_window_mode: StartupWindowMode::LastUsed,
            startup_panel_visibility: StartupPanelVisibility::LastUsed,
            remember_window_position: false,
            window_position: None,
            window_inner_size: None,
            ui_zoom: 1.0,
            grid_thumbnail_scale: 1.0,
            grid_show_names: false,
            grid_filename_font_size: 14.0,
            theme_mode: ThemeMode::System,
            palette_source: PaletteSource::System,
            base_color: [40, 170, 180],
            font_size: 14.0,
            shortcuts: Default::default(),
            animate_opening: true,
            transition_style: Default::default(),
            transition_ms: 250,
            reduce_motion: false,
            thumbnail_fill: true,
            fit_between_panels: false,
            initial_scale_mode: None,
            thumbnail_cache_auto: true,
            thumbnail_cache_mib: 256,
            automatic_update_checks: true,
            automatic_updates: false,
            allow_beta_updates: false,
            support_logging: false,
            support_log_photo_names: false,
            glass_panels: true,
            auto_reveal_panels: true,
            controls_hint_learned: false,
            show_controls_button: true,
            bottom_action_labels: false,
            move_folders: vec![],
            open_with_recent: vec![],
            slideshow_roots: vec![],
            slideshow_seconds: 4.0,
            slideshow_sources: vec![],
            slideshow_mode: SlideshowMode::Manual,
            slideshow_repeat: true,
            sort: "name".into(),
            descending: false,
            favorites: vec![],
            favorite_folders: vec![],
            favorite_sort: "Favorites".into(),
            favorite_descending: false,
            folder_recursive: false,
            folder_repeat: true,
            delete_permanently: false,
            permanent_delete_sources: Vec::new(),
            exif_rotation: ExifRotation::default(),
            privacy: Default::default(),
        }
    }
}
impl Settings {
    pub fn startup_fullscreen(&self) -> bool {
        match self.startup_window_mode {
            StartupWindowMode::LastUsed => self.fullscreen,
            StartupWindowMode::Windowed => false,
            StartupWindowMode::Fullscreen => true,
        }
    }

    pub fn startup_window_maximized(&self) -> bool {
        !self.remember_window_position || self.window_maximized
    }

    pub fn startup_panels_visible(&self) -> bool {
        match self.startup_panel_visibility {
            StartupPanelVisibility::LastUsed => self.pinned_controls,
            StartupPanelVisibility::Pinned => true,
            StartupPanelVisibility::Hidden => false,
        }
    }

    pub fn initial_scale_mode(&self) -> InitialScaleMode {
        self.initial_scale_mode
            .unwrap_or(if self.fit_between_panels {
                InitialScaleMode::BetweenPanels
            } else {
                InitialScaleMode::Canvas
            })
    }
    pub fn path() -> PathBuf {
        if let Some(root) = config_override() {
            return root.join("settings.json");
        }
        static PATH: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        PATH.get_or_init(|| {
            if let Some(portable) = portable_config_dir() {
                return portable.join("settings.json");
            }
            let (legacy, current) = default_dirs();
            settings_path(&legacy, &current)
        })
        .clone()
    }
    pub fn load() -> Self {
        Self::load_with_warning().0
    }
    pub(crate) fn load_with_warning() -> (Self, Option<SettingsRecovery>) {
        if config_override().is_none() && portable_config_dir().is_none() {
            let (legacy, current) = default_dirs();
            // If migration fails, path() continues to use the legacy settings until
            // a new settings file exists. Never discard the original files.
            let _ = migrate_between(&legacy, &current);
        }
        let path = Self::path();
        let (mut settings, source) = load_with_source(&path);
        let baseline = settings.clone();
        if settings.merge_slideshow_roots() && source == SettingsSource::Primary {
            let _ = settings.merge_save_to(&path, &baseline);
        }
        let recovery = match source {
            SettingsSource::Backup => Some(SettingsRecovery::Backup),
            SettingsSource::Unreadable => Some(SettingsRecovery::Unreadable),
            SettingsSource::Primary | SettingsSource::New => None,
        };
        (settings, recovery)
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

    /// Temporary compatibility (T357). Remove this import and the legacy settings field
    /// together when direct upgrades from JSON-only releases are retired.
    #[cfg(feature = "gui")]
    pub(crate) fn open_photo_favorites(
        &mut self,
        path: &Path,
    ) -> anyhow::Result<(crate::photo_favorites::Store, Vec<PathBuf>)> {
        let mut store = crate::photo_favorites::Store::open(path)?;
        // Steady-state opens only read SQLite. Lock the JSON only for profiles
        // with legacy data, then re-read it in case another instance imported it.
        if !self.favorites.is_empty() {
            let _lock = lock_settings(path)?;
            let (mut current, primary_valid) = load_from(path);
            let legacy = if primary_valid || path.exists() || !current.favorites.is_empty() {
                &current.favorites
            } else {
                &self.favorites
            };
            store.import_legacy(legacy)?;
            let paths = store.paths()?;
            if primary_valid && !current.favorites.is_empty() {
                current.favorites.clear();
                current.write_snapshot(path)?;
            }
            self.favorites.clear();
            Ok((store, paths))
        } else {
            // Record an empty migration before the first independent write so
            // a later recovery from an old JSON backup cannot re-import it.
            store.import_legacy(&[])?;
            let paths = store.paths()?;
            Ok((store, paths))
        }
    }
    pub fn save_to(&self, path: &std::path::Path) -> anyhow::Result<()> {
        let _lock = lock_settings(path)?;
        self.write_snapshot(path)
    }

    pub(crate) fn merge_save_to(
        &self,
        path: &Path,
        baseline: &Self,
    ) -> anyhow::Result<crate::privacy::PrivacyConfig> {
        let _lock = lock_settings(path)?;
        let (mut current, primary_valid) = load_from(path);
        if !primary_valid && !path.exists() && backup_entries(path)?.is_empty() {
            current = baseline.clone();
        }
        let before = serde_json::to_value(baseline)?;
        let edited = serde_json::to_value(self)?;
        let mut current_json = serde_json::to_value(&current)?;
        let fields = current_json.as_object_mut().expect("settings object");
        // Persist only fields changed in this window. A stale full snapshot
        // would also overwrite unrelated updates from another instance.
        let mut changed = false;
        for (key, value) in edited.as_object().expect("settings object") {
            if before.get(key) == Some(value) || fields.get(key) == Some(value) {
                continue;
            }
            if primary_valid && fields.get(key) != before.get(key) {
                anyhow::bail!(trf(
                    "the-setting-changed-in-another-window",
                    &[("key", (key).to_string())]
                ));
            }
            fields.insert(key.clone(), value.clone());
            changed = true;
        }
        if changed || !primary_valid {
            current = serde_json::from_value(current_json)?;
            current.write_snapshot(path)?;
        }
        Ok(current.privacy)
    }

    #[cfg(feature = "gui")]
    pub(crate) fn stored_privacy(path: &Path) -> Option<crate::privacy::PrivacyConfig> {
        #[derive(Deserialize)]
        struct PrivacyField {
            #[serde(default)]
            privacy: crate::privacy::PrivacyConfig,
        }
        let file = std::fs::File::open(path).ok()?;
        let settings: PrivacyField = serde_json::from_reader(std::io::BufReader::new(file)).ok()?;
        Some(settings.privacy)
    }

    fn write_snapshot(&self, path: &Path) -> anyhow::Result<()> {
        let dir = path.parent().unwrap();
        std::fs::create_dir_all(dir)?;
        let bytes = serde_json::to_vec_pretty(self)?;
        match std::fs::read(path) {
            Ok(previous) => {
                if parse_settings(&previous).is_some() {
                    if previous != bytes {
                        backup_settings(path, &previous, std::time::SystemTime::now())?;
                    }
                } else {
                    archive_corrupt(path, &previous)?;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        // The candidate must survive even the first successful write. If the
        // final replacement fails, it can nevertheless be used for recovery.
        backup_settings(path, &bytes, std::time::SystemTime::now())?;
        let mut f = tempfile::NamedTempFile::new_in(dir)?;
        f.write_all(&bytes)?;
        f.as_file().sync_all()?;
        crate::files::persist_replacing(f, path, || Ok(()))
    }
    pub fn remember_open_with(&mut self, id: String) {
        self.open_with_recent
            .retain(|existing| !same_open_with_id(existing, &id));
        self.open_with_recent.insert(0, id);
        self.open_with_recent.truncate(8);
    }
    pub fn remember(list: &mut Vec<PathBuf>, path: PathBuf) {
        list.retain(|p| *p != path);
        list.insert(0, path);
        list.truncate(12);
    }
}

pub(crate) fn same_open_with_id(left: &str, right: &str) -> bool {
    if cfg!(windows) {
        left.eq_ignore_ascii_case(right)
    } else {
        left == right
    }
}

#[cfg(all(test, feature = "gui"))]
#[test]
fn favorites_migrate_once_and_leave_the_legacy_backup_for_recovery() -> anyhow::Result<()> {
    let profile = tempfile::tempdir()?;
    let path = profile.path().join("settings.json");
    let first = PathBuf::from(r"Z:\offline\oblíbená.jpg");
    let second = PathBuf::from("druhá.jpg");
    let legacy = Settings {
        favorites: vec![first.clone(), second.clone(), first.clone()],
        favorite_folders: vec![PathBuf::from("folder")],
        ..Default::default()
    };
    legacy.save_to(&path)?;
    let mut settings = legacy.clone();
    let (mut store, paths) = settings.open_photo_favorites(&path)?;
    assert_eq!(paths, [first.clone(), second.clone()]);
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
    assert!(saved.get("favorites").is_none());
    assert_eq!(load_from(&path).0.favorite_folders, legacy.favorite_folders);
    assert!(backup_entries(&path)?.iter().any(|backup| {
        std::fs::read(backup)
            .ok()
            .and_then(|bytes| parse_settings(&bytes))
            .is_some_and(|snapshot| snapshot.favorites == legacy.favorites)
    }));
    store.edit(&[first], &[])?;
    legacy.save_to(&path)?;
    assert_eq!(load_from(&path).0.open_photo_favorites(&path)?.1, [second]);
    assert!(load_from(&path).0.favorites.is_empty());
    Ok(())
}

#[cfg(all(test, feature = "gui"))]
#[test]
fn favorites_migration_preserves_json_if_database_cannot_open() -> anyhow::Result<()> {
    let profile = tempfile::tempdir()?;
    let path = profile.path().join("settings.json");
    let mut settings = Settings {
        favorites: vec![PathBuf::from("favorite.jpg")],
        ..Default::default()
    };
    settings.save_to(&path)?;
    let original = std::fs::read(&path)?;
    std::fs::write(path.with_file_name("favorites.sqlite"), b"not a database")?;
    assert!(settings.open_photo_favorites(&path).is_err());
    assert_eq!(std::fs::read(path)?, original);
    assert_eq!(settings.favorites, [PathBuf::from("favorite.jpg")]);
    Ok(())
}

// A valid empty object is a legitimate settings file, not a recovery signal.
fn lock_settings(path: &Path) -> anyhow::Result<std::fs::File> {
    let directory = path
        .parent()
        .context(tr("the-settings-folder-is-missing"))?;
    std::fs::create_dir_all(directory)?;
    let mut lock_name = path
        .file_name()
        .context(tr("the-settings-filename-is-missing"))?
        .to_os_string();
    lock_name.push(".lock");
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join(lock_name))?;
    lock.lock()?;
    Ok(lock)
}

fn parse_settings(bytes: &[u8]) -> Option<Settings> {
    serde_json::from_slice(bytes).ok()
}

#[cfg(test)]
#[test]
fn stale_window_cannot_restore_old_privacy_rules() -> anyhow::Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("settings.json");
    let baseline = Settings::default();
    baseline.save_to(&path)?;
    let mut other = baseline.clone();
    other
        .privacy
        .protected_folders
        .push(directory.path().join("private"));
    other.merge_save_to(&path, &baseline)?;

    let mut stale = baseline.clone();
    stale.fullscreen = !stale.fullscreen;
    stale.merge_save_to(&path, &baseline)?;
    let (persisted, valid) = load_from(&path);
    assert!(valid);
    assert_eq!(persisted.fullscreen, stale.fullscreen);
    assert_eq!(
        persisted.privacy.protected_folders,
        other.privacy.protected_folders
    );

    stale
        .privacy
        .protected_folders
        .push(directory.path().join("another"));
    assert!(stale.merge_save_to(&path, &baseline).is_err());
    assert_eq!(
        load_from(&path).0.privacy.protected_folders,
        other.privacy.protected_folders
    );
    Ok(())
}

fn backup_dir(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("{name}.backups"))
}

fn backup_entries(path: &Path) -> std::io::Result<Vec<PathBuf>> {
    let dir = backup_dir(path);
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if (name.starts_with("recent-") || name.starts_with("daily-"))
            && name.ends_with(".json")
            && entry.file_type()?.is_file()
        {
            files.push(entry.path());
        }
    }
    // Timestamp follows the category prefix; newest valid snapshot wins.
    files.sort_by_key(|p| {
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        name.strip_prefix("recent-")
            .or_else(|| name.strip_prefix("daily-"))
            .unwrap_or("")
            .to_owned()
    });
    Ok(files)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsRecovery {
    Backup,
    Unreadable,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsSource {
    Primary,
    Backup,
    New,
    Unreadable,
}

fn load_from(path: &Path) -> (Settings, bool) {
    let (settings, source) = load_with_source(path);
    (settings, source == SettingsSource::Primary)
}

fn load_with_source(path: &Path) -> (Settings, SettingsSource) {
    let primary_missing = match std::fs::read(path) {
        Ok(bytes) => {
            if let Some(settings) = parse_settings(&bytes) {
                return (settings, SettingsSource::Primary);
            }
            false
        }
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    };
    if let Ok(entries) = backup_entries(path) {
        if primary_missing && entries.is_empty() {
            return (
                Settings {
                    fullscreen: false,
                    window_maximized: true,
                    pinned_controls: true,
                    ..Settings::default()
                },
                SettingsSource::New,
            );
        }
        for entry in entries.iter().rev() {
            if let Ok(bytes) = std::fs::read(entry)
                && let Some(settings) = parse_settings(&bytes)
            {
                return (settings, SettingsSource::Backup);
            }
        }
    }
    (Settings::default(), SettingsSource::Unreadable)
}

#[test]
fn first_run_uses_maximized_window_and_pinned_controls_but_saved_settings_win() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let (fresh, source) = load_with_source(&path);
    assert!(matches!(source, SettingsSource::New));
    assert!(!fresh.fullscreen && fresh.window_maximized && fresh.pinned_controls);

    std::fs::write(&path, br#"{"fullscreen":true}"#).unwrap();
    let (legacy, source) = load_with_source(&path);
    assert!(matches!(source, SettingsSource::Primary));
    assert!(legacy.fullscreen && !legacy.window_maximized && !legacy.pinned_controls);
    assert!(legacy.window_inner_size.is_none());

    let last = Settings {
        fullscreen: false,
        window_maximized: false,
        pinned_controls: false,
        ..fresh
    };
    std::fs::write(&path, serde_json::to_vec(&last).unwrap()).unwrap();
    let (saved, _) = load_with_source(&path);
    assert!(!saved.fullscreen && !saved.window_maximized && !saved.pinned_controls);
}

#[test]
fn startup_window_maximizes_unless_a_normal_window_was_saved() {
    let mut settings = Settings {
        window_maximized: false,
        remember_window_position: false,
        ..Settings::default()
    };
    assert!(settings.startup_window_maximized());

    settings.remember_window_position = true;
    assert!(!settings.startup_window_maximized());

    settings.window_maximized = true;
    assert!(settings.startup_window_maximized());
}

#[test]
fn startup_choices_override_launch_without_changing_last_panel_state() {
    let mut settings = Settings {
        fullscreen: true,
        pinned_controls: true,
        ..Settings::default()
    };
    assert!(settings.startup_fullscreen() && settings.startup_panels_visible());

    settings.startup_window_mode = StartupWindowMode::Windowed;
    settings.startup_panel_visibility = StartupPanelVisibility::Hidden;
    assert!(!settings.startup_fullscreen() && !settings.startup_panels_visible());
    assert!(settings.fullscreen && settings.pinned_controls);

    settings.fullscreen = false;
    settings.pinned_controls = false;
    settings.startup_window_mode = StartupWindowMode::Fullscreen;
    settings.startup_panel_visibility = StartupPanelVisibility::Pinned;
    settings.remember_window_position = true;
    settings.window_inner_size = Some([940.0, 680.0]);
    settings.window_position = Some(WindowPosition {
        logical: [-320.0, 60.0],
        scale: 1.25,
    });
    let restored: Settings =
        serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
    assert!(restored.startup_fullscreen() && restored.startup_panels_visible());
    assert!(!restored.fullscreen && !restored.pinned_controls);
    assert!(restored.remember_window_position);
    assert_eq!(restored.window_position, settings.window_position);
    assert_eq!(restored.window_inner_size, settings.window_inner_size);
}

#[test]
fn distinguishes_a_new_profile_from_unreadable_settings() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    assert!(matches!(load_with_source(&path).1, SettingsSource::New));
    std::fs::write(&path, b"broken").unwrap();
    assert!(matches!(
        load_with_source(&path).1,
        SettingsSource::Unreadable
    ));
    let backups = backup_dir(&path);
    std::fs::create_dir(&backups).unwrap();
    std::fs::write(
        backups.join("recent-1.json"),
        serde_json::to_vec(&Settings::default()).unwrap(),
    )
    .unwrap();
    assert!(matches!(load_with_source(&path).1, SettingsSource::Backup));
}

fn backup_settings(path: &Path, bytes: &[u8], now: std::time::SystemTime) -> anyhow::Result<()> {
    let elapsed = now.duration_since(std::time::UNIX_EPOCH)?;
    let day = elapsed.as_secs() / 86_400;
    let stamp = elapsed.as_nanos();
    let dir = backup_dir(path);
    std::fs::create_dir_all(&dir)?;
    let entries = backup_entries(path)?;
    let latest_recent = entries.iter().rev().find(|p| {
        p.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("recent-")
    });
    if !latest_recent
        .map(|p| std::fs::read(p).map(|b| b == bytes).unwrap_or(false))
        .unwrap_or(false)
    {
        write_backup(&dir.join(format!("recent-{stamp:039}.json")), bytes)?;
    }
    // First snapshot each UTC day survives frequent subsequent saves.
    let has_day = entries.iter().any(|p| {
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        name.strip_prefix("daily-")
            .and_then(|s| s.strip_suffix(".json"))
            .and_then(|s| s.parse::<u128>().ok())
            .map(|n| n / 1_000_000_000 / 86_400 == day as u128)
            .unwrap_or(false)
    });
    if !has_day {
        write_backup(&dir.join(format!("daily-{stamp:039}.json")), bytes)?;
    }
    let entries = backup_entries(path)?;
    for (prefix, limit) in [("recent-", 8usize), ("daily-", 30usize)] {
        let matching: Vec<_> = entries
            .iter()
            .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with(prefix))
            .collect();
        for old in matching.iter().take(matching.len().saturating_sub(limit)) {
            std::fs::remove_file(old)?;
        }
    }
    Ok(())
}

fn archive_corrupt(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let dir = backup_dir(path);
    std::fs::create_dir_all(&dir)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    write_backup(&dir.join(format!("corrupt-{stamp:039}.bin")), bytes)?;
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(&dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("corrupt-") && name.ends_with(".bin") && entry.file_type()?.is_file() {
            entries.push(entry.path());
        }
    }
    entries.sort();
    for old in entries.iter().take(entries.len().saturating_sub(8)) {
        std::fs::remove_file(old)?;
    }
    Ok(())
}

fn write_backup(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(())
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

pub(crate) fn config_override() -> Option<PathBuf> {
    std::env::var_os("ATOMIMAGEVIEWER_CONFIG_DIR")
        .or_else(|| std::env::var_os("LUMENVIEW_CONFIG_DIR"))
        .map(PathBuf::from)
}

pub(crate) fn portable_config_dir() -> Option<PathBuf> {
    portable_config_for_exe(&std::env::current_exe().ok()?)
}

fn portable_config_for_exe(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?.join("config");
    if !dir.is_dir() {
        return None;
    }
    #[cfg(feature = "gui")]
    if crate::installation::is_managed_executable(exe)
        || std::fs::canonicalize(exe)
            .is_ok_and(|path| crate::installation::is_managed_executable(&path))
    {
        // A managed EXE always uses per-account AppData, even if a directory
        // called config was copied next to it during a manual upgrade.
        return None;
    }
    Some(dir)
}

pub(crate) fn default_dirs() -> (PathBuf, PathBuf) {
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
    fn theme_defaults_migrate_and_custom_settings_round_trip() {
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(old.theme_mode, ThemeMode::System);
        assert_eq!(old.palette_source, PaletteSource::System);
        assert_eq!(old.base_color, [40, 170, 180]);
        assert_eq!(old.font_size, 14.0);
        let mut settings = old;
        settings.theme_mode = ThemeMode::Dark;
        settings.palette_source = PaletteSource::Custom;
        settings.base_color = [5, 17, 254];
        settings.font_size = 21.0;
        let restored: Settings =
            serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert_eq!(restored.theme_mode, ThemeMode::Dark);
        assert_eq!(restored.palette_source, PaletteSource::Custom);
        assert_eq!(restored.base_color, [5, 17, 254]);
        assert_eq!(restored.font_size, 21.0);
        settings.palette_source = PaletteSource::Original;
        let original: Settings =
            serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert_eq!(original.palette_source, PaletteSource::Original);
        assert_eq!(original.base_color, [5, 17, 254]);
        let clamped: Settings = serde_json::from_str(r#"{"font_size":100}"#).unwrap();
        assert_eq!(clamped.font_size, 24.0);
    }
    #[test]
    fn open_with_recent_defaults_round_trips_and_is_bounded_mru() {
        let mut settings: super::Settings = serde_json::from_str(r#"{"ui_zoom":1.2}"#).unwrap();
        assert!(settings.open_with_recent.is_empty());
        for i in 0..10 {
            settings.remember_open_with(format!("App{i}"));
        }
        assert_eq!(settings.open_with_recent.len(), 8);
        settings.remember_open_with("aPP5".into());
        assert_eq!(settings.open_with_recent[0], "aPP5");
        assert_eq!(
            settings
                .open_with_recent
                .iter()
                .filter(|id| id.eq_ignore_ascii_case("app5"))
                .count(),
            if cfg!(windows) { 1 } else { 2 }
        );
        let restored: super::Settings =
            serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert_eq!(restored.open_with_recent, settings.open_with_recent);
    }
    #[test]
    fn favorite_folders_preserve_legacy_and_round_trip() {
        let mut settings: super::Settings = serde_json::from_str("{}").unwrap();
        assert!(settings.favorite_folders.is_empty());
        settings
            .favorite_folders
            .push(std::path::PathBuf::from("D:/Photos"));
        let restored: super::Settings =
            serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert_eq!(restored.favorite_folders, settings.favorite_folders);
        assert!(
            restored.favorites.is_empty(),
            "favorite folders are independent from favorite images"
        );
    }
    #[test]
    fn panel_settings_default_for_legacy_and_round_trip() {
        let legacy: super::Settings = serde_json::from_str(r#"{"ui_zoom":1.2}"#).unwrap();
        assert!(legacy.glass_panels);
        assert!(legacy.auto_reveal_panels);
        assert!(!legacy.controls_hint_learned);
        assert!(legacy.show_controls_button);
        assert!(!legacy.bottom_action_labels);
        assert!(legacy.thumbnail_cache_auto);
        assert_eq!(legacy.thumbnail_cache_mib, 256);
        let settings = super::Settings {
            glass_panels: false,
            auto_reveal_panels: false,
            controls_hint_learned: true,
            show_controls_button: false,
            bottom_action_labels: true,
            thumbnail_cache_auto: false,
            thumbnail_cache_mib: 512,
            ..Default::default()
        };
        let restored: super::Settings =
            serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert!(!restored.glass_panels);
        assert!(!restored.auto_reveal_panels);
        assert!(restored.controls_hint_learned);
        assert!(!restored.show_controls_button);
        assert!(restored.bottom_action_labels);
        assert!(!restored.thumbnail_cache_auto);
        assert_eq!(restored.thumbnail_cache_mib, 512);
    }

    #[test]
    fn fit_between_panels_defaults_off_and_round_trips() {
        use super::Settings;
        assert!(!Settings::default().fit_between_panels);
        assert!(
            !serde_json::from_str::<Settings>(r#"{"ui_zoom":1.2}"#)
                .unwrap()
                .fit_between_panels
        );
        let settings = Settings {
            fit_between_panels: true,
            ..Default::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert!(
            serde_json::from_str::<Settings>(&json)
                .unwrap()
                .fit_between_panels
        );
    }

    #[test]
    fn initial_scale_mode_migrates_legacy_and_round_trips() {
        let old: Settings = serde_json::from_str(r#"{"fit_between_panels":true}"#).unwrap();
        assert_eq!(old.initial_scale_mode(), InitialScaleMode::BetweenPanels);
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(old.initial_scale_mode(), InitialScaleMode::Canvas);
        let settings = Settings {
            initial_scale_mode: Some(InitialScaleMode::ActualSize),
            ..old
        };
        let restored: Settings =
            serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert_eq!(restored.initial_scale_mode(), InitialScaleMode::ActualSize);
    }

    #[test]
    fn thumbnail_fill_defaults_on_and_can_be_disabled() {
        use super::Settings;
        assert!(Settings::default().thumbnail_fill);
        assert!(
            serde_json::from_str::<Settings>(r#"{"ui_zoom":1.2}"#)
                .unwrap()
                .thumbnail_fill
        );
        let settings = Settings {
            thumbnail_fill: false,
            ..Default::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert!(
            !serde_json::from_str::<Settings>(&json)
                .unwrap()
                .thumbnail_fill
        );
    }

    #[test]
    fn backups_recover_newest_valid_and_preserve_corrupt_primary() {
        use super::*;
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("settings.json");
        let mut settings = Settings::default();
        settings.save_to(&path).unwrap();
        assert!(!backup_entries(&path).unwrap().is_empty());
        std::fs::write(&path, b"broken first save").unwrap();
        assert_eq!(load_from(&path).0.ui_zoom, 1.0);
        std::fs::remove_file(&path).unwrap();
        settings.ui_zoom = 1.5;
        settings.save_to(&path).unwrap();
        settings.ui_zoom = 2.0;
        settings.save_to(&path).unwrap();
        std::fs::write(&path, b"{broken").unwrap();
        let (recovered, valid) = load_from(&path);
        assert!(!valid);
        assert_eq!(recovered.ui_zoom, 2.0);
        let mut recovered = recovered;
        recovered.ui_zoom = 1.75;
        recovered.save_to(&path).unwrap();
        assert_eq!(load_from(&path).0.ui_zoom, 1.75);
        let archives: Vec<_> = std::fs::read_dir(backup_dir(&path))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("corrupt-")
            })
            .collect();
        assert_eq!(archives.len(), 1);
        assert_eq!(std::fs::read(&archives[0]).unwrap(), b"{broken");
        std::fs::write(&path, b"{}").unwrap();
        let (empty, valid) = load_from(&path);
        assert!(valid);
        assert_eq!(empty.ui_zoom, 1.0);
    }

    #[test]
    fn candidate_snapshot_can_be_recovered_even_if_final_replacement_never_occurs() {
        use super::*;
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("settings.json");
        std::fs::write(&path, br#"{"ui_zoom":1.0}"#).unwrap();
        // Model a successful candidate snapshot followed by failed replacement:
        // recovery may choose a state that was never committed to the main file.
        backup_settings(&path, br#"{"ui_zoom":2.0}"#, std::time::SystemTime::now()).unwrap();
        assert_eq!(load_from(&path).0.ui_zoom, 1.0);
        std::fs::write(&path, b"corrupt").unwrap();
        assert_eq!(load_from(&path).0.ui_zoom, 2.0);
    }

    #[test]
    fn skips_damaged_backup_and_blocks_when_corrupt_archive_cannot_be_created() {
        use super::*;
        use std::time::{Duration, UNIX_EPOCH};
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("settings.json");
        backup_settings(
            &path,
            br#"{"ui_zoom":1.5}"#,
            UNIX_EPOCH + Duration::from_secs(1),
        )
        .unwrap();
        write_backup(
            &backup_dir(&path).join(format!("recent-{:039}.json", 2_000_000_000u128)),
            b"bad",
        )
        .unwrap();
        std::fs::write(&path, b"damaged").unwrap();
        assert_eq!(load_from(&path).0.ui_zoom, 1.5);
        std::fs::remove_dir_all(backup_dir(&path)).unwrap();
        std::fs::write(backup_dir(&path), b"blocks directory").unwrap();
        assert!(Settings::default().save_to(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"damaged");
    }

    #[test]
    fn retention_and_daily_snapshots_survive_many_saves() {
        use super::*;
        use std::time::{Duration, UNIX_EPOCH};
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("settings.json");
        for n in 0..40u64 {
            let bytes = format!(r#"{{"ui_zoom":{}}}"#, n + 1);
            backup_settings(
                &path,
                bytes.as_bytes(),
                UNIX_EPOCH + Duration::from_secs(n * 86400),
            )
            .unwrap();
        }
        let entries = backup_entries(&path).unwrap();
        assert_eq!(
            entries
                .iter()
                .filter(|p| p
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("recent-"))
                .count(),
            8
        );
        assert_eq!(
            entries
                .iter()
                .filter(|p| p
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("daily-"))
                .count(),
            30
        );
        for n in 0..20u64 {
            let bytes = format!(r#"{{"ui_zoom":{}}}"#, n + 100);
            backup_settings(
                &path,
                bytes.as_bytes(),
                UNIX_EPOCH + Duration::from_secs(39 * 86400 + n + 1),
            )
            .unwrap();
        }
        let entries = backup_entries(&path).unwrap();
        let daily = entries
            .iter()
            .find(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(&format!("daily-{:039}", 39u128 * 86400 * 1_000_000_000))
            })
            .unwrap();
        assert_eq!(std::fs::read(daily).unwrap(), br#"{"ui_zoom":40}"#);
        let count = entries.len();
        backup_settings(
            &path,
            br#"{"ui_zoom":119}"#,
            UNIX_EPOCH + Duration::from_secs(39 * 86400 + 50),
        )
        .unwrap();
        assert_eq!(backup_entries(&path).unwrap().len(), count);
    }

    #[test]
    fn failed_backup_prevents_overwrite() {
        use super::*;
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("settings.json");
        std::fs::write(&path, b"{}").unwrap();
        std::fs::write(backup_dir(&path), b"blocks directory").unwrap();
        assert!(Settings::default().save_to(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"{}");
    }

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
        assert!(settings.folder_repeat && settings.slideshow_repeat);
    }

    #[test]
    fn repeat_preferences_persist_independently() {
        let settings = Settings {
            folder_repeat: false,
            slideshow_repeat: true,
            ..Settings::default()
        };
        let restored: Settings =
            serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert!(!restored.folder_repeat && restored.slideshow_repeat);
        let settings = Settings {
            folder_repeat: true,
            slideshow_repeat: false,
            ..settings
        };
        let restored: Settings =
            serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert!(restored.folder_repeat && !restored.slideshow_repeat);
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
    fn portable_config_requires_existing_directory_and_never_creates_it() {
        let temp = tempfile::tempdir().unwrap();
        let exe = temp.path().join("app.exe");
        assert_eq!(portable_config_for_exe(&exe), None);
        assert!(!temp.path().join("config").exists());
        std::fs::create_dir(temp.path().join("config")).unwrap();
        assert_eq!(
            portable_config_for_exe(&exe),
            Some(temp.path().join("config"))
        );
    }

    #[test]
    fn association_prompt_only_defaults_unseen_for_new_settings() {
        assert!(!Settings::default().association_prompt_seen);
        assert!(
            serde_json::from_str::<Settings>("{}")
                .unwrap()
                .association_prompt_seen
        );
        let restored: Settings =
            serde_json::from_str(&serde_json::to_string(&Settings::default()).unwrap()).unwrap();
        assert!(!restored.association_prompt_seen);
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
