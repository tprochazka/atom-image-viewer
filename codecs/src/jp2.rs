use hayro_jpeg2000::{DecodeSettings, Image};
use image::{ColorType, DynamicImage, ImageDecoder, RgbaImage};
use moxcms::{ColorProfile, Layout, TransformOptions};

pub(super) fn decode(input: &[u8]) -> Option<RgbaImage> {
    decode_at_size(input, 0)
}

pub(super) fn decode_at_size(input: &[u8], longest_side: u32) -> Option<RgbaImage> {
    let settings = DecodeSettings {
        target_resolution: (longest_side != 0).then_some((longest_side, longest_side)),
        ..Default::default()
    };
    let mut decoder = Image::new(input, &settings).ok()?;
    let (width, height) = decoder.dimensions();
    let len = super::rgba_len(width, height)?;
    // Hayro has no allocator budget. Leave headroom for its 32-bit component
    // buffers, tile work, and the final pixels. Serialize this optional codec
    // so several large gallery requests cannot multiply its working set.
    const WORKING_SET_ESTIMATE_LIMIT: u64 = 768 * 1024 * 1024;
    if u64::from(width) * u64::from(height) * 32 > WORKING_SET_ESTIMATE_LIMIT {
        return None;
    }
    static DECODING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _decoding = DECODING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let profile = decoder.icc_profile().ok().flatten();
    let decoded = DynamicImage::from_decoder(decoder).ok()?;

    // The codec ABI delivers RGBA8 without metadata. Convert a valid embedded
    // profile here so the viewer receives display-ready sRGB pixels.
    if let Some(profile) = profile.and_then(|bytes| ColorProfile::new_from_slice(&bytes).ok()) {
        let layout = match decoded.color() {
            ColorType::L8 => Layout::Gray,
            ColorType::La8 => Layout::GrayAlpha,
            ColorType::Rgb8 => Layout::Rgb,
            ColorType::Rgba8 => Layout::Rgba,
            _ => return Some(decoded.into_rgba8()),
        };
        let transform = profile.create_transform_8bit(
            layout,
            &ColorProfile::new_srgb(),
            Layout::Rgba,
            TransformOptions::default(),
        );
        if let Ok(transform) = transform {
            let mut rgba = vec![255; len];
            if transform.transform(decoded.as_bytes(), &mut rgba).is_ok() {
                return RgbaImage::from_raw(width, height, rgba);
            }
        }
    }

    Some(decoded.into_rgba8())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_lossless_jp2_and_j2k() {
        let container = include_bytes!("../tests/fixtures/synthetic.jp2");
        let codestream = include_bytes!("../tests/fixtures/synthetic.j2k");
        assert!(container.starts_with(b"\x00\x00\x00\x0CjP  "));
        assert!(codestream.starts_with(b"\xFF\x4F\xFF\x51"));
        let jp2 = decode(container).unwrap();
        let j2k = decode(codestream).unwrap();
        assert_eq!(jp2, j2k);
        assert_eq!(jp2.dimensions(), (256, 160));
        assert_eq!(jp2.get_pixel(190, 110).0, [190, 110, 164, 255]);
    }

    #[test]
    fn preserves_jp2_alpha() {
        let image = decode(include_bytes!("../tests/fixtures/alpha.jp2")).unwrap();
        assert_eq!(image.get_pixel(8, 8).0, [216, 64, 32, 96]);
    }

    #[test]
    fn uses_jpeg2000_resolution_levels_for_thumbnails() {
        let input = include_bytes!("../tests/fixtures/synthetic.j2k");
        let image = decode_at_size(input, 64).unwrap();
        assert!(image.width() < 256);
        assert!(image.height() < 160);
    }
}
