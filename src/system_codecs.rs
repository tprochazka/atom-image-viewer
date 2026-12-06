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
}

pub(crate) fn decode(
    file: &File,
    _path: &Path,
    _longest_side: Option<u32>,
) -> anyhow::Result<(DynamicImage, Orientation)> {
    #[cfg(windows)]
    return crate::windows_codecs::decode(file, _path, _longest_side)
        .map(|pixels| (pixels, Orientation::NoTransforms));
    #[cfg(target_os = "linux")]
    return crate::linux_codecs::decode(file);
    #[cfg(target_os = "macos")]
    return crate::macos_codecs::decode(file);
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = file;
        anyhow::bail!("System image decoding is unavailable on this platform")
    }
}
