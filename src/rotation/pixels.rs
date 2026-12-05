use super::{pixels_exif, riff_chunk};
use crate::{crop::Bounds, localization::text as tr};
use anyhow::{Context, Result, ensure};
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageEncoder};
use std::{
    borrow::Cow,
    fs::File,
    io::{Cursor, Seek, SeekFrom, Write},
};

pub(super) fn output_size((width, height): (u32, u32), orientation: u16) -> (u32, u32) {
    if orientation >= 5 {
        (height, width)
    } else {
        (width, height)
    }
}

fn orient_point((x, y): (u32, u32), (width, height): (u32, u32), orientation: u16) -> (u32, u32) {
    let right = width - 1 - x;
    let bottom = height - 1 - y;
    match orientation {
        2 => (right, y),
        3 => (right, bottom),
        4 => (x, bottom),
        5 => (y, x),
        6 => (bottom, x),
        7 => (bottom, right),
        8 => (y, right),
        _ => (x, y),
    }
}

pub(super) fn orient_samples<T: Copy + Default>(
    source: &[T],
    samples_per_pixel: usize,
    size: (u32, u32),
    orientation: u16,
) -> Result<Vec<T>> {
    let (width, height) = size;
    let length =
        usize::try_from(u64::from(width) * u64::from(height))?.checked_mul(samples_per_pixel);
    ensure!(
        length == Some(source.len()),
        tr("the-resulting-orientation-is-unexpected")
    );
    let (new_width, _) = output_size(size, orientation);
    let mut result = vec![T::default(); source.len()];
    for (index, pixel) in source.chunks_exact(samples_per_pixel).enumerate() {
        let point = (
            (index % width as usize) as u32,
            (index / width as usize) as u32,
        );
        let (x, y) = orient_point(point, size, orientation);
        let target = (y as usize * new_width as usize + x as usize) * samples_per_pixel;
        result[target..target + samples_per_pixel].copy_from_slice(pixel);
    }
    Ok(result)
}

pub(super) fn write_png(bytes: &[u8], output: &mut File, orientation: u16) -> Result<()> {
    let mut decoder = png::Decoder::new_with_limits(
        Cursor::new(bytes),
        png::Limits {
            bytes: 192 * 1024 * 1024,
        },
    );
    // Expand packed pixels to whole samples, without reducing 16-bit samples to 8 bits.
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info()?;
    let mut info = reader.info().clone();
    let size = (info.width, info.height);
    let (new_width, new_height) = output_size(size, orientation);
    let animation = info.animation_control.take();
    let separate_default = animation.is_some() && info.frame_control.take().is_none();
    let original_color = info.color_type;
    let original_depth = info.bit_depth;
    (info.color_type, info.bit_depth) = reader.output_color_type();
    if (original_color, original_depth) != (info.color_type, info.bit_depth) {
        info.sbit = None;
        info.bkgd = None;
    }
    info.trns = None;
    info.palette = None;
    info.interlaced = false;
    if orientation >= 5
        && let Some(density) = &mut info.pixel_dims
    {
        std::mem::swap(&mut density.xppu, &mut density.yppu);
    }
    info.exif_metadata = info
        .exif_metadata
        .as_deref()
        .and_then(|exif| pixels_exif(exif, new_width, new_height))
        .map(Cow::Owned);
    (info.width, info.height) = (new_width, new_height);
    let mut encoder = png::Encoder::with_info(output, info)?;
    if let Some(animation) = animation {
        encoder.set_animated(animation.num_frames, animation.num_plays)?;
        encoder.set_sep_def_img(separate_default)?;
    }
    let frame_count = animation.map_or(1, |a| a.num_frames);
    ensure!(frame_count <= 65_536, tr("too-many-png-chunks"));
    let capacity = reader
        .output_buffer_size()
        .filter(|n| *n <= 192 * 1024 * 1024)
        .context(tr("the-file-is-too-large-for-an-atomic"))?;
    let mut writer = encoder.write_header()?;
    let mut buffer = vec![0; capacity];
    for _ in 0..frame_count + u32::from(separate_default) {
        let frame = reader.next_frame(&mut buffer)?;
        let frame_size = (frame.width, frame.height);
        if let Some(control) = reader.info().frame_control {
            let Bounds {
                x,
                y,
                width,
                height,
            } = oriented_bounds(control, size, orientation)?;
            writer.reset_frame_position()?;
            writer.set_frame_dimension(width, height)?;
            writer.set_frame_position(x, y)?;
            writer.set_frame_delay(control.delay_num, control.delay_den)?;
            writer.set_blend_op(control.blend_op)?;
            writer.set_dispose_op(control.dispose_op)?;
        }
        let samples = frame.line_size / frame.width as usize;
        let pixels = orient_samples(
            &buffer[..frame.buffer_size()],
            samples,
            frame_size,
            orientation,
        )?;
        writer.write_image_data(&pixels)?;
    }
    writer.finish()?;
    Ok(())
}

fn oriented_bounds(
    control: png::FrameControl,
    size: (u32, u32),
    orientation: u16,
) -> Result<Bounds> {
    let (x, y) = (control.x_offset, control.y_offset);
    let right = x
        .checked_add(control.width)
        .filter(|right| *right <= size.0 && *right > x)
        .context(tr("invalid-png-header"))?
        - 1;
    let bottom = y
        .checked_add(control.height)
        .filter(|bottom| *bottom <= size.1 && *bottom > y)
        .context(tr("invalid-png-header"))?
        - 1;
    let (a, b) = orient_point((x, y), size, orientation);
    let (c, d) = orient_point((right, bottom), size, orientation);
    Ok(Bounds {
        x: a.min(c),
        y: b.min(d),
        width: a.abs_diff(c) + 1,
        height: b.abs_diff(d) + 1,
    })
}

fn riff_chunks(mut bytes: &[u8]) -> impl Iterator<Item = Result<(&[u8; 4], &[u8])>> {
    std::iter::from_fn(move || {
        if bytes.is_empty() {
            return None;
        }
        let input = std::mem::take(&mut bytes);
        Some((|| {
            let bad = || tr("the-image-cannot-be-rewritten-in-its-original-format");
            let header = input.get(..8).context(bad())?;
            let length = u32::from_le_bytes(header[4..8].try_into()?) as usize;
            let end = length.checked_add(8).context(bad())?;
            let padded = end.checked_add(length % 2).context(bad())?;
            bytes = input.get(padded..).context(bad())?;
            Ok((header[..4].try_into()?, &input[8..end]))
        })())
    })
}

fn webp_chunks(bytes: &[u8]) -> Result<impl Iterator<Item = Result<(&[u8; 4], &[u8])>>> {
    let bad = || tr("the-image-cannot-be-rewritten-in-its-original-format");
    ensure!(
        bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
        bad()
    );
    let len = u32::from_le_bytes(bytes[4..8].try_into()?) as usize;
    Ok(riff_chunks(
        bytes
            .get(12..len.checked_add(8).context(bad())?)
            .context(bad())?,
    ))
}

pub(super) fn webp_is_lossy(bytes: &[u8]) -> Result<bool> {
    for chunk in webp_chunks(bytes)? {
        match chunk? {
            (b"VP8 ", _) => return Ok(true),
            (b"ANMF", frame) => {
                let frame = frame
                    .get(16..)
                    .context(tr("the-image-cannot-be-rewritten-in-its-original-format"))?;
                for chunk in riff_chunks(frame) {
                    if chunk?.0 == b"VP8 " {
                        return Ok(true);
                    }
                }
            }
            _ => {}
        }
    }
    Ok(false)
}

pub(super) fn write_animated_webp(bytes: &[u8], output: &mut File, orientation: u16) -> Result<()> {
    let bad = || tr("the-image-cannot-be-rewritten-in-its-original-format");
    let mut decoder = image::codecs::webp::WebPDecoder::new(Cursor::new(bytes))?;
    let (width, height) = output_size(decoder.dimensions(), orientation);
    ensure!(
        u64::from(width) * u64::from(height) <= 16 * 1024 * 1024,
        tr("the-animated-frame-exceeds-the-16-mp-limit")
    );
    decoder.set_limits(super::limits())?;
    let mut frames = decoder.into_frames();
    let transform = image::metadata::Orientation::from_exif(orientation as u8).context(bad())?;
    let mut exif = None;
    for chunk in webp_chunks(bytes)? {
        if let (b"EXIF", payload) = chunk? {
            exif = pixels_exif(payload, width, height);
            break;
        }
    }
    output.write_all(b"RIFF\0\0\0\0WEBP")?;
    for chunk in webp_chunks(bytes)? {
        match chunk? {
            (b"VP8X", payload) => {
                let mut header: [u8; 10] = payload.try_into()?;
                header[0] |= 0x10; // Frame encoding uses RGBA, including fully transparent pixels.
                if exif.is_none() {
                    header[0] &= !0x08;
                }
                header[4..7].copy_from_slice(&(width - 1).to_le_bytes()[..3]);
                header[7..10].copy_from_slice(&(height - 1).to_le_bytes()[..3]);
                riff_chunk(output, *b"VP8X", &header)?;
            }
            (b"ANMF", payload) => {
                let original = payload.get(..16).context(bad())?;
                let mut frame =
                    DynamicImage::ImageRgba8(frames.next().context(bad())??.into_buffer());
                frame.apply_orientation(transform);
                let mut encoded = Vec::new();
                image::codecs::webp::WebPEncoder::new_lossless(&mut encoded).write_image(
                    frame.as_bytes(),
                    width,
                    height,
                    image::ExtendedColorType::Rgba8,
                )?;
                let mut rotated = Vec::with_capacity(encoded.len() + 4);
                let mut header = [0; 16];
                header[6..9].copy_from_slice(&(width - 1).to_le_bytes()[..3]);
                header[9..12].copy_from_slice(&(height - 1).to_le_bytes()[..3]);
                header[12..15].copy_from_slice(&original[12..15]);
                // Frames from the decoder are already composited, so each replaces the full canvas.
                header[15] = 2;
                rotated.extend_from_slice(&header);
                let frame_chunk = webp_chunks(&encoded)?.next().context(bad())??;
                ensure!(frame_chunk.0 == b"VP8L", bad());
                riff_chunk(&mut rotated, *frame_chunk.0, frame_chunk.1)?;
                riff_chunk(output, *b"ANMF", &rotated)?;
            }
            (b"EXIF", _) => {
                if let Some(exif) = &exif {
                    riff_chunk(output, *b"EXIF", exif)?;
                }
            }
            (name, payload) => riff_chunk(output, *name, payload)?,
        }
        ensure!(
            output.stream_position()? <= crate::metadata::MAX_REWRITE_BYTES,
            tr("the-file-is-too-large-for-an-atomic")
        );
    }
    ensure!(frames.next().is_none(), bad());
    let length = u32::try_from(output.stream_position()? - 8)?;
    output.seek(SeekFrom::Start(4))?;
    output.write_all(&length.to_le_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn physical_apng_rotation_preserves_subframes_and_exact_timing() {
        let mut bytes = vec![];
        let mut encoder = png::Encoder::new(&mut bytes, 5, 3);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_animated(2, 3).unwrap();
        let mut writer = encoder.write_header().unwrap();
        writer.set_frame_delay(1, 37).unwrap();
        writer.write_image_data(&[3; 60]).unwrap();
        writer.set_frame_position(0, 0).unwrap();
        writer.set_frame_dimension(2, 1).unwrap();
        writer.set_frame_position(1, 1).unwrap();
        writer.set_frame_delay(19, 300).unwrap();
        writer.set_dispose_op(png::DisposeOp::Previous).unwrap();
        writer.set_blend_op(png::BlendOp::Over).unwrap();
        writer.write_image_data(&[1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
        writer.finish().unwrap();

        let mut output = tempfile::tempfile().unwrap();
        write_png(&bytes, &mut output, 6).unwrap();
        output.rewind().unwrap();
        let mut reader = png::Decoder::new(std::io::BufReader::new(output))
            .read_info()
            .unwrap();
        let info = reader.info();
        assert_eq!((info.width, info.height), (3, 5));
        let animation = info.animation_control.unwrap();
        assert_eq!((animation.num_frames, animation.num_plays), (2, 3));
        let mut buffer = [0; 60];
        reader.next_frame(&mut buffer).unwrap();
        let control = reader.info().frame_control.unwrap();
        assert_eq!((control.delay_num, control.delay_den), (1, 37));
        let frame = reader.next_frame(&mut buffer).unwrap();
        let control = reader.info().frame_control.unwrap();
        assert_eq!(
            (
                frame.width,
                frame.height,
                control.x_offset,
                control.y_offset
            ),
            (1, 2, 1, 1)
        );
        assert_eq!((control.delay_num, control.delay_den), (19, 300));
        assert_eq!(control.dispose_op, png::DisposeOp::Previous);
        assert_eq!(control.blend_op, png::BlendOp::Over);
        assert_eq!(&buffer[..frame.buffer_size()], &[1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn webp_compression_is_read_from_frames_and_animation_can_rotate_pixels() {
        let lossy = [
            0x52, 0x49, 0x46, 0x46, 0x34, 0, 0, 0, 0x57, 0x45, 0x42, 0x50, 0x56, 0x50, 0x38, 0x20,
            0x28, 0, 0, 0, 0x90, 1, 0, 0x9d, 1, 0x2a, 5, 0, 3, 0, 1, 0x40, 0x26, 0x25, 0x88, 2,
            0x74, 0xba, 0, 3, 0x98, 0, 0xfe, 0xf7, 0x0d, 0x6f, 0xda, 0x98, 0x24, 0x8c, 0xa5, 0xff,
            0xc6, 0xf8, 0x82, 0xf6, 0xa4, 0xc0, 0, 0,
        ];
        assert!(webp_is_lossy(&lossy).unwrap());
        let mut animated = b"RIFF\0\0\0\0WEBP".to_vec();
        riff_chunk(&mut animated, *b"VP8X", &[2, 0, 0, 0, 4, 0, 0, 2, 0, 0]).unwrap();
        riff_chunk(&mut animated, *b"ANIM", &[0, 0, 0, 0, 3, 0]).unwrap();
        let mut expected = Vec::new();
        for (color, delay) in [([30, 70, 100, 255], 60), ([189, 4, 0, 255], 170)] {
            let mut frame = image::RgbaImage::from_pixel(5, 3, image::Rgba([4, 5, 6, 255]));
            frame.put_pixel(1, 0, image::Rgba(color));
            let mut encoded = vec![];
            image::codecs::webp::WebPEncoder::new_lossless(&mut encoded)
                .write_image(&frame, 5, 3, image::ExtendedColorType::Rgba8)
                .unwrap();
            let mut envelope = vec![0, 0, 0, 0, 0, 0, 4, 0, 0, 2, 0, 0, delay, 0, 0, 2];
            envelope.extend_from_slice(&encoded[12..]);
            riff_chunk(&mut animated, *b"ANMF", &envelope).unwrap();
            expected.push((image::imageops::rotate90(&frame), delay));
        }
        let length = animated.len() as u32 - 8;
        animated[4..8].copy_from_slice(&length.to_le_bytes());
        assert!(!webp_is_lossy(&animated).unwrap());
        let mut output = tempfile::tempfile().unwrap();
        write_animated_webp(&animated, &mut output, 6).unwrap();
        output.rewind().unwrap();
        let mut result = Vec::new();
        output.read_to_end(&mut result).unwrap();
        let decoder = image::codecs::webp::WebPDecoder::new(Cursor::new(&result)).unwrap();
        assert!(
            matches!(decoder.loop_count(), image::metadata::LoopCount::Finite(n) if n.get() == 3)
        );
        let mut frames = decoder.into_frames();
        for (pixels, delay) in expected {
            let frame = frames.next().unwrap().unwrap();
            assert_eq!(frame.buffer(), &pixels);
            assert_eq!(frame.delay().numer_denom_ms(), (u32::from(delay), 1));
        }
        assert!(frames.next().is_none());
        let mut mixed = b"RIFF\0\0\0\0WEBP".to_vec();
        let mut envelope = vec![0; 16];
        envelope.extend_from_slice(&lossy[12..]);
        riff_chunk(&mut mixed, *b"ANMF", &envelope).unwrap();
        let length = mixed.len() as u32 - 8;
        mixed[4..8].copy_from_slice(&length.to_le_bytes());
        assert!(webp_is_lossy(&mixed).unwrap());
    }
}
