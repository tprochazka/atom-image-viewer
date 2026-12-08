use image::{DynamicImage, ImageFormat, metadata::Orientation};
use std::{fs::File, path::Path};

pub(crate) fn needs_fallback(path: &Path, format: Option<ImageFormat>) -> bool {
    // DNG and some camera RAWs share TIFF's signature. The standard TIFF
    // decoder may otherwise return an embedded preview instead of the photo.
    match format {
        Some(ImageFormat::Tiff) => path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| !crate::files::is_builtin_extension(ext)),
        Some(format) => !format.reading_enabled(),
        None => true,
    }
}

pub(crate) fn rgba_len(width: u32, height: u32) -> Option<usize> {
    if width == 0 || height == 0 || width > 32768 || height > 32768 {
        return None;
    }
    let len = u64::from(width) * u64::from(height) * 4;
    (len <= 384 * 1024 * 1024).then_some(len as usize)
}

pub(crate) fn thumbnail_dimensions(
    width: u32,
    height: u32,
    longest_side: Option<u32>,
) -> (u32, u32) {
    let longest = width.max(height);
    match longest_side {
        Some(side) if side > 0 && side < longest => {
            let scale = |dimension| {
                ((u64::from(dimension) * u64::from(side) + u64::from(longest / 2))
                    / u64::from(longest))
                .max(1) as u32
            };
            (scale(width), scale(height))
        }
        _ => (width, height),
    }
}

#[cfg(all(test, any(windows, target_os = "macos", target_os = "linux")))]
mod tests {
    use super::*;

    #[test]
    fn raw_tiff_containers_use_the_system_decoder() {
        assert!(needs_fallback(
            Path::new("photo.DNG"),
            Some(ImageFormat::Tiff)
        ));
        assert!(!needs_fallback(
            Path::new("photo.tiff"),
            Some(ImageFormat::Tiff)
        ));
        assert!(!needs_fallback(
            Path::new("photo.jpg"),
            Some(ImageFormat::Jpeg)
        ));
        assert!(needs_fallback(Path::new("photo.heic"), None));
    }

    #[test]
    fn thumbnail_dimensions_preserve_aspect_ratio_without_upscaling() {
        assert_eq!(thumbnail_dimensions(800, 1200, Some(30)), (20, 30));
        assert_eq!(thumbnail_dimensions(1200, 1, Some(30)), (30, 1));
        assert_eq!(thumbnail_dimensions(20, 30, Some(100)), (20, 30));
    }
}

pub(crate) fn decode(
    file: &File,
    _path: &Path,
    _longest_side: Option<u32>,
) -> anyhow::Result<(DynamicImage, Orientation)> {
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    {
        use crate::codec_plugins;
        use anyhow::Context as _;
        let plugin = _path
            .extension()
            .and_then(|ext| ext.to_str())
            .and_then(codec_plugins::plugin_for_extension);
        let decode_plugin = |plugin| {
            codec_plugins::decode(file, plugin, _longest_side)
                .map(|pixels| (pixels, Orientation::NoTransforms))
        };
        let decode_system = || {
            #[cfg(windows)]
            return crate::windows_codecs::decode_wic(file, _longest_side);
            #[cfg(target_os = "linux")]
            return crate::linux_codecs::decode(file, _longest_side);
            #[cfg(target_os = "macos")]
            return crate::macos_codecs::decode(file, _longest_side);
        };
        // Prefer the same SVG renderer on every platform, including for
        // thumbnails. Other formats still try the operating system first.
        if let Some(plugin) = plugin
            && codec_plugins::has_svg_renderer(_path)
        {
            return decode_plugin(plugin).or_else(|error| decode_system().context(error));
        }
        decode_system().or_else(|error| {
            let Some(plugin) = plugin else {
                return Err(error);
            };
            decode_plugin(plugin).with_context(|| {
                format!(
                    "system decoder failed ({error}); optional codec {}",
                    plugin.module
                )
            })
        })
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = file;
        anyhow::bail!("System image decoding is unavailable on this platform")
    }
}
