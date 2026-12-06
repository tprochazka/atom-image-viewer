use crate::files::BUILTIN_FORMATS;
use std::{collections::BTreeSet, sync::OnceLock};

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
    #[cfg(windows)]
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

fn system_formats() -> &'static (Vec<SystemFormat>, BTreeSet<String>) {
    static SYSTEM: OnceLock<(Vec<SystemFormat>, BTreeSet<String>)> = OnceLock::new();
    SYSTEM.get_or_init(|| {
        #[cfg(windows)]
        let platform = crate::windows_codecs::formats();
        #[cfg(target_os = "linux")]
        let platform = crate::linux_codecs::formats();
        #[cfg(target_os = "macos")]
        let platform = crate::macos_codecs::formats();
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        let platform: anyhow::Result<Vec<SystemFormat>> = Ok(Vec::new());
        let mut formats = platform.unwrap_or_default();
        formats.retain(|format| !format.extensions.is_empty());
        formats.sort_by(|left, right| left.name.cmp(&right.name));
        let extensions = formats
            .iter()
            .flat_map(|format| format.extensions.iter().cloned())
            .collect();
        (formats, extensions)
    })
}

#[cfg(windows)]
fn installed_plugins() -> impl Iterator<Item = &'static crate::windows_codecs::Plugin> {
    let directory = crate::windows_codecs::executable_directory().ok();
    crate::windows_codecs::PLUGINS.iter().filter(move |plugin| {
        directory.as_deref().is_some_and(|directory| {
            crate::windows_codecs::plugin_path(directory, plugin.module).is_ok()
        })
    })
}

pub(crate) fn is_additional_extension(extension: &str) -> bool {
    if !valid_extension(extension) {
        return false;
    }
    let extensions = &system_formats().1;
    if extensions.contains(extension)
        || (extension.bytes().any(|byte| byte.is_ascii_uppercase())
            && extensions.contains(&extension.to_ascii_lowercase()))
    {
        return true;
    }
    #[cfg(windows)]
    if let Some(plugin) = crate::windows_codecs::plugin_for_extension(extension) {
        return crate::windows_codecs::executable_directory().is_ok_and(|directory| {
            crate::windows_codecs::plugin_path(&directory, plugin.module).is_ok()
        });
    }
    false
}

pub(crate) fn extensions() -> BTreeSet<String> {
    let mut extensions = system_formats().1.clone();
    extensions.extend(
        BUILTIN_FORMATS
            .iter()
            .flat_map(|(_, extensions)| extensions.iter().map(|extension| (*extension).to_owned())),
    );
    #[cfg(windows)]
    extensions.extend(installed_plugins().flat_map(|plugin| {
        plugin
            .extensions
            .iter()
            .map(|extension| (*extension).to_owned())
    }));
    extensions
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn system_associations() -> impl Iterator<Item = &'static str> {
    system_formats()
        .0
        .iter()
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
    for format in &system_formats().0 {
        let extensions: Vec<_> = format.extensions.iter().map(String::as_str).collect();
        add(&format.name, Source::System, &extensions, &|extension| {
            format.writable.iter().any(|writable| writable == extension)
        });
    }
    #[cfg(windows)]
    for plugin in installed_plugins() {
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
