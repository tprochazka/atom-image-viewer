use std::{fs::File, os::unix::fs::FileExt};

use anyhow::{Context, ensure};
use image::{DynamicImage, RgbImage, metadata::Orientation};
use libjpeg_turbo_rs::{ColorSpace, DecodeLimits, Decoder, PixelFormat, ScalingFactor};
use zune_core::{bytestream::ZCursor, options::DecoderOptions};

use super::{DecodedFrame, MAX_DECODE_BYTES, MAX_IMAGE_DIMENSION};

const HEADER_BYTES: u64 = 64 * 1024;
const MAX_COMPRESSED_BYTES: u64 = 64 * 1024 * 1024;

/// None leaves the original reader untouched. On a failed scaled decode,
/// return the compressed bytes so the regular decoder can reuse them.
pub(super) fn try_decode(
    file: &File,
    len: u64,
    request: u64,
) -> Option<Result<DecodedFrame, Vec<u8>>> {
    if len == 0 || len > MAX_COMPRESSED_BYTES {
        return None;
    }
    let mut bytes = vec![0; len.min(HEADER_BYTES) as usize];
    file.read_exact_at(&mut bytes, 0).ok()?;
    let header_limits = DecoderOptions::default()
        .set_max_width(MAX_IMAGE_DIMENSION as usize)
        .set_max_height(MAX_IMAGE_DIMENSION as usize);
    let mut header =
        zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(bytes.as_slice()), header_limits);
    header.decode_headers().ok()?;
    let info = header.info()?;
    let dimensions = (u32::from(info.width), u32::from(info.height));
    if !super::large_jpeg(dimensions)
        || info.sof.is_progressive()
        || !matches!(info.components, 1 | 3)
    {
        return None;
    }
    let orientation = info
        .exif_data
        .as_deref()
        .and_then(Orientation::from_exif_chunk)
        .unwrap_or(Orientation::NoTransforms);

    let _span = crate::startup_profile::span_request("jpeg_native_preview", request);
    // Reuse the prefix when reading the rest from the same file handle.
    let prefix = bytes.len();
    bytes.resize(len as usize, 0);
    file.read_exact_at(&mut bytes[prefix..], prefix as u64)
        .ok()?;
    Some(match decode(&bytes, dimensions, orientation) {
        Ok(frame) => Ok(frame),
        Err(_) => Err(bytes),
    })
}

fn decode(
    bytes: &[u8],
    dimensions: (u32, u32),
    orientation: Orientation,
) -> anyhow::Result<DecodedFrame> {
    let limits = DecodeLimits {
        max_width: MAX_IMAGE_DIMENSION as usize,
        max_height: MAX_IMAGE_DIMENSION as usize,
        max_pixels: 128_000_000,
        max_scans: 1,
        max_memory: Some(MAX_DECODE_BYTES - bytes.len() as u64),
    };
    let width = dimensions.0.max(dimensions.1);
    // Use the same power-of-two preview sizes as WIC.
    let divisor = width.div_ceil(4096).next_power_of_two().min(8);
    let scale = ScalingFactor::try_new(1, divisor)?;
    let decoder = Decoder::new_with_limits(bytes, limits)?
        .with_scale(scale)
        .with_output_format(PixelFormat::Rgb);
    let header = decoder.header();
    ensure!(
        (u32::from(header.width), u32::from(header.height)) == dimensions
            && header.precision == 8
            && !header.is_lossless
            && !header.is_progressive
            && matches!(
                decoder.jpeg_color_space(),
                ColorSpace::Grayscale | ColorSpace::Rgb | ColorSpace::YCbCr
            ),
        "Unsupported JPEG preview",
    );
    let frame = decoder.decode_image()?;
    let pixels = RgbImage::from_raw(
        frame.width.try_into()?,
        frame.height.try_into()?,
        frame.data,
    )
    .context("Invalid JPEG preview buffer")?;
    Ok(DecodedFrame {
        pixels: DynamicImage::ImageRgb8(pixels),
        dimensions,
        orientation,
        reduced: true,
    })
}
