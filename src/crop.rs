use crate::localization::text as tr;
use crate::privacy::PrivacySnapshot;
use anyhow::{Context, Result, bail, ensure};
use image::{ImageDecoder, ImageEncoder, ImageReader};
use std::{
    fs,
    io::{BufReader, Cursor, Read, Write},
    path::{Path, PathBuf},
    sync::{
        RwLock,
        atomic::{AtomicBool, Ordering},
    },
};

#[path = "crop_metadata.rs"]
pub(crate) mod crop_metadata;
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Bounds {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}
impl Bounds {
    pub fn rotated(self, original: [u32; 2], clockwise: bool) -> Option<Self> {
        let right = self.x.checked_add(self.width)?;
        let bottom = self.y.checked_add(self.height)?;
        if self.width == 0 || self.height == 0 || right > original[0] || bottom > original[1] {
            return None;
        }
        Some(if clockwise {
            Self {
                x: original[1] - bottom,
                y: self.x,
                width: self.height,
                height: self.width,
            }
        } else {
            Self {
                x: self.y,
                y: original[0] - right,
                width: self.height,
                height: self.width,
            }
        })
    }
}
pub struct CropResult {
    pub path: PathBuf,
    pub warnings: Vec<String>,
}
fn permitted(
    p: &RwLock<PrivacySnapshot>,
    source: &Path,
    dest: &Path,
    parent: &Path,
    cancel: &AtomicBool,
) -> Result<()> {
    ensure!(!cancel.load(Ordering::Acquire), tr("saving-was-cancelled"));
    ensure!(
        crate::privacy::allows_worker(p, source)
            && crate::privacy::allows_worker(p, dest)
            && crate::privacy::allows_worker(p, parent),
        tr("access-is-blocked-by-privacy-protection")
    );
    Ok(())
}
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SourceIdentity {
    pub len: u64,
    pub modified_ns: Option<String>,
}
impl SourceIdentity {
    pub fn from_metadata(meta: &fs::Metadata) -> Self {
        let modified_ns =
            meta.modified()
                .ok()
                .map(|time| match time.duration_since(std::time::UNIX_EPOCH) {
                    Ok(d) => d.as_nanos().to_string(),
                    Err(e) => format!("-{}", e.duration().as_nanos()),
                });
        Self {
            len: meta.len(),
            modified_ns,
        }
    }
}
pub fn source_identity(path: &Path) -> Result<SourceIdentity> {
    let m = fs::symlink_metadata(path)?;
    ensure!(
        m.is_file() && !m.file_type().is_symlink(),
        tr("the-source-must-be-a-regular-file-not")
    );
    let result = SourceIdentity::from_metadata(&m);
    ensure!(
        result.modified_ns.is_some(),
        tr("could-not-verify-the-source-file-s-modification")
    );
    Ok(result)
}

const ZIG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];
#[cfg(test)]
const SAMSUNG_SCREENSHOT_TRAILER: &[u8] = &[
    0x00, 0x00, 0x51, 0x0c, 0x14, 0x00, 0x00, 0x00, 0x53, 0x61, 0x6d, 0x73, 0x75, 0x6e, 0x67, 0x5f,
    0x43, 0x61, 0x70, 0x74, 0x75, 0x72, 0x65, 0x5f, 0x49, 0x6e, 0x66, 0x6f, 0x53, 0x63, 0x72, 0x65,
    0x65, 0x6e, 0x73, 0x68, 0x6f, 0x74, 0x53, 0x45, 0x46, 0x48, 0x6b, 0x00, 0x00, 0x00, 0x01, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x51, 0x0c, 0x26, 0x00, 0x00, 0x00, 0x26, 0x00, 0x00, 0x00, 0x18, 0x00,
    0x00, 0x00, 0x53, 0x45, 0x46, 0x54,
];
// SEF directory offsets are relative to SEFH, as described by ExifTool's
// Samsung format reader: https://github.com/exiftool/exiftool/blob/master/lib/Image/ExifTool/Samsung.pm
// Only the single, fully covered Screenshot capture-info record is supported.
fn samsung_screenshot_trailer(bytes: &[u8]) -> bool {
    fn u32le(bytes: &[u8]) -> Option<u32> {
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    }
    let Some(footer) = bytes.len().checked_sub(8) else {
        return false;
    };
    if &bytes[footer + 4..] != b"SEFT" || u32le(&bytes[footer..footer + 4]) != Some(24) {
        return false;
    }
    let Some(directory) = footer.checked_sub(24) else {
        return false;
    };
    let dir = &bytes[directory..footer];
    if &dir[..4] != b"SEFH"
        || !matches!(u32le(&dir[4..8]), Some(101 | 107))
        || u32le(&dir[8..12]) != Some(1)
        || dir[12..16] != [0, 0, 0x51, 0x0c]
    {
        return false;
    }
    let Some(offset) = u32le(&dir[16..20]).map(|n| n as usize) else {
        return false;
    };
    let Some(size) = u32le(&dir[20..24]).map(|n| n as usize) else {
        return false;
    };
    if offset != directory || size != directory {
        return false;
    }
    let block = &bytes[..directory];
    if block.len() < 8 || block[..4] != [0, 0, 0x51, 0x0c] {
        return false;
    }
    let Some(name_len) = u32le(&block[4..8]).map(|n| n as usize) else {
        return false;
    };
    let Some(name_end) = 8usize.checked_add(name_len) else {
        return false;
    };
    name_end <= block.len()
        && &block[8..name_end] == b"Samsung_Capture_Info"
        && &block[name_end..] == b"Screenshot"
}
#[derive(Debug)]
struct JpegInfo {
    tables: [Option<[u16; 64]>; 4],
    sampling: u8,
    components: u8,
    jfif: Option<Vec<u8>>,
    apps: Vec<(u8, Vec<u8>)>,
    trailer: Vec<u8>,
}
fn jpeg_info(bytes: &[u8], width: u32, height: u32) -> Result<JpegInfo> {
    ensure!(bytes.starts_with(&[255, 216]), tr("corrupt-jpeg"));
    let mut i = 2;
    let mut info = JpegInfo {
        tables: [None; 4],
        sampling: 0,
        components: 0,
        jfif: None,
        apps: vec![],
        trailer: vec![],
    };
    let mut exif = false;
    while i < bytes.len() {
        ensure!(bytes[i] == 255, tr("corrupt-jpeg-structure"));
        while i < bytes.len() && bytes[i] == 255 {
            i += 1
        }
        ensure!(i < bytes.len(), tr("corrupt-jpeg"));
        let marker = bytes[i];
        i += 1;
        if marker == 0xda {
            ensure!(i + 2 <= bytes.len(), tr("corrupt-jpeg"));
            let n = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
            ensure!(n >= 2 && i + n <= bytes.len(), tr("corrupt-jpeg"));
            i += n;
            let mut ended = false;
            while i < bytes.len() {
                if bytes[i] != 255 {
                    i += 1;
                    continue;
                }
                i += 1;
                ensure!(i < bytes.len(), tr("corrupt-jpeg"));
                let m = bytes[i];
                i += 1;
                match m {
                    0x00 | 0xd0..=0xd7 => {}
                    0xd9 => {
                        ended = true;
                        break;
                    }
                    _ => bail!(tr("unsupported-multi-frame-jpeg")),
                }
            }
            ensure!(ended, tr("the-jpeg-end-marker-is-missing"));
            let trailer = &bytes[i..];
            ensure!(
                trailer.is_empty() || samsung_screenshot_trailer(trailer),
                tr("the-jpeg-contains-unsupported-additional-data")
            );
            info.trailer = trailer.to_vec();
            break;
        }
        ensure!(marker != 0xd9 && i + 2 <= bytes.len(), tr("corrupt-jpeg"));
        let n = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
        ensure!(n >= 2 && i + n <= bytes.len(), tr("corrupt-jpeg"));
        let data = &bytes[i + 2..i + n];
        i += n;
        match marker {
            0xdb => {
                let mut p = 0;
                while p < data.len() {
                    let id = data[p];
                    p += 1;
                    ensure!(
                        id >> 4 == 0 && (id & 15) < 4 && p + 64 <= data.len(),
                        tr("unsupported-jpeg-quantization-table")
                    );
                    let mut t = [0u16; 64];
                    for j in 0..64 {
                        t[ZIG[j]] = data[p + j] as u16;
                        ensure!(t[ZIG[j]] > 0, tr("corrupt-jpeg-quantization-table"));
                    }
                    p += 64;
                    info.tables[(id & 15) as usize] = Some(t);
                }
            }
            0xc0 => {
                ensure!(
                    data.len() >= 6 && data[0] == 8,
                    tr("unsupported-jpeg-bit-depth")
                );
                let n = data[5];
                ensure!(
                    (n == 1 || n == 3) && data.len() == 6 + 3 * n as usize,
                    tr("unsupported-jpeg-color-space")
                );
                info.components = n;
                ensure!(
                    (data[6] == 0 || data[6] == 1)
                        && (n == 1 || (data[9] == data[6] + 1 && data[12] == data[6] + 2)),
                    tr("unsupported-jpeg-color-space")
                );
                info.sampling = data[7];
                ensure!(data[8] == 0, tr("unsupported-jpeg-tables"));
                if n == 3 {
                    ensure!(
                        data[10] == 0x11 && data[13] == 0x11 && data[11] == 1 && data[14] == 1,
                        tr("unsupported-jpeg-sampling")
                    );
                }
            }
            0xe0 => {
                ensure!(
                    data.starts_with(b"JFIF\0")
                        && data.len() == 14
                        && data[12] == 0
                        && data[13] == 0
                        && info.jfif.is_none(),
                    tr("unsupported-jpeg-app0-metadata-or-thumbnail")
                );
                info.jfif = Some(data.to_vec());
            }
            0xe1 => {
                ensure!(
                    data.starts_with(b"Exif\0\0") && !exif,
                    tr("unsupported-jpeg-xmp-or-exif-metadata")
                );
                exif = true;
                let mut a = b"Exif\0\0".to_vec();
                a.extend(crop_metadata::rewrite_exif(&data[6..], width, height)?);
                info.apps.push((1, a));
            }
            0xe2 => {
                ensure!(
                    data.starts_with(b"ICC_PROFILE\0"),
                    tr("unsupported-jpeg-app2-metadata")
                );
                info.apps.push((2, data.to_vec()));
            }
            0xe3..=0xef | 0xfe => bail!(tr("unsupported-jpeg-metadata")),
            0xc1..=0xc3 | 0xc5..=0xcf => {
                bail!(tr("unsupported-jpeg-encoding"))
            }
            _ => {}
        }
    }
    let icc: Vec<&[u8]> = info
        .apps
        .iter()
        .filter(|(id, _)| *id == 2)
        .map(|(_, x)| x.as_slice())
        .collect();
    if !icc.is_empty() {
        ensure!(
            icc.iter().all(|c| c.len() >= 14),
            tr("corrupt-jpeg-icc-profile")
        );
        let total = icc[0][13] as usize;
        ensure!(
            total > 0 && total == icc.len() && icc.iter().all(|c| c[13] as usize == total),
            tr("incomplete-jpeg-icc-profile")
        );
        let mut chunks = vec![None; total];
        for c in icc {
            let index = c[12] as usize;
            ensure!(
                index > 0 && index <= total && chunks[index - 1].is_none(),
                tr("corrupt-jpeg-icc-profile-segments")
            );
            chunks[index - 1] = Some(&c[14..]);
        }
        let profile: Vec<u8> = chunks
            .into_iter()
            .flatten()
            .flat_map(|x| x.iter().copied())
            .collect();
        ensure!(
            profile.len() >= 128 && &profile[36..40] == b"acsp",
            tr("corrupt-jpeg-icc-profile")
        );
        ensure!(
            (info.components == 3 && &profile[16..20] == b"RGB ")
                || (info.components == 1 && &profile[16..20] == b"GRAY"),
            tr("the-icc-profile-does-not-match-the-jpeg")
        );
    }
    ensure!(
        info.components != 0
            && info.tables[0].is_some()
            && (info.components == 1 || info.tables[1].is_some()),
        tr("jpeg-tables-are-missing")
    );
    Ok(info)
}
fn chunks(bytes: &[u8], width: u32, height: u32) -> Result<Vec<Vec<u8>>> {
    ensure!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), tr("corrupt-png"));
    let mut p = 8;
    let mut extra = vec![];
    let mut end = false;
    while p < bytes.len() {
        ensure!(p + 12 <= bytes.len(), tr("corrupt-png"));
        let n = u32::from_be_bytes(bytes[p..p + 4].try_into()?) as usize;
        let stop = p
            .checked_add(12)
            .and_then(|x| x.checked_add(n))
            .context(tr("corrupt-png"))?;
        ensure!(stop <= bytes.len(), tr("corrupt-png"));
        let name = &bytes[p + 4..p + 8];
        let data = &bytes[p + 8..p + 8 + n];
        let stored_crc = u32::from_be_bytes(bytes[stop - 4..stop].try_into()?);
        ensure!(
            stored_crc == png_crc(name, data),
            tr("incorrect-png-checksum")
        );
        match name {
            b"IHDR" | b"IDAT" => {}
            b"IEND" => {
                ensure!(
                    n == 0 && stop == bytes.len(),
                    tr("invalid-png-ending-or-additional-png-data")
                );
                end = true;
                break;
            }
            b"acTL" | b"fcTL" | b"fdAT" => bail!(tr("animated-png-files-cannot-be-cropped")),
            b"eXIf" => {
                let d = crop_metadata::rewrite_exif(data, width, height)?;
                extra.push(png_chunk(name, &d));
            }
            b"iCCP" | b"sRGB" | b"gAMA" | b"cHRM" | b"pHYs" | b"tEXt" | b"zTXt" => {
                extra.push(bytes[p..stop].to_vec())
            }
            b"iTXt" => {
                ensure!(
                    !data.starts_with(b"XML:com.adobe.xmp\0"),
                    tr("the-xmp-metadata-cannot-be-updated-safely")
                );
                extra.push(bytes[p..stop].to_vec());
            }
            _ => bail!(tr("unsupported-png-metadata-or-color-format")),
        };
        p = stop;
    }
    ensure!(end, tr("incomplete-png"));
    Ok(extra)
}
const fn crc_table() -> [u32; 256] {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut j = 0;
        while j < 8 {
            c = (c >> 1) ^ ((0u32.wrapping_sub(c & 1)) & 0xedb8_8320);
            j += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}
const CRC_TABLE: [u32; 256] = crc_table();
fn png_crc(name: &[u8], data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in name.iter().chain(data) {
        crc = (crc >> 8) ^ CRC_TABLE[((crc ^ b as u32) & 255) as usize];
    }
    !crc
}
fn png_chunk(name: &[u8], data: &[u8]) -> Vec<u8> {
    let mut r = Vec::new();
    r.extend((data.len() as u32).to_be_bytes());
    r.extend(name);
    r.extend(data);
    r.extend(png_crc(name, data).to_be_bytes());
    r
}

pub fn save_copy(
    source: &Path,
    destination: &Path,
    bounds: Bounds,
    expected_dimensions: [u32; 2],
    expected_identity: &SourceIdentity,
    policy: &RwLock<PrivacySnapshot>,
    cancel: &AtomicBool,
) -> Result<CropResult> {
    save_impl(
        source,
        destination,
        bounds,
        expected_dimensions,
        expected_identity,
        policy,
        cancel,
        false,
    )
}

pub fn overwrite(
    source: &Path,
    bounds: Bounds,
    expected_dimensions: [u32; 2],
    expected_identity: &SourceIdentity,
    policy: &RwLock<PrivacySnapshot>,
    cancel: &AtomicBool,
) -> Result<CropResult> {
    save_impl(
        source,
        source,
        bounds,
        expected_dimensions,
        expected_identity,
        policy,
        cancel,
        true,
    )
}

/// Validate compatibility without writing. The final save repeats these checks.
pub fn validate_overwrite(
    source: &Path,
    bounds: Bounds,
    expected_dimensions: [u32; 2],
    expected_identity: &SourceIdentity,
    policy: &RwLock<PrivacySnapshot>,
    cancel: &AtomicBool,
) -> Result<()> {
    let parent = source
        .parent()
        .filter(|x| !x.as_os_str().is_empty())
        .context(tr("the-destination-folder-is-missing"))?;
    permitted(policy, source, source, parent, cancel)?;
    let initial = source_identity(source)?;
    ensure!(
        &initial == expected_identity,
        tr("the-source-file-has-changed-since-it-was")
    );
    ensure!(
        initial.len <= 384 * 1024 * 1024,
        tr("the-source-file-is-too-large")
    );
    let mut bytes = Vec::new();
    fs::File::open(source)?
        .take(384 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == initial.len && source_identity(source)? == initial,
        tr("the-source-file-has-changed")
    );
    permitted(policy, source, source, parent, cancel)?;
    let format = image::guess_format(&bytes)?;
    let ext = source
        .extension()
        .context(tr("the-file-extension-is-missing"))?
        .to_string_lossy()
        .to_lowercase();
    ensure!(
        (format == image::ImageFormat::Jpeg && matches!(ext.as_str(), "jpg" | "jpeg" | "jpe"))
            || (format == image::ImageFormat::Png && ext == "png"),
        tr("the-format-does-not-match-the-file-extension")
    );
    let mut reader = ImageReader::with_format(BufReader::new(Cursor::new(&bytes)), format);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(384 * 1024 * 1024);
    limits.max_image_width = Some(32768);
    limits.max_image_height = Some(32768);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    ensure!(
        decoder
            .total_bytes()
            .checked_mul(3)
            .and_then(|v| v.checked_add(bytes.len() as u64))
            .is_some_and(|v| v <= 384 * 1024 * 1024),
        tr("the-image-is-too-large-to-save-the")
    );
    let orientation = decoder.orientation()?;
    let (w, h) = decoder.dimensions();
    let dimensions = if matches!(orientation.to_exif(), 5..=8) {
        [h, w]
    } else {
        [w, h]
    };
    ensure!(
        dimensions == expected_dimensions,
        tr("the-source-dimensions-have-changed")
    );
    ensure!(
        bounds.width > 0
            && bounds.height > 0
            && bounds
                .x
                .checked_add(bounds.width)
                .is_some_and(|v| v <= dimensions[0])
            && bounds
                .y
                .checked_add(bounds.height)
                .is_some_and(|v| v <= dimensions[1]),
        tr("the-crop-extends-outside-the-image")
    );
    match format {
        image::ImageFormat::Jpeg => {
            jpeg_info(&bytes, bounds.width, bounds.height)?;
        }
        image::ImageFormat::Png => {
            chunks(&bytes, bounds.width, bounds.height)?;
        }
        _ => unreachable!(),
    }
    permitted(policy, source, source, parent, cancel)?;
    ensure!(
        source_identity(source)? == initial,
        tr("the-source-file-has-changed")
    );
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn save_impl(
    source: &Path,
    destination: &Path,
    bounds: Bounds,
    expected_dimensions: [u32; 2],
    expected_identity: &SourceIdentity,
    policy: &RwLock<PrivacySnapshot>,
    cancel: &AtomicBool,
    overwrite: bool,
) -> Result<CropResult> {
    let parent = destination
        .parent()
        .filter(|x| !x.as_os_str().is_empty())
        .context(tr("the-destination-folder-is-missing"))?;
    permitted(policy, source, destination, parent, cancel)?;
    let initial = source_identity(source)?;
    ensure!(
        &initial == expected_identity,
        tr("the-source-file-has-changed-since-it-was")
    );
    ensure!(
        initial.len <= 384 * 1024 * 1024,
        tr("the-source-file-is-too-large")
    );
    ensure!(
        source.extension().is_some()
            && source
                .extension()
                .map(|x| x.to_string_lossy().to_lowercase())
                == destination
                    .extension()
                    .map(|x| x.to_string_lossy().to_lowercase()),
        tr("the-output-must-use-the-original-file-extension")
    );
    ensure!(
        overwrite || !destination.exists(),
        tr("the-destination-file-already-exists")
    );
    let mut bytes = Vec::new();
    fs::File::open(source)?
        .take(384 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == initial.len && source_identity(source)? == initial,
        tr("the-source-file-has-changed")
    );
    let format = image::guess_format(&bytes)?;
    ensure!(
        matches!(format, image::ImageFormat::Jpeg | image::ImageFormat::Png),
        tr("cropping-is-unavailable-for-this-format")
    );
    let ext = source.extension().unwrap().to_string_lossy().to_lowercase();
    ensure!(
        (format == image::ImageFormat::Jpeg && matches!(ext.as_str(), "jpg" | "jpeg" | "jpe"))
            || (format == image::ImageFormat::Png && ext == "png"),
        tr("the-format-does-not-match-the-file-extension")
    );
    let mut reader = ImageReader::with_format(BufReader::new(Cursor::new(&bytes)), format);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(384 * 1024 * 1024);
    limits.max_image_width = Some(32768);
    limits.max_image_height = Some(32768);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    ensure!(
        decoder
            .total_bytes()
            .checked_mul(3)
            .and_then(|v| v.checked_add(bytes.len() as u64))
            .is_some_and(|v| v <= 384 * 1024 * 1024),
        tr("the-image-is-too-large-to-save-the")
    );
    let orient = decoder.orientation()?;
    let mut img = image::DynamicImage::from_decoder(decoder)?;
    img.apply_orientation(orient);
    ensure!(
        [img.width(), img.height()] == expected_dimensions,
        tr("the-source-dimensions-have-changed")
    );
    ensure!(
        bounds.width > 0
            && bounds.height > 0
            && bounds
                .x
                .checked_add(bounds.width)
                .is_some_and(|v| v <= img.width())
            && bounds
                .y
                .checked_add(bounds.height)
                .is_some_and(|v| v <= img.height()),
        tr("the-crop-extends-outside-the-image")
    );
    let metadata = if format == image::ImageFormat::Jpeg {
        Some(jpeg_info(&bytes, bounds.width, bounds.height)?)
    } else {
        None
    };
    let extras = if format == image::ImageFormat::Png {
        chunks(&bytes, bounds.width, bounds.height)?
    } else {
        vec![]
    };
    let cropped = img.crop_imm(bounds.x, bounds.y, bounds.width, bounds.height);
    let mut encoded = Vec::new();
    if let Some(info) = metadata {
        let jfif = info.jfif.clone();
        let trailer = info.trailer.clone();
        let mut enc = jpeg_encoder::Encoder::new(&mut encoded, 100);
        enc.set_quantization_tables(
            jpeg_encoder::QuantizationTableType::Custom(Box::new(info.tables[0].unwrap())),
            jpeg_encoder::QuantizationTableType::Custom(Box::new(
                info.tables[1].unwrap_or(info.tables[0].unwrap()),
            )),
        );
        enc.set_sampling_factor(
            jpeg_encoder::SamplingFactor::from_factors(info.sampling >> 4, info.sampling & 15)
                .context(tr("unsupported-jpeg-sampling"))?,
        );
        for (id, app) in info.apps {
            enc.add_app_segment(id, app)?;
        }
        if info.components == 1 {
            enc.encode(
                cropped.to_luma8().as_raw(),
                bounds.width as u16,
                bounds.height as u16,
                jpeg_encoder::ColorType::Luma,
            )?;
        } else {
            enc.encode(
                cropped.to_rgb8().as_raw(),
                bounds.width as u16,
                bounds.height as u16,
                jpeg_encoder::ColorType::Rgb,
            )?;
        }
        if let Some(jfif) = jfif {
            ensure!(
                encoded.len() >= 20 && &encoded[2..4] == b"\xff\xe0" && encoded[4..6] == [0, 16],
                tr("unexpected-jpeg-output")
            );
            encoded[6..20].copy_from_slice(&jfif);
        }
        encoded.extend_from_slice(&trailer);
    } else {
        let color = cropped.color();
        image::codecs::png::PngEncoder::new(&mut encoded).write_image(
            cropped.as_bytes(),
            bounds.width,
            bounds.height,
            color.into(),
        )?;
        let mut merged = encoded[..33].to_vec();
        for chunk in extras {
            merged.extend(chunk)
        }
        merged.extend_from_slice(&encoded[33..]);
        encoded = merged;
    }
    permitted(policy, source, destination, parent, cancel)?;
    ensure!(
        source_identity(source)? == initial,
        tr("the-source-file-has-changed")
    );
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(&encoded)?;
    tmp.flush()?;
    tmp.as_file().sync_all()?;
    ensure!(!cancel.load(Ordering::Acquire), tr("saving-was-cancelled"));
    ensure!(
        source_identity(source)? == initial,
        tr("the-source-file-has-changed")
    );
    if overwrite {
        crate::files::persist_replacing(tmp, destination, || {
            ensure!(!cancel.load(Ordering::Acquire), tr("saving-was-cancelled"));
            ensure!(
                source_identity(source)? == initial,
                tr("the-source-file-has-changed")
            );
            crate::privacy::commit_guard(policy, &[source, destination, parent])
        })?;
    } else {
        let _guard = crate::privacy::commit_guard(policy, &[source, destination, parent])?;
        ensure!(!cancel.load(Ordering::Acquire), tr("saving-was-cancelled"));
        tmp.persist_noclobber(destination).map_err(|e| e.error)?;
    }
    Ok(CropResult {
        path: destination.to_owned(),
        warnings: if format == image::ImageFormat::Jpeg {
            vec![tr("the-jpeg-was-recompressed-with-a-loss-of").into()]
        } else {
            vec![tr("the-png-compression-level-may-differ").into()]
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn policy() -> RwLock<PrivacySnapshot> {
        RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![],
            unlocked: true,
        })
    }
    fn b() -> Bounds {
        Bounds {
            x: 1,
            y: 1,
            width: 2,
            height: 2,
        }
    }
    #[test]
    fn overwrite_checks_identity_and_cancel_then_preserves_jpeg_tables() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        let mut bytes = Vec::new();
        jpeg_encoder::Encoder::new(&mut bytes, 87)
            .encode(&[100u8; 4 * 4 * 3], 4, 4, jpeg_encoder::ColorType::Rgb)
            .unwrap();
        fs::write(&path, &bytes).unwrap();
        let id = source_identity(&path).unwrap();
        let mut wrong = id.clone();
        wrong.len += 1;
        assert!(
            overwrite(
                &path,
                b(),
                [4, 4],
                &wrong,
                &policy(),
                &AtomicBool::new(false)
            )
            .is_err()
        );
        assert!(overwrite(&path, b(), [4, 4], &id, &policy(), &AtomicBool::new(true)).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        overwrite(&path, b(), [4, 4], &id, &policy(), &AtomicBool::new(false)).unwrap();
        let output = fs::read(&path).unwrap();
        assert_eq!(image::load_from_memory(&output).unwrap().width(), 2);
        assert_eq!(image::load_from_memory(&output).unwrap().height(), 2);
        assert_eq!(
            jpeg_info(&bytes, 2, 2).unwrap().tables,
            jpeg_info(&output, 2, 2).unwrap().tables
        );
    }
    #[test]
    fn samsung_trailer_corruption_is_rejected_without_modifying_source() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        let mut jpeg = Vec::new();
        jpeg_encoder::Encoder::new(&mut jpeg, 87)
            .encode(&[100u8; 4 * 4 * 3], 4, 4, jpeg_encoder::ColorType::Rgb)
            .unwrap();
        for index in [0, 2, 4, 8, 28, 38, 42, 46, 50, 54, 58, 62, 66] {
            let mut bytes = jpeg.clone();
            bytes.extend_from_slice(SAMSUNG_SCREENSHOT_TRAILER);
            let n = jpeg.len() + index;
            bytes[n] ^= 1;
            fs::write(&path, &bytes).unwrap();
            let id = source_identity(&path).unwrap();
            assert!(
                validate_overwrite(&path, b(), [4, 4], &id, &policy(), &AtomicBool::new(false))
                    .is_err()
            );
            assert!(
                overwrite(&path, b(), [4, 4], &id, &policy(), &AtomicBool::new(false)).is_err()
            );
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
        let mut bytes = jpeg;
        bytes.extend_from_slice(SAMSUNG_SCREENSHOT_TRAILER);
        bytes.push(0);
        assert!(jpeg_info(&bytes, 2, 2).is_err());
    }

    #[test]
    fn samsung_sef_versions_and_invalid_layouts() {
        let mut valid = SAMSUNG_SCREENSHOT_TRAILER.to_vec();
        valid[42..46].copy_from_slice(&101u32.to_le_bytes());
        assert!(samsung_screenshot_trailer(&valid));
        for (index, value) in [(42, 102), (46, 2), (54, 37), (58, 37), (62, 23)] {
            let mut bad = valid.clone();
            bad[index] = value;
            assert!(!samsung_screenshot_trailer(&bad));
        }
        assert!(!samsung_screenshot_trailer(&valid[1..]));
        let mut extra = valid.clone();
        extra.insert(0, 0);
        assert!(!samsung_screenshot_trailer(&extra));

        let mut jpeg = Vec::new();
        jpeg_encoder::Encoder::new(&mut jpeg, 87)
            .encode(&[100u8; 4 * 4 * 3], 4, 4, jpeg_encoder::ColorType::Rgb)
            .unwrap();
        jpeg.extend_from_slice(&valid);
        assert_eq!(jpeg_info(&jpeg, 2, 2).unwrap().trailer, valid);
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.jpg");
        let destination = dir.path().join("output.jpg");
        fs::write(&source, &jpeg).unwrap();
        save_copy(
            &source,
            &destination,
            b(),
            [4, 4],
            &source_identity(&source).unwrap(),
            &policy(),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(fs::read(destination).unwrap().ends_with(&valid));
        let mut missing = jpeg[..jpeg.len() - valid.len() - 2].to_vec();
        assert!(
            jpeg_info(&missing, 2, 2)
                .unwrap_err()
                .to_string()
                .contains("ukončovací")
        );
        missing.extend_from_slice(&[0xff, 0xd9, 0]);
        assert!(
            jpeg_info(&missing, 2, 2)
                .unwrap_err()
                .to_string()
                .contains("další data")
        );
    }

    #[test]
    #[ignore = "requires a private JPEG path in ATOM_CROP_JPEG_FIXTURE"]
    fn private_samsung_screenshot_preflight() {
        let original = std::path::PathBuf::from(
            std::env::var_os("ATOM_CROP_JPEG_FIXTURE").expect("fixture path"),
        );
        let before = fs::read(&original).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        fs::write(&path, &before).unwrap();
        let bounds = Bounds {
            x: 0,
            y: 515,
            width: 1440,
            height: 1992,
        };
        let id = source_identity(&path).unwrap();
        let expected = jpeg_info(&before, bounds.width, bounds.height).unwrap();
        validate_overwrite(
            &path,
            bounds,
            [1440, 3200],
            &id,
            &policy(),
            &AtomicBool::new(false),
        )
        .unwrap();
        overwrite(
            &path,
            bounds,
            [1440, 3200],
            &id,
            &policy(),
            &AtomicBool::new(false),
        )
        .unwrap();
        let output = fs::read(&path).unwrap();
        let image = image::load_from_memory(&output).unwrap();
        assert_eq!([image.width(), image.height()], [1440, 1992]);
        let actual = jpeg_info(&output, bounds.width, bounds.height).unwrap();
        assert_eq!(actual.tables, expected.tables);
        assert_eq!(actual.apps, expected.apps);
        assert_eq!(actual.trailer, expected.trailer);
        assert_eq!(actual.trailer.len(), 70);
        assert_eq!(fs::read(original).unwrap(), before);
        println!(
            "Private JPEG copy overwrite passed ({} bytes).",
            output.len()
        );
    }

    #[test]
    fn jpeg_tables_and_sampling_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.jpg");
        let dst = d.path().join("b.jpg");
        let mut source = vec![];
        let mut enc = jpeg_encoder::Encoder::new(&mut source, 87);
        enc.set_sampling_factor(jpeg_encoder::SamplingFactor::F_2_2);
        enc.encode(&[120u8; 4 * 4 * 3], 4, 4, jpeg_encoder::ColorType::Rgb)
            .unwrap();
        fs::write(&src, &source).unwrap();
        save_copy(
            &src,
            &dst,
            b(),
            [4, 4],
            &source_identity(&src).unwrap(),
            &policy(),
            &AtomicBool::new(false),
        )
        .unwrap();
        let before = jpeg_info(&source, 2, 2).unwrap();
        let output = fs::read(dst).unwrap();
        let after = jpeg_info(&output, 2, 2).unwrap();
        assert_eq!(before.tables, after.tables);
        assert_eq!(before.sampling, after.sampling);
        assert_eq!(fs::read(src).unwrap(), source);
    }
    #[test]
    fn png_rgba16_roundtrip_and_collision_cancel() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.png");
        let dst = d.path().join("b.png");
        let im = image::ImageBuffer::from_fn(4, 4, |x, y| {
            image::Rgba([x as u16 * 10000, y as u16 * 9000, 12345, 54321])
        });
        image::DynamicImage::ImageRgba16(im.clone())
            .save(&src)
            .unwrap();
        let original = fs::read(&src).unwrap();
        save_copy(
            &src,
            &dst,
            b(),
            [4, 4],
            &source_identity(&src).unwrap(),
            &policy(),
            &AtomicBool::new(false),
        )
        .unwrap();
        let result = image::open(&dst).unwrap().into_rgba16();
        assert_eq!(*result.get_pixel(0, 0), *im.get_pixel(1, 1));
        assert!(
            save_copy(
                &src,
                &dst,
                b(),
                [4, 4],
                &source_identity(&src).unwrap(),
                &policy(),
                &AtomicBool::new(false)
            )
            .is_err()
        );
        assert!(
            save_copy(
                &src,
                &d.path().join("c.png"),
                b(),
                [4, 4],
                &source_identity(&src).unwrap(),
                &policy(),
                &AtomicBool::new(true)
            )
            .is_err()
        );
        assert_eq!(fs::read(src).unwrap(), original);
    }
    #[test]
    fn reject_invalid_bounds_and_private_source() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.png");
        image::RgbaImage::new(4, 4).save(&src).unwrap();
        let dst = d.path().join("b.png");
        assert!(
            save_copy(
                &src,
                &dst,
                b(),
                [5, 4],
                &source_identity(&src).unwrap(),
                &policy(),
                &AtomicBool::new(false)
            )
            .is_err()
        );
        let private = RwLock::new(PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![d.path().to_path_buf()],
            unlocked: false,
        });
        assert!(
            save_copy(
                &src,
                &dst,
                b(),
                [4, 4],
                &source_identity(&src).unwrap(),
                &private,
                &AtomicBool::new(false)
            )
            .is_err()
        );
        assert!(!dst.exists());
    }
    #[test]
    fn exif_orientation_dimensions_and_thumbnail_scrub() {
        let mut ex = vec![b'I', b'I', 42, 0, 8, 0, 0, 0, 3, 0];
        ex.extend([0x12, 1, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0]);
        ex.extend([0, 1, 4, 0, 1, 0, 0, 0, 9, 0, 0, 0]);
        ex.extend([1, 1, 4, 0, 1, 0, 0, 0, 8, 0, 0, 0]);
        ex.extend([50, 0, 0, 0]);
        ex.extend([2, 0]);
        ex.extend([1, 2, 4, 0, 1, 0, 0, 0, 80, 0, 0, 0]);
        ex.extend([2, 2, 4, 0, 1, 0, 0, 0, 4, 0, 0, 0]);
        ex.extend([0, 0, 0, 0]);
        ex.extend([9, 8, 7, 6]);
        let o = crop_metadata::rewrite_exif(&ex, 3, 2).unwrap();
        assert_eq!(o[18], 1);
        assert_eq!(o[30], 3);
        assert_eq!(o[42], 2);
        assert_eq!(&o[46..50], &[0; 4]);
        assert_eq!(&o[80..84], &[0; 4]);
    }
    #[test]
    fn oriented_jpeg_preserves_date_and_removes_thumbnail() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("o.jpg");
        let dst = d.path().join("out.jpg");
        let mut raw = vec![];
        jpeg_encoder::Encoder::new(&mut raw, 90)
            .encode(&[90u8; 3 * 2 * 3], 3, 2, jpeg_encoder::ColorType::Rgb)
            .unwrap();
        let mut ex = vec![b'I', b'I', 42, 0, 8, 0, 0, 0, 4, 0];
        ex.extend([0x12, 1, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0]);
        ex.extend([0, 1, 4, 0, 1, 0, 0, 0, 3, 0, 0, 0]);
        ex.extend([1, 1, 4, 0, 1, 0, 0, 0, 2, 0, 0, 0]);
        ex.extend([0x32, 1, 2, 0, 20, 0, 0, 0, 92, 0, 0, 0]);
        ex.extend([62, 0, 0, 0]);
        ex.extend([2, 0]);
        ex.extend([1, 2, 4, 0, 1, 0, 0, 0, 112, 0, 0, 0]);
        ex.extend([2, 2, 4, 0, 1, 0, 0, 0, 4, 0, 0, 0]);
        ex.extend([0, 0, 0, 0]);
        ex.extend(b"2026:11:11 12:34:56\0");
        ex.extend([9, 8, 7, 6]);
        let mut payload = b"Exif\0\0".to_vec();
        payload.extend(ex);
        let mut file = vec![255, 216, 255, 225];
        file.extend(((payload.len() + 2) as u16).to_be_bytes());
        file.extend(payload);
        file.extend_from_slice(&raw[2..]);
        file.extend_from_slice(SAMSUNG_SCREENSHOT_TRAILER);
        fs::write(&src, &file).unwrap();
        save_copy(
            &src,
            &dst,
            Bounds {
                x: 0,
                y: 0,
                width: 1,
                height: 2,
            },
            [2, 3],
            &source_identity(&src).unwrap(),
            &policy(),
            &AtomicBool::new(false),
        )
        .unwrap();
        let output = fs::read(&dst).unwrap();
        let info = jpeg_info(&output, 1, 2).unwrap();
        assert!(output.ends_with(SAMSUNG_SCREENSHOT_TRAILER));
        assert_eq!(info.tables, jpeg_info(&file, 1, 2).unwrap().tables);
        let t = &info.apps[0].1[6..];
        assert_eq!(t[18], 1);
        assert_eq!(t[30], 1);
        assert_eq!(t[42], 2);
        assert_eq!(&t[92..112], b"2026:11:11 12:34:56\0");
        assert_eq!(&t[112..116], &[0; 4]);
        assert_eq!(&t[58..62], &[0; 4]);
    }
    #[test]
    fn animated_png_rejected() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.png");
        let dst = d.path().join("b.png");
        image::RgbaImage::new(4, 4).save(&src).unwrap();
        let raw = fs::read(&src).unwrap();
        let mut data = raw[..33].to_vec();
        data.extend(png_chunk(b"acTL", &[0, 0, 0, 1, 0, 0, 0, 0]));
        data.extend(&raw[33..]);
        fs::write(&src, data).unwrap();
        assert!(
            save_copy(
                &src,
                &dst,
                b(),
                [4, 4],
                &source_identity(&src).unwrap(),
                &policy(),
                &AtomicBool::new(false)
            )
            .is_err()
        );
        assert!(!dst.exists());
    }
    #[test]
    fn malformed_exif_is_rejected() {
        assert!(crop_metadata::rewrite_exif(b"II*\0\xff\xff\xff\xff", 2, 2).is_err());
    }
    #[test]
    fn rejects_stale_source_identity() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.png");
        let dst = d.path().join("b.png");
        image::RgbaImage::new(4, 4).save(&src).unwrap();
        let mut id = source_identity(&src).unwrap();
        id.len += 1;
        assert!(
            save_copy(
                &src,
                &dst,
                b(),
                [4, 4],
                &id,
                &policy(),
                &AtomicBool::new(false)
            )
            .is_err()
        );
        assert!(!dst.exists());
    }
    #[test]
    fn png_rejects_bad_ancillary_crc_and_bad_end() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.png");
        let dst = d.path().join("out.png");
        image::RgbaImage::new(4, 4).save(&src).unwrap();
        let original = fs::read(&src).unwrap();
        let mut ancillary = png_chunk(b"tEXt", b"Comment\0example");
        *ancillary.last_mut().unwrap() ^= 1;
        let mut bad = original[..33].to_vec();
        bad.extend(ancillary);
        bad.extend(&original[33..]);
        assert!(chunks(&bad, 2, 2).is_err());
        fs::write(&src, &bad).unwrap();
        assert!(
            save_copy(
                &src,
                &dst,
                b(),
                [4, 4],
                &source_identity(&src).unwrap(),
                &policy(),
                &AtomicBool::new(false)
            )
            .is_err()
        );
        assert!(!dst.exists());
        let mut trailing = original.clone();
        trailing.push(0);
        assert!(chunks(&trailing, 2, 2).is_err());
        let mut nonempty_iend = original[..original.len() - 12].to_vec();
        nonempty_iend.extend(png_chunk(b"IEND", &[42]));
        assert!(chunks(&nonempty_iend, 2, 2).is_err());
    }
    #[test]
    fn exif_rejects_raster_offsets_outside_thumbnail_and_excessive_data() {
        for tag in [0x0111u16, 0x0117, 0x0144, 0x0145, 0x0201, 0x0202] {
            let mut ex = vec![b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0];
            ex.extend(tag.to_le_bytes());
            ex.extend([4, 0, 1, 0, 0, 0, 24, 0, 0, 0]);
            ex.extend([0, 0, 0, 0]);
            assert!(
                crop_metadata::rewrite_exif(&ex, 2, 2).is_err(),
                "tag {tag:x}"
            );
        }
        let mut too_many = vec![b'I', b'I', 42, 0, 8, 0, 0, 0];
        too_many.extend(4097u16.to_le_bytes());
        assert!(crop_metadata::rewrite_exif(&too_many, 2, 2).is_err());
        assert!(crop_metadata::rewrite_exif(&vec![0; 1024 * 1024 + 1], 2, 2).is_err());
    }
}
