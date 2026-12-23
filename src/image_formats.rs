use crate::files::BUILTIN_FORMATS;
use std::{
    collections::BTreeSet,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

pub(crate) struct SystemFormat {
    pub name: String,
    pub extensions: Vec<String>,
    pub writable: Vec<String>,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub associations: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Source {
    BuiltIn,
    System,
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    Plugin,
}

pub(crate) struct FormatRow {
    pub name: String,
    pub extensions: String,
    pub source: Source,
    pub writable: bool,
    pub exif: bool,
}

fn valid_extension(extension: &str) -> bool {
    !extension.is_empty()
        && extension.len() <= 32
        && extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

pub(crate) fn normalized_extension(extension: &str) -> Option<String> {
    let extension = extension.trim().trim_start_matches('.');
    valid_extension(extension).then(|| extension.to_ascii_lowercase())
}

type Inventory = (Vec<SystemFormat>, BTreeSet<String>);

fn system_formats() -> Option<&'static Inventory> {
    static SYSTEM: OnceLock<Inventory> = OnceLock::new();
    static LAST_FAILURE: Mutex<Option<Instant>> = Mutex::new(None);
    if let Some(inventory) = SYSTEM.get() {
        return Some(inventory);
    }
    let mut last_failure = LAST_FAILURE.lock().unwrap();
    if SYSTEM.get().is_none() {
        // A temporary platform API failure should not hide formats indefinitely
        // or trigger another enumeration for every file in a running scan.
        if last_failure.is_some_and(|failed| failed.elapsed() < Duration::from_secs(1)) {
            return None;
        }
        #[cfg(windows)]
        let platform = crate::windows_codecs::formats();
        #[cfg(target_os = "linux")]
        let platform = crate::linux_codecs::formats();
        #[cfg(target_os = "macos")]
        let platform = crate::macos_codecs::formats();
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        let platform: anyhow::Result<Vec<SystemFormat>> = Ok(Vec::new());
        let Ok(mut formats) = platform else {
            *last_failure = Some(Instant::now());
            return None;
        };
        formats.retain(|format| !format.extensions.is_empty());
        formats.sort_by(|left, right| left.name.cmp(&right.name));
        let extensions = formats
            .iter()
            .flat_map(|format| format.extensions.iter().cloned())
            .collect();
        SYSTEM.get_or_init(|| (formats, extensions));
    }
    SYSTEM.get()
}

pub(crate) fn is_additional_extension(extension: &str) -> bool {
    if !valid_extension(extension) {
        return false;
    }
    if system_formats().is_some_and(|(_, extensions)| {
        extensions.contains(extension)
            || (extension.bytes().any(|byte| byte.is_ascii_uppercase())
                && extensions.contains(&extension.to_ascii_lowercase()))
    }) {
        return true;
    }
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    if let Some(plugin) = crate::codec_plugins::plugin_for_extension(extension) {
        return crate::codec_plugins::installed_plugins()
            .any(|installed| installed.module == plugin.module);
    }
    false
}

#[cfg(any(not(windows), test))]
pub(crate) fn extensions() -> BTreeSet<String> {
    let mut extensions = available_extensions(system_formats());
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    extensions.extend(crate::codec_plugins::PLUGINS.iter().flat_map(|plugin| {
        plugin
            .extensions
            .iter()
            .map(|extension| (*extension).to_owned())
    }));
    extensions
}

#[cfg(windows)]
pub(crate) fn registration_extensions() -> (BTreeSet<String>, bool) {
    let inventory = system_formats();
    (available_extensions(inventory), inventory.is_some())
}

fn available_extensions(inventory: Option<&Inventory>) -> BTreeSet<String> {
    let mut extensions = inventory
        .map(|(_, extensions)| extensions.clone())
        .unwrap_or_default();
    extensions.extend(
        BUILTIN_FORMATS
            .iter()
            .flat_map(|(_, extensions)| extensions.iter().map(|extension| (*extension).to_owned())),
    );
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    extensions.extend(
        crate::codec_plugins::installed_plugins().flat_map(|plugin| {
            plugin
                .extensions
                .iter()
                .map(|extension| (*extension).to_owned())
        }),
    );
    extensions
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn system_associations() -> impl Iterator<Item = &'static str> {
    system_formats()
        .into_iter()
        .flat_map(|(formats, _)| formats)
        .flat_map(|format| format.associations.iter().map(String::as_str))
}

fn exif_readable(extension: &str) -> bool {
    // The info panel reads these containers with kamadak-exif, independently
    // of the codec that supplies the pixels. Individual files may lack EXIF.
    matches!(
        extension,
        "jpg"
            | "jpeg"
            | "jpe"
            | "jfif"
            | "exif"
            | "tif"
            | "tiff"
            | "png"
            | "webp"
            | "heif"
            | "heic"
            | "hif"
            | "heics"
            | "heifs"
            | "avif"
            | "avifs"
            | "dng"
    )
}

pub(crate) fn rows() -> Vec<FormatRow> {
    let mut rows = Vec::new();
    let mut add = |name: &str, source, extensions: &[&str], writable: &dyn Fn(&str) -> bool| {
        for (can_write, exif) in [(true, true), (true, false), (false, true), (false, false)] {
            let extensions = extensions
                .iter()
                .filter(|ext| writable(ext) == can_write && exif_readable(ext) == exif)
                .map(|ext| format!(".{ext}"))
                .collect::<Vec<_>>()
                .join(", ");
            if !extensions.is_empty() {
                rows.push(FormatRow {
                    name: name.to_owned(),
                    extensions,
                    source,
                    writable: can_write,
                    exif,
                });
            }
        }
    };
    for (name, extensions) in BUILTIN_FORMATS {
        add(name, Source::BuiltIn, extensions, &|_| true);
    }
    for format in system_formats()
        .into_iter()
        .flat_map(|(formats, _)| formats)
    {
        let extensions: Vec<_> = format.extensions.iter().map(String::as_str).collect();
        add(&format.name, Source::System, &extensions, &|extension| {
            format.writable.iter().any(|writable| writable == extension)
        });
    }
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    for plugin in crate::codec_plugins::installed_plugins() {
        add(plugin.name, Source::Plugin, plugin.extensions, &|_| false);
    }
    rows
}

#[cfg(all(test, windows))]
#[test]
fn browse_extensions_and_table_agree_with_registered_wic_decoders() {
    let rows = rows();
    assert!(
        rows.iter()
            .any(|row| row.source == Source::BuiltIn && row.extensions == ".png")
    );
    let png = rows
        .iter()
        .find(|row| row.source == Source::System && row.extensions == ".png")
        .unwrap();
    assert!(png.writable && png.exif);
    for extension in system_formats()
        .unwrap()
        .1
        .iter()
        .filter(|extension| extension.as_str() == "jxl")
    {
        assert!(is_additional_extension("JXL"));
        assert!(extensions().contains(extension));
        assert!(
            rows.iter()
                .any(|row| row.extensions == ".jxl" && row.source == Source::System)
        );
    }
}
