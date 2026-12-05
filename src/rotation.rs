//! In-place rotation keeps the original container and publishes one completed file.
use crate::crop::Bounds;
use crate::localization::text as tr;
use crate::metadata::{self, set_tiff_orientation};
use crate::settings::ExifRotation;
use anyhow::{Context, Result, ensure};
use image::{DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, Limits};
use std::{
    borrow::Cow,
    fs::File,
    io::{Cursor, Seek, SeekFrom, Write},
    path::Path,
};

mod pixels;
mod tiff;

pub(crate) fn supports(path: &Path, format: Option<ImageFormat>) -> bool {
    let extension_format = if path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("jpe"))
    {
        Some(ImageFormat::Jpeg)
    } else {
        ImageFormat::from_path(path).ok()
    };
    format.is_some()
        && extension_format == format
        && matches!(
            format,
            Some(
                ImageFormat::Jpeg
                    | ImageFormat::Png
                    | ImageFormat::WebP
                    | ImageFormat::Tiff
                    | ImageFormat::Gif
                    | ImageFormat::Bmp
                    | ImageFormat::Ico
            )
        )
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(32768);
    limits.max_image_height = Some(32768);
    limits.max_alloc = Some(384 * 1024 * 1024);
    limits
}

#[allow(clippy::too_many_arguments)]
pub(super) fn write(
    source: &Path,
    output: &mut File,
    format: ImageFormat,
    clockwise: bool,
    orientation: u8,
    raw_size: (u32, u32),
    has_alpha: bool,
    mode: ExifRotation,
) -> Result<u8> {
    let bytes = metadata::read_photo_bytes(source)?;
    let rotated = metadata::rotated_orientation(u32::from(orientation), clockwise);
    match format {
        ImageFormat::Gif => {
            write_gif(&bytes, output, clockwise)?;
            return Ok(1);
        }
        ImageFormat::Ico => {
            write_ico(&bytes, output, clockwise)?;
            return Ok(1);
        }
        _ => {}
    }
    let use_metadata = match mode {
        ExifRotation::Always => true,
        ExifRotation::Never => false,
        ExifRotation::LossyOnly => match format {
            ImageFormat::Jpeg => true,
            ImageFormat::WebP => pixels::webp_is_lossy(&bytes)?,
            ImageFormat::Tiff => tiff::is_lossy(&bytes)?,
            _ => false,
        },
    };
    if !use_metadata {
        write_pixels(&bytes, output, format, clockwise, rotated)?;
        return Ok(1);
    }
    // Container edits avoid re-encoding and preserve all frames and their timing.
    let metadata_edit = match format {
        ImageFormat::Jpeg => metadata::jpeg_with_orientation(&bytes, rotated)
            .and_then(|encoded| Ok(output.write_all(&encoded)?)),
        ImageFormat::Png => write_png_orientation(&bytes, output, rotated),
        ImageFormat::WebP => write_webp_orientation(&bytes, output, rotated, raw_size, has_alpha),
        ImageFormat::Tiff => {
            return tiff::rotate(bytes, clockwise, rotated)
                .and_then(|encoded| Ok(output.write_all(&encoded)?))
                .map(|()| rotated as u8);
        }
        _ => {
            write_pixels(&bytes, output, format, clockwise, rotated)?;
            return Ok(1);
        }
    };
    if let Err(error) = metadata_edit {
        output.set_len(0)?;
        output.rewind()?;
        write_pixels(&bytes, output, format, clockwise, rotated).context(error)?;
        return Ok(1);
    }
    Ok(rotated as u8)
}

fn decode(bytes: &[u8], format: ImageFormat) -> Result<impl ImageDecoder + '_> {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits());
    Ok(reader.into_decoder()?)
}

fn rotate_pixels(mut decoder: impl ImageDecoder, clockwise: bool) -> Result<DynamicImage> {
    let orientation = decoder.orientation()?;
    let mut pixels = DynamicImage::from_decoder(decoder)?;
    pixels.apply_orientation(orientation);
    Ok(if clockwise {
        pixels.rotate90()
    } else {
        pixels.rotate270()
    })
}

fn write_pixels(
    bytes: &[u8],
    output: &mut File,
    format: ImageFormat,
    clockwise: bool,
    rotated: u16,
) -> Result<()> {
    match format {
        ImageFormat::Png => return pixels::write_png(bytes, output, rotated),
        ImageFormat::Tiff => return tiff::write_pixels(bytes, output, clockwise),
        ImageFormat::WebP
            if image::codecs::webp::WebPDecoder::new(Cursor::new(bytes))?.has_animation() =>
        {
            return pixels::write_animated_webp(bytes, output, rotated);
        }
        _ => {}
    }
    let mut decoder = decode(bytes, format)?;
    let metadata_supported = matches!(format, ImageFormat::Jpeg | ImageFormat::WebP);
    let (icc, exif) = if metadata_supported {
        (decoder.icc_profile()?, decoder.exif_metadata()?)
    } else {
        (None, None)
    };
    let pixels = rotate_pixels(decoder, clockwise)?;
    let exif = exif
        .as_deref()
        .and_then(|exif| pixels_exif(exif, pixels.width(), pixels.height()));
    match format {
        ImageFormat::Jpeg => encode_pixels(
            image::codecs::jpeg::JpegEncoder::new_with_quality(output, 95),
            &pixels,
            icc,
            exif,
        ),
        ImageFormat::WebP => encode_pixels(
            image::codecs::webp::WebPEncoder::new_lossless(output),
            &pixels,
            icc,
            exif,
        ),
        _ => Ok(pixels.write_to(output, format)?),
    }
}

fn pixels_exif(exif: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    // Re-encoded pixels require new dimensions and invalidate the old embedded thumbnail.
    let normalized = orientation_payload(Some(exif), 1).ok()?;
    crate::crop::crop_metadata::rewrite_exif(&normalized, width, height).ok()
}

fn encode_pixels(
    mut encoder: impl ImageEncoder,
    pixels: &DynamicImage,
    icc: Option<Vec<u8>>,
    exif: Option<Vec<u8>>,
) -> Result<()> {
    if let Some(icc) = icc {
        encoder.set_icc_profile(icc)?;
    }
    if let Some(exif) = exif {
        encoder.set_exif_metadata(exif)?;
    }
    encoder.write_image(
        pixels.as_bytes(),
        pixels.width(),
        pixels.height(),
        pixels.color().into(),
    )?;
    Ok(())
}

fn orientation_payload(existing: Option<&[u8]>, orientation: u16) -> Result<Vec<u8>> {
    const EMPTY_TIFF: &[u8] = b"II\x2a\0\x08\0\0\0\0\0\0\0\0\0";
    // Several older WebP writers keep the JPEG EXIF prefix. The WebP and PNG
    // decoders expect a TIFF header at the start of the actual profile.
    let tiff = existing.map(|b| b.strip_prefix(b"Exif\0\0").unwrap_or(b));
    set_tiff_orientation(tiff.unwrap_or(EMPTY_TIFF), orientation)
}

fn png_chunk(output: &mut File, name: [u8; 4], bytes: &[u8]) -> Result<()> {
    let mut crc = crc32fast::Hasher::new();
    crc.update(&name);
    crc.update(bytes);
    output.write_all(&u32::try_from(bytes.len())?.to_be_bytes())?;
    output.write_all(&name)?;
    output.write_all(bytes)?;
    output.write_all(&crc.finalize().to_be_bytes())?;
    Ok(())
}

fn write_png_orientation(bytes: &[u8], output: &mut File, orientation: u16) -> Result<()> {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    ensure!(bytes.starts_with(SIGNATURE), tr("invalid-png-header"));
    let mut tail = &bytes[SIGNATURE.len()..];
    let mut chunks = Vec::new();
    let mut exif = None;
    while !tail.is_empty() {
        let header = tail.get(..8).context(tr("invalid-png-header"))?;
        let len = u32::from_be_bytes(header[..4].try_into()?) as usize;
        let name = &header[4..];
        let chunk = tail
            .get(..len.checked_add(12).context(tr("invalid-png-header"))?)
            .context(tr("invalid-png-header"))?;
        tail = &tail[chunk.len()..];
        ensure!(chunks.len() < 65_536, tr("too-many-png-chunks"));
        if name == b"eXIf" {
            ensure!(exif.is_none(), tr("invalid-png-header"));
            exif = Some(&chunk[8..8 + len]);
        } else {
            chunks.push((name, chunk));
        }
        if name == b"IEND" {
            break;
        }
    }
    ensure!(
        chunks.last().is_some_and(|(name, _)| *name == b"IEND"),
        tr("invalid-png-header")
    );
    let profile = orientation_payload(exif, orientation)?;
    output.write_all(SIGNATURE)?;
    let mut written = false;
    for (name, chunk) in chunks {
        if !written && name == b"IDAT" {
            png_chunk(output, *b"eXIf", &profile)?;
            written = true;
        }
        output.write_all(chunk)?;
    }
    ensure!(written, tr("the-png-contains-no-image-data"));
    output.write_all(tail)?;
    Ok(())
}

fn riff_chunk(output: &mut impl Write, name: [u8; 4], bytes: &[u8]) -> Result<()> {
    output.write_all(&name)?;
    output.write_all(&u32::try_from(bytes.len())?.to_le_bytes())?;
    output.write_all(bytes)?;
    if !bytes.len().is_multiple_of(2) {
        output.write_all(&[0])?;
    }
    Ok(())
}

fn write_webp_orientation(
    bytes: &[u8],
    output: &mut File,
    orientation: u16,
    (width, height): (u32, u32),
    has_alpha: bool,
) -> Result<()> {
    let bad = || tr("the-image-cannot-be-rewritten-in-its-original-format");
    ensure!(
        bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
        bad()
    );
    let riff_len = u32::from_le_bytes(bytes[4..8].try_into()?) as usize;
    let mut tail = bytes
        .get(12..riff_len.checked_add(8).context(bad())?)
        .context(bad())?;
    let trailing = &bytes[8 + riff_len..];
    let mut chunks = Vec::new();
    let mut extended = None;
    let mut exif = None;
    while !tail.is_empty() {
        let header = tail.get(..8).context(bad())?;
        let name = &header[..4];
        let len = u32::from_le_bytes(header[4..].try_into()?) as usize;
        let chunk = tail
            .get(..len.checked_add(8 + len % 2).context(bad())?)
            .context(bad())?;
        tail = &tail[chunk.len()..];
        ensure!(chunks.len() < 65_536, bad());
        match name {
            b"VP8X" => {
                ensure!(extended.is_none() && len == 10 && chunks.is_empty(), bad());
                extended = Some(<[u8; 10]>::try_from(&chunk[8..18])?);
            }
            b"EXIF" => {
                ensure!(exif.is_none(), bad());
                exif = Some(&chunk[8..8 + len]);
            }
            _ => chunks.push((name, chunk)),
        }
    }
    let profile = orientation_payload(exif, orientation)?;
    let mut extended = extended.unwrap_or_else(|| {
        let mut header = [0; 10];
        header[0] = if has_alpha { 0x10 } else { 0 };
        header[4..7].copy_from_slice(&(width - 1).to_le_bytes()[..3]);
        header[7..10].copy_from_slice(&(height - 1).to_le_bytes()[..3]);
        header
    });
    extended[0] |= 0x08; // EXIF feature bit.
    output.write_all(b"RIFF\0\0\0\0WEBP")?;
    riff_chunk(output, *b"VP8X", &extended)?;
    let mut written = false;
    for (name, chunk) in chunks {
        if !written && name == b"XMP " {
            riff_chunk(output, *b"EXIF", &profile)?;
            written = true;
        }
        output.write_all(chunk)?;
    }
    if !written {
        riff_chunk(output, *b"EXIF", &profile)?;
    }
    let length = u32::try_from(output.stream_position()? - 8)?;
    output.write_all(trailing)?;
    output.seek(SeekFrom::Start(4))?;
    output.write_all(&length.to_le_bytes())?;
    Ok(())
}

fn write_gif(bytes: &[u8], output: &mut File, clockwise: bool) -> Result<()> {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::Indexed);
    options.check_frame_consistency(true);
    let mut decoder = options.read_info(Cursor::new(bytes))?;
    let size = [u32::from(decoder.width()), u32::from(decoder.height())];
    let background = decoder.bg_color();
    let mut encoder = gif::Encoder::new(
        &mut *output,
        size[1] as u16,
        size[0] as u16,
        decoder.global_palette().unwrap_or_default(),
    )?;
    encoder.set_repeat(decoder.repeat())?;
    let mut count = 0;
    while let Some(frame) = decoder.read_next_frame()? {
        let mut frame = frame.clone();
        let bounds = Bounds {
            x: u32::from(frame.left),
            y: u32::from(frame.top),
            width: u32::from(frame.width),
            height: u32::from(frame.height),
        }
        .rotated(size, clockwise)
        .context(tr("invalid-crop-coordinates"))?;
        let indices = image::GrayImage::from_raw(
            u32::from(frame.width),
            u32::from(frame.height),
            frame.buffer.into_owned(),
        )
        .context(tr("the-image-cannot-be-rewritten-in-its-original-format"))?;
        let indices = if clockwise {
            image::imageops::rotate90(&indices)
        } else {
            image::imageops::rotate270(&indices)
        };
        frame.left = bounds.x as u16;
        frame.top = bounds.y as u16;
        frame.width = bounds.width as u16;
        frame.height = bounds.height as u16;
        frame.interlaced = false;
        frame.buffer = Cow::Owned(indices.into_raw());
        encoder.write_frame(&frame)?;
        count += 1;
    }
    ensure!(
        count > 0,
        tr("the-image-cannot-be-rewritten-in-its-original-format")
    );
    encoder.into_inner()?;
    if let Some(background) = background {
        // gif::Encoder writes palette index zero in the logical screen header.
        output.seek(SeekFrom::Start(11))?;
        output.write_all(&[u8::try_from(background)?])?;
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn gif_rotation_keeps_frame_timing_and_disposal() {
    let mut source = Vec::new();
    let palette = [0, 0, 0, 255, 0, 0];
    let mut encoder = gif::Encoder::new(&mut source, 6, 4, &palette).unwrap();
    encoder.set_repeat(gif::Repeat::Finite(3)).unwrap();
    for (left, delay, dispose) in [
        (1, 7, gif::DisposalMethod::Background),
        (2, 19, gif::DisposalMethod::Previous),
    ] {
        encoder
            .write_frame(&gif::Frame {
                left,
                top: 1,
                width: 2,
                height: 1,
                delay,
                dispose,
                transparent: Some(0),
                buffer: Cow::Borrowed(&[0, 1]),
                ..Default::default()
            })
            .unwrap();
    }
    encoder.into_inner().unwrap();

    let mut output = tempfile::tempfile().unwrap();
    write_gif(&source, &mut output, true).unwrap();
    output.rewind().unwrap();
    let mut decoder = gif::DecodeOptions::new()
        .read_info(std::io::BufReader::new(output))
        .unwrap();
    assert_eq!((decoder.width(), decoder.height()), (4, 6));
    assert_eq!(decoder.repeat(), gif::Repeat::Finite(3));
    for (top, delay, dispose) in [
        (1, 7, gif::DisposalMethod::Background),
        (2, 19, gif::DisposalMethod::Previous),
    ] {
        let frame = decoder.read_next_frame().unwrap().unwrap();
        assert_eq!(
            (frame.left, frame.top, frame.width, frame.height),
            (2, top, 1, 2)
        );
        assert_eq!(
            (frame.delay, frame.dispose, frame.transparent),
            (delay, dispose, Some(0))
        );
        assert_eq!(frame.buffer.as_ref(), &[0, 1]);
    }
    assert!(decoder.read_next_frame().unwrap().is_none());
}

fn write_ico(bytes: &[u8], output: &mut File, clockwise: bool) -> Result<()> {
    use image::codecs::ico::{IcoEncoder, IcoFrame};
    let bad = || tr("the-image-cannot-be-rewritten-in-its-original-format");
    ensure!(bytes.starts_with(&[0, 0, 1, 0]) && bytes.len() >= 6, bad());
    let count = u16::from_le_bytes(bytes[4..6].try_into()?) as usize;
    ensure!((1..=1024).contains(&count), bad());
    let entries = bytes.get(6..6 + 16 * count).context(bad())?;
    let mut icons = Vec::with_capacity(count);
    for entry in entries.as_chunks::<16>().0 {
        let length = u32::from_le_bytes(entry[8..12].try_into()?) as usize;
        let offset = u32::from_le_bytes(entry[12..16].try_into()?) as usize;
        let data = bytes
            .get(offset..offset.checked_add(length).context(bad())?)
            .context(bad())?;
        // Decode one directory entry, so the ICO reader cannot silently pick only the largest.
        let mut single = vec![0, 0, 1, 0, 1, 0];
        single.extend_from_slice(&entry[..12]);
        single.extend_from_slice(&22u32.to_le_bytes());
        single.extend_from_slice(data);
        let image = rotate_pixels(decode(&single, ImageFormat::Ico)?, clockwise)?.into_rgba8();
        icons.push(IcoFrame::as_png(
            image.as_raw(),
            image.width(),
            image.height(),
            image::ExtendedColorType::Rgba8,
        )?);
    }
    IcoEncoder::new(output).encode_images(&icons)?;
    Ok(())
}
