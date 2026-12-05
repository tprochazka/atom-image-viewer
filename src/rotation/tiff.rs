//! Rotate every top-level TIFF page without copying or recompressing its strips.
use crate::localization::text as tr;
use crate::metadata::rotated_orientation;
use ::tiff::{
    ColorType,
    decoder::{Decoder, DecodingResult},
    encoder::{Compression, DeflateLevel, TiffEncoder, TiffKind, colortype},
    tags::Tag,
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::HashSet,
    fs::File,
    io::{Cursor, Seek, Write},
};

struct Layout {
    little: bool,
    wide: bool,
}

impl Layout {
    fn offset_size(&self) -> usize {
        if self.wide { 8 } else { 4 }
    }
    fn count_size(&self) -> usize {
        if self.wide { 8 } else { 2 }
    }
    fn entry_size(&self) -> usize {
        4 + 2 * self.offset_size()
    }

    fn read(&self, bytes: &[u8], at: usize, size: usize) -> Result<u64> {
        let slice = bytes
            .get(at..at.checked_add(size).context(tr("invalid-exif-offset"))?)
            .context(tr("invalid-exif-offset"))?;
        let mut word = [0; 8];
        if self.little {
            word[..size].copy_from_slice(slice);
            Ok(u64::from_le_bytes(word))
        } else {
            word[8 - size..].copy_from_slice(slice);
            Ok(u64::from_be_bytes(word))
        }
    }

    fn write(&self, bytes: &mut [u8], at: usize, size: usize, value: u64) -> Result<()> {
        ensure!(
            size == 8 || value < (1u64 << (size * 8)),
            tr("the-file-is-too-large-for-an-atomic")
        );
        let dest = &mut bytes[at..at + size];
        if self.little {
            dest.copy_from_slice(&value.to_le_bytes()[..size]);
        } else {
            dest.copy_from_slice(&value.to_be_bytes()[8 - size..]);
        }
        Ok(())
    }
}

pub(super) fn rotate(
    mut bytes: Vec<u8>,
    clockwise: bool,
    first_orientation: u16,
) -> Result<Vec<u8>> {
    let bad = || tr("invalid-exif-table");
    let little = match bytes.get(..2) {
        Some(b"II") => true,
        Some(b"MM") => false,
        _ => anyhow::bail!(bad()),
    };
    let mut layout = Layout {
        little,
        wide: false,
    };
    layout.wide = match layout.read(&bytes, 2, 2)? {
        42 => false,
        43 => {
            ensure!(
                layout.read(&bytes, 4, 2)? == 8 && layout.read(&bytes, 6, 2)? == 0,
                bad()
            );
            true
        }
        _ => anyhow::bail!(bad()),
    };
    let offset_size = layout.offset_size();
    let count_size = layout.count_size();
    let entry_size = layout.entry_size();
    let mut link = if layout.wide { 8 } else { 4 };
    let mut offset = usize::try_from(layout.read(&bytes, link, offset_size)?)?;
    let original_len = bytes.len();
    let mut pages = HashSet::new();
    while offset != 0 {
        ensure!(offset >= if layout.wide { 16 } else { 8 }, bad());
        ensure!(pages.len() < 4096 && pages.insert(offset), bad());
        let count = usize::try_from(layout.read(&bytes, offset, count_size)?)?;
        ensure!(count <= 4096, tr("too-many-exif-fields"));
        let start = offset + count_size;
        let end = start + count * entry_size;
        ensure!(
            end.checked_add(offset_size)
                .is_some_and(|end| end <= original_len),
            bad()
        );
        let next = usize::try_from(layout.read(&bytes, end, offset_size)?)?;
        let mut existing = None;
        let mut insertion = end;
        for entry in (start..end).step_by(entry_size) {
            let tag = layout.read(&bytes, entry, 2)?;
            if tag == 274 {
                ensure!(existing.replace(entry).is_none(), bad());
            } else if tag > 274 && insertion == end {
                insertion = entry;
            }
        }
        let orientation = if pages.len() == 1 {
            first_orientation
        } else {
            let old = match existing {
                Some(entry) if layout.read(&bytes, entry + 4, offset_size)? == 1 => {
                    let format = layout.read(&bytes, entry + 2, 2)?;
                    let size = match format {
                        1 => 1,
                        3 => 2,
                        4 => 4,
                        _ => 0,
                    };
                    if size == 0 {
                        1
                    } else {
                        layout.read(&bytes, entry + 4 + offset_size, size)?
                    }
                }
                _ => 1,
            };
            rotated_orientation(
                if (1..=8).contains(&old) {
                    old as u32
                } else {
                    1
                },
                clockwise,
            )
        };
        if let Some(entry) = existing {
            write_orientation_entry(&layout, &mut bytes, entry, orientation)?;
            link = end;
        } else {
            // Append a new IFD rather than shifting any value or pixel offsets.
            let new_offset = bytes.len().next_multiple_of(offset_size);
            let table_len = count_size + (count + 1) * entry_size + offset_size;
            ensure!(
                new_offset + table_len <= 512 * 1024 * 1024,
                tr("the-file-is-too-large-for-an-atomic")
            );
            bytes.resize(new_offset + table_len, 0);
            layout.write(&mut bytes, new_offset, count_size, (count + 1) as u64)?;
            let new_start = new_offset + count_size;
            bytes.copy_within(start..insertion, new_start);
            let new_entry = new_start + insertion - start;
            write_orientation_entry(&layout, &mut bytes, new_entry, orientation)?;
            bytes.copy_within(insertion..end + offset_size, new_entry + entry_size);
            layout.write(&mut bytes, link, offset_size, new_offset as u64)?;
            link = new_start + (count + 1) * entry_size;
        }
        offset = next;
    }
    ensure!(!pages.is_empty(), bad());
    Ok(bytes)
}

fn write_orientation_entry(
    layout: &Layout,
    bytes: &mut [u8],
    entry: usize,
    orientation: u16,
) -> Result<()> {
    let size = layout.offset_size();
    layout.write(bytes, entry, 2, 274)?;
    layout.write(bytes, entry + 2, 2, 3)?;
    layout.write(bytes, entry + 4, size, 1)?;
    let value = entry + 4 + size;
    bytes[value..value + size].fill(0);
    layout.write(bytes, value, 2, u64::from(orientation))?;
    Ok(())
}

pub(super) fn is_lossy(bytes: &[u8]) -> Result<bool> {
    let mut image = Decoder::new(Cursor::new(bytes))?;
    for _ in 0..4096 {
        // TIFF carries the compression method per page. A JPEG-compressed page benefits from metadata rotation.
        if matches!(
            image.find_tag_unsigned::<u16>(Tag::Compression)?,
            Some(6 | 7)
        ) {
            return Ok(true);
        }
        if !image.more_images() {
            return Ok(false);
        }
        image.next_image()?;
    }
    anyhow::bail!(tr("invalid-exif-table"))
}

pub(super) fn write_pixels(bytes: &[u8], output: &mut File, clockwise: bool) -> Result<()> {
    let decoder = Decoder::new(Cursor::new(bytes))?;
    if bytes.starts_with(b"II\x2b\0") || bytes.starts_with(b"MM\0\x2b") {
        write_pages(decoder, TiffEncoder::new_big(output)?, clockwise)
    } else {
        write_pages(decoder, TiffEncoder::new(output)?, clockwise)
    }
}

fn write_pages<W: Write + Seek, K: TiffKind>(
    mut decoder: Decoder<Cursor<&[u8]>>,
    encoder: TiffEncoder<W, K>,
    clockwise: bool,
) -> Result<()> {
    let mut encoder = encoder.with_compression(Compression::Deflate(DeflateLevel::Balanced));
    for _ in 0..4096 {
        // SubIFDs can contain additional images (e.g. pyramids or raw data). The standard
        // page encoder cannot recreate those trees, so leave such an original intact.
        ensure!(
            decoder.find_tag(Tag::SubIfd)?.is_none(),
            tr("tiff-pixels-cannot-be-rotated-safely")
        );
        let size = decoder.dimensions()?;
        let previous = decoder
            .find_tag_unsigned::<u32>(Tag::Orientation)?
            .unwrap_or(1);
        let orientation = rotated_orientation(
            if (1..=8).contains(&previous) {
                previous
            } else {
                1
            },
            clockwise,
        );
        let (width, height) = super::pixels::output_size(size, orientation);
        let color = decoder.colortype()?;
        let pixels = decoder.read_image()?;
        let icc = decoder
            .find_tag(Tag::IccProfile)?
            .map(|value| value.into_u8_vec())
            .transpose()?;
        let alpha = decoder.find_tag_unsigned_vec::<u16>(Tag::ExtraSamples)?;
        macro_rules! page {
            ($encoding:ty, $source:ident, $samples:expr) => {{
                let source = super::pixels::orient_samples(&$source, $samples, size, orientation)?;
                let mut page = encoder.new_image::<$encoding>(width, height)?;
                if let Some(icc) = &icc {
                    page.encoder().write_tag(Tag::IccProfile, icc.as_slice())?;
                }
                if let Some(alpha) = &alpha {
                    page.encoder()
                        .write_tag(Tag::ExtraSamples, alpha.as_slice())?;
                }
                for tag in [
                    Tag::Artist,
                    Tag::DateTime,
                    Tag::Copyright,
                    Tag::ImageDescription,
                    Tag::Make,
                    Tag::Model,
                    Tag::Software,
                ] {
                    if let Some(text) = decoder.find_tag(tag)? {
                        page.encoder()
                            .write_tag(tag, text.into_string()?.as_str())?;
                    }
                }
                page.write_data(&source)?;
            }};
        }
        match (color, pixels) {
            (ColorType::Gray(8), DecodingResult::U8(data)) => page!(colortype::Gray8, data, 1),
            (ColorType::Gray(8), DecodingResult::I8(data)) => page!(colortype::GrayI8, data, 1),
            (ColorType::Gray(16), DecodingResult::U16(data)) => page!(colortype::Gray16, data, 1),
            (ColorType::Gray(16), DecodingResult::I16(data)) => page!(colortype::GrayI16, data, 1),
            (ColorType::Gray(32), DecodingResult::U32(data)) => page!(colortype::Gray32, data, 1),
            (ColorType::Gray(32), DecodingResult::I32(data)) => page!(colortype::GrayI32, data, 1),
            (ColorType::Gray(32), DecodingResult::F32(data)) => {
                page!(colortype::Gray32Float, data, 1)
            }
            (ColorType::Gray(64), DecodingResult::U64(data)) => page!(colortype::Gray64, data, 1),
            (ColorType::Gray(64), DecodingResult::I64(data)) => page!(colortype::GrayI64, data, 1),
            (ColorType::Gray(64), DecodingResult::F64(data)) => {
                page!(colortype::Gray64Float, data, 1)
            }
            (ColorType::RGB(8), DecodingResult::U8(data)) => page!(colortype::RGB8, data, 3),
            (ColorType::RGB(16), DecodingResult::U16(data)) => page!(colortype::RGB16, data, 3),
            (ColorType::RGB(32), DecodingResult::U32(data)) => page!(colortype::RGB32, data, 3),
            (ColorType::RGB(32), DecodingResult::F32(data)) => {
                page!(colortype::RGB32Float, data, 3)
            }
            (ColorType::RGB(64), DecodingResult::U64(data)) => page!(colortype::RGB64, data, 3),
            (ColorType::RGB(64), DecodingResult::F64(data)) => {
                page!(colortype::RGB64Float, data, 3)
            }
            (ColorType::RGBA(8), DecodingResult::U8(data)) => page!(colortype::RGBA8, data, 4),
            (ColorType::RGBA(16), DecodingResult::U16(data)) => page!(colortype::RGBA16, data, 4),
            (ColorType::RGBA(32), DecodingResult::U32(data)) => page!(colortype::RGBA32, data, 4),
            (ColorType::RGBA(32), DecodingResult::F32(data)) => {
                page!(colortype::RGBA32Float, data, 4)
            }
            (ColorType::RGBA(64), DecodingResult::U64(data)) => page!(colortype::RGBA64, data, 4),
            (ColorType::RGBA(64), DecodingResult::F64(data)) => {
                page!(colortype::RGBA64Float, data, 4)
            }
            (ColorType::CMYK(8), DecodingResult::U8(data)) => page!(colortype::CMYK8, data, 4),
            (ColorType::CMYK(16), DecodingResult::U16(data)) => page!(colortype::CMYK16, data, 4),
            (ColorType::CMYK(32), DecodingResult::U32(data)) => page!(colortype::CMYK32, data, 4),
            (ColorType::CMYK(32), DecodingResult::F32(data)) => {
                page!(colortype::CMYK32Float, data, 4)
            }
            (ColorType::CMYK(64), DecodingResult::U64(data)) => page!(colortype::CMYK64, data, 4),
            (ColorType::CMYK(64), DecodingResult::F64(data)) => {
                page!(colortype::CMYK64Float, data, 4)
            }
            (ColorType::CMYKA(8), DecodingResult::U8(data)) => page!(colortype::CMYKA8, data, 5),
            _ => anyhow::bail!(tr("tiff-pixels-cannot-be-rotated-safely")),
        }
        if !decoder.more_images() {
            return Ok(());
        }
        decoder.next_image()?;
    }
    anyhow::bail!(tr("invalid-exif-table"))
}

#[test]
fn pixel_rotation_keeps_all_tiff_pages_and_sample_depth() {
    let mut bytes = Cursor::new(Vec::new());
    {
        let mut writer = TiffEncoder::new(&mut bytes).unwrap();
        writer
            .write_image::<colortype::Gray8>(3, 2, &[1, 2, 3, 4, 5, 6])
            .unwrap();
        let mut page = writer.new_image::<colortype::Gray16>(3, 2).unwrap();
        page.encoder().write_tag(Tag::Orientation, 2u16).unwrap();
        page.write_data(&[1000, 2000, 3000, 4000, 5000, 6000])
            .unwrap();
    }
    let mut output = tempfile::tempfile().unwrap();
    assert!(!is_lossy(bytes.get_ref()).unwrap());
    write_pixels(bytes.get_ref(), &mut output, true).unwrap();
    output.rewind().unwrap();
    let mut decoder = Decoder::new(output).unwrap();
    assert_eq!(decoder.dimensions().unwrap(), (2, 3));
    assert!(
        matches!(decoder.read_image().unwrap(), DecodingResult::U8(data) if data == [4, 1, 5, 2, 6, 3])
    );
    decoder.next_image().unwrap();
    assert_eq!(decoder.dimensions().unwrap(), (2, 3));
    assert!(
        matches!(decoder.read_image().unwrap(), DecodingResult::U16(data) if data == [6000, 3000, 5000, 2000, 4000, 1000])
    );
    assert!(!decoder.more_images());
}
