#[cfg(feature = "gui")]
pub mod animation;
pub mod catalog;
#[cfg(feature = "gui")]
pub mod clipboard;
#[cfg(all(
    feature = "gui",
    any(windows, target_os = "linux", target_os = "macos")
))]
mod codec_plugins;
pub mod crop;
#[cfg(feature = "gui")]
pub mod crop_edges;
#[cfg(feature = "gui")]
pub mod crop_edits;
#[cfg(feature = "gui")]
pub mod crop_ui;
#[cfg(all(windows, feature = "gui"))]
mod d3d11_renderer;
#[cfg(feature = "gui")]
mod date_format;
#[cfg(all(feature = "gui", any(target_os = "linux", target_os = "macos")))]
mod default_app;
#[cfg(feature = "gui")]
pub mod deletion;
#[cfg(all(feature = "gui", windows))]
mod deletion_windows;
#[cfg(feature = "gui")]
mod favorite_verify;
#[cfg(feature = "gui")]
mod favorites_metadata;
#[cfg(all(windows, feature = "gui"))]
mod file_mutation_windows;
pub mod files;
#[cfg(feature = "gui")]
pub mod gallery;
#[cfg(feature = "gui")]
pub mod gpu_options;
#[cfg(feature = "gui")]
pub mod icons;
pub mod identity;
#[cfg(feature = "gui")]
mod image_formats;
#[cfg(feature = "gui")]
mod install_ui;
#[cfg(feature = "gui")]
pub mod installation;
#[cfg(all(feature = "gui", windows))]
mod jpeg_native;
#[cfg(feature = "gui")]
mod keyboard_navigation;
#[cfg(feature = "gui")]
pub mod library;
#[cfg(all(feature = "gui", target_os = "linux"))]
mod linux_codecs;
#[cfg(feature = "gui")]
pub mod loading_indicator;
pub mod localization;
#[cfg(all(feature = "gui", target_os = "macos"))]
mod macos_codecs;
#[cfg(all(feature = "gui", target_os = "macos"))]
mod macos_open_files;
#[cfg(feature = "gui")]
pub mod media;
#[cfg(feature = "gui")]
pub mod media_keys;
#[cfg(feature = "gui")]
mod memory_budget;
#[cfg(feature = "gui")]
mod menu_navigation;
pub mod metadata;
pub mod motion;
#[cfg(feature = "motion-benchmark")]
pub mod motion_probe;
mod move_recovery;
#[cfg(feature = "gui")]
pub mod native_dialog;
#[cfg(all(feature = "gui", any(target_os = "linux", target_os = "macos")))]
mod network_mounts;
pub mod number_format;
#[cfg(feature = "gui")]
pub mod open_with;
pub mod path_display;
#[cfg(feature = "gui")]
mod photo_favorites;
#[cfg(feature = "gui")]
mod photo_info;
#[cfg(all(windows, feature = "gui"))]
mod photo_share;
#[cfg(all(target_os = "macos", feature = "gui"))]
#[path = "photo_share/macos.rs"]
mod photo_share;
pub mod privacy;
#[cfg(feature = "gui")]
mod privacy_session;
#[cfg(feature = "gui")]
mod privacy_ui;
#[cfg(feature = "gui")]
mod rotation;
pub mod settings;
#[cfg(feature = "gui")]
pub mod settings_writer;
pub mod shortcuts;
pub mod slideshow;
pub mod slideshow_options;
#[cfg(feature = "gui")]
pub mod startup_profile;
#[cfg(feature = "gui")]
pub mod support_log;
#[cfg(feature = "gui")]
mod system_codecs;
#[cfg(feature = "gui")]
pub mod theme;
#[cfg(feature = "gui")]
pub mod ui_design;
#[cfg(feature = "gui")]
pub mod view_stats;
#[cfg(feature = "gui")]
pub mod viewer;
#[cfg(feature = "gui")]
mod window_chrome;
#[cfg(feature = "gui")]
pub mod windows;
#[cfg(all(feature = "gui", windows))]
mod windows_codecs;

#[cfg(feature = "gui")]
pub mod thumbnails;

#[cfg(feature = "gui")]
pub mod folder_tree;

#[cfg(feature = "gui")]
mod input_trace;
#[cfg(feature = "gui")]
mod wheel_navigation;

#[cfg(feature = "gui")]
pub mod widgets;

mod path_order;

#[cfg(feature = "gui")]
mod updates;
