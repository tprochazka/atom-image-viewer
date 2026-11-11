#[cfg(feature = "gui")]
pub mod animation;
pub mod catalog;
#[cfg(feature = "gui")]
pub mod deletion;
#[cfg(all(feature = "gui", windows))]
mod deletion_windows;
pub mod files;
pub mod identity;
#[cfg(feature = "gui")]
pub mod library;
#[cfg(feature = "gui")]
pub mod media;
#[cfg(feature = "gui")]
pub mod media_keys;
pub mod metadata;
#[cfg(feature = "gui")]
pub mod native_dialog;
pub mod path_display;
pub mod privacy;
pub mod settings;
pub mod slideshow;
pub mod slideshow_options;
#[cfg(feature = "gui")]
pub mod viewer;
#[cfg(feature = "gui")]
pub mod windows;
