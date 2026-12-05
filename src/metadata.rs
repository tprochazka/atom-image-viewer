//! EXIF reads and lossless JPEG orientation edits. Compressed image bytes are untouched.
use crate::localization::text as tr;
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    io::{BufReader, Read, Write},
    path::Path,
};
use time::{PlainDateTime, macros::format_description};

pub(crate) fn parse_exif_datetime(raw: &str) -> Option<(PlainDateTime, bool)> {
    let format = format_description!(
        "[year padding:none]:[month padding:none]:[day padding:none] [hour padding:none]:[minute padding:none]:[second padding:none]"
    );
    let raw = raw.trim_start();
    if let Ok(date) = PlainDateTime::parse(raw, &format) {
        return Some((date, false));
    }

    // Older camera metadata can omit padding or add whitespace before numbers.
    // Keep the existing index key for a leap second, which shares second 59.
    let mut parts = raw.splitn(5, ':');
    let year = parts.next()?;
    let month = parts.next()?.trim_start();
    let (day, hour) = parts.next()?.trim_start().split_once(char::is_whitespace)?;
    let minute = parts.next()?.trim_start();
    let second = parts.next()?.trim_start();
    let leap_second = second == "60";
    let second = if leap_second { "59" } else { second };
    let normalized = format!(
        "{year}:{month}:{day} {}:{minute}:{second}",
        hour.trim_start()
    );
    PlainDateTime::parse(&normalized, &format)
        .ok()
        .map(|date| (date, leap_second))
}

#[derive(Clone, Debug, Default)]
pub struct PhotoMetadata {
    pub orientation: u32,
    pub taken: Option<i64>,
    pub camera: String,
}

pub fn read(path: &Path) -> PhotoMetadata {
    let Ok(file) = fs::File::open(path) else {
        return PhotoMetadata::default();
    };
    let Ok(data) = exif::Reader::new().read_from_container(&mut BufReader::new(file)) else {
        return PhotoMetadata {
            orientation: 1,
            ..Default::default()
        };
    };
    let text = |tag| {
        data.get_field(tag, exif::In::PRIMARY)
            .and_then(|f| match &f.value {
                exif::Value::Ascii(v) => v
                    .first()
                    .map(|b| String::from_utf8_lossy(b).trim_matches('\0').to_owned()),
                _ => None,
            })
    };
    PhotoMetadata {
        orientation: data
            .get_field(exif::Tag::Orientation, exif::In::PRIMARY)
            .and_then(|f| f.value.get_uint(0))
            // The decoder treats reserved values such as 0 as unrotated.
            .filter(|orientation| (1..=8).contains(orientation))
            .unwrap_or(1),
        taken: text(exif::Tag::DateTimeOriginal)
            .or_else(|| text(exif::Tag::DateTimeDigitized))
            .or_else(|| text(exif::Tag::DateTime))
            .and_then(|s| parse_exif_datetime(&s))
            // Folder sorting uses the camera's calendar time as epoch seconds.
            // A local offset would shift dates from their previous sort keys.
            .map(|(date, _)| date.assume_utc().unix_timestamp()),
        camera: text(exif::Tag::Model).unwrap_or_default(),
    }
}

pub fn rotated_orientation(old: u32, clockwise: bool) -> u16 {
    let next = if clockwise {
        [0, 6, 7, 8, 5, 2, 3, 4, 1]
    } else {
        [0, 8, 5, 6, 7, 4, 1, 2, 3]
    };
    next[old.clamp(1, 8) as usize]
}

fn word(b: &[u8], at: usize, le: bool) -> Result<u16> {
    let a: [u8; 2] = b
        .get(at..at + 2)
        .context(tr("invalid-exif-offset"))?
        .try_into()?;
    Ok(if le {
        u16::from_le_bytes(a)
    } else {
        u16::from_be_bytes(a)
    })
}
fn dword(b: &[u8], at: usize, le: bool) -> Result<u32> {
    let a: [u8; 4] = b
        .get(at..at + 4)
        .context(tr("invalid-exif-offset"))?
        .try_into()?;
    Ok(if le {
        u32::from_le_bytes(a)
    } else {
        u32::from_be_bytes(a)
    })
}
fn w16(n: u16, le: bool) -> [u8; 2] {
    if le { n.to_le_bytes() } else { n.to_be_bytes() }
}
fn w32(n: u32, le: bool) -> [u8; 4] {
    if le { n.to_le_bytes() } else { n.to_be_bytes() }
}

/// Preserve unknown TIFF fields and their offsets by appending a new IFD0 when needed.
pub(crate) fn set_tiff_orientation(tiff: &[u8], orientation: u16) -> Result<Vec<u8>> {
    ensure!(tiff.len() >= 8, tr("truncated-tiff-header"));
    let le = match &tiff[..2] {
        b"II" => true,
        b"MM" => false,
        _ => bail!(tr("unknown-exif-byte-order")),
    };
    ensure!(word(tiff, 2, le)? == 42, tr("unsupported-tiff-header"));
    let offset = dword(tiff, 4, le)? as usize;
    let n = word(tiff, offset, le)? as usize;
    ensure!(n <= 4096, tr("too-many-exif-fields"));
    let end = offset
        .checked_add(2 + n * 12 + 4)
        .context("EXIF overflow")?;
    ensure!(end <= tiff.len(), tr("invalid-exif-table"));
    let mut out = tiff.to_vec();
    for i in 0..n {
        let p = offset + 2 + i * 12;
        if word(tiff, p, le)? == 0x112 {
            let field_type = word(tiff, p + 2, le)?;
            ensure!(
                dword(tiff, p + 4, le)? == 1
                    && (field_type == 3
                        || field_type == 9 && (1..=8).contains(&dword(tiff, p + 8, le)?)),
                tr("unsupported-orientation-field")
            );
            if field_type == 9 {
                // Some JPEG writers use inline SLONG for this tag. It has the
                // same IFD entry size as SHORT, so other metadata stays in place.
                out[p + 2..p + 4].copy_from_slice(&w16(3, le));
                out[p + 10..p + 12].fill(0);
            }
            out[p + 8..p + 10].copy_from_slice(&w16(orientation, le));
            return Ok(out);
        }
    }
    let new_offset = out.len();
    let mut entries: Vec<Vec<u8>> = (0..n)
        .map(|i| tiff[offset + 2 + i * 12..offset + 2 + (i + 1) * 12].to_vec())
        .collect();
    let mut entry = vec![];
    entry.extend(w16(0x112, le));
    entry.extend(w16(3, le));
    entry.extend(w32(1, le));
    entry.extend(w16(orientation, le));
    entry.extend([0, 0]);
    entries.push(entry);
    entries.sort_by_key(|v| word(v, 0, le).unwrap());
    out[4..8].copy_from_slice(&w32(new_offset as u32, le));
    out.extend(w16(entries.len() as u16, le));
    for e in entries {
        out.extend(e)
    }
    out.extend(&tiff[end - 4..end]);
    Ok(out)
}

pub fn jpeg_with_orientation(bytes: &[u8], orientation: u16) -> Result<Vec<u8>> {
    ensure!((1..=8).contains(&orientation), tr("invalid-orientation"));
    ensure!(
        bytes.starts_with(&[0xff, 0xd8]),
        tr("exif-writing-is-supported-for-jpeg-only")
    );
    // Validate the complete marker envelope before returning from an early EXIF match.
    let mut cursor = 2;
    let mut scan = false;
    let mut frame = false;
    while cursor + 4 <= bytes.len() {
        ensure!(bytes[cursor] == 0xff, tr("invalid-jpeg-marker"));
        while cursor < bytes.len() && bytes[cursor] == 0xff {
            cursor += 1;
        }
        let marker = *bytes.get(cursor).context(tr("truncated-jpeg-marker"))?;
        cursor += 1;
        ensure!(marker != 0xd9, tr("the-jpeg-contains-no-image-scan"));
        let len = word(bytes, cursor, false)? as usize;
        ensure!(
            len >= 2 && cursor + len <= bytes.len(),
            tr("incomplete-jpeg-segment")
        );
        if matches!(marker,0xc0..=0xc3|0xc5..=0xc7|0xc9..=0xcb|0xcd..=0xcf) {
            frame = true;
        }
        if marker == 0xda {
            ensure!(frame && len >= 6, tr("invalid-jpeg-structure"));
            scan = bytes[cursor + len..].windows(2).any(|b| b == [0xff, 0xd9]);
            break;
        }
        cursor += len;
    }
    ensure!(scan, tr("the-jpeg-is-incomplete-or-the-scan-end"));
    let mut pos = 2;
    while pos + 4 <= bytes.len() {
        ensure!(bytes[pos] == 0xff, tr("invalid-jpeg-marker"));
        let start = pos;
        while pos < bytes.len() && bytes[pos] == 0xff {
            pos += 1;
        }
        let marker = *bytes.get(pos).context(tr("truncated-jpeg"))?;
        pos += 1;
        if marker == 0xda || marker == 0xd9 {
            break;
        }
        ensure!(
            !(0xd0..=0xd8).contains(&marker) && marker != 1,
            tr("unexpected-jpeg-marker")
        );
        let len = word(bytes, pos, false)? as usize;
        ensure!(
            len >= 2 && pos + len <= bytes.len(),
            tr("invalid-jpeg-segment-length")
        );
        let data = &bytes[pos + 2..pos + len];
        if marker == 0xe1 && data.starts_with(b"Exif\0\0") {
            let tiff = set_tiff_orientation(&data[6..], orientation)?;
            let new_len = 2 + 6 + tiff.len();
            ensure!(new_len <= u16::MAX as usize, tr("the-exif-segment-is-full"));
            let mut out = Vec::with_capacity(bytes.len() + tiff.len());
            out.extend(&bytes[..start]);
            out.extend([0xff, 0xe1]);
            out.extend((new_len as u16).to_be_bytes());
            out.extend(b"Exif\0\0");
            out.extend(tiff);
            out.extend(&bytes[pos + len..]);
            return Ok(out);
        }
        pos += len;
    }
    let minimal = b"II\x2a\0\x08\0\0\0\0\0\0\0\0\0";
    let tiff = set_tiff_orientation(minimal, orientation)?;
    let mut out = Vec::with_capacity(bytes.len() + tiff.len() + 10);
    out.extend(&bytes[..2]);
    out.extend([0xff, 0xe1]);
    out.extend(((tiff.len() + 8) as u16).to_be_bytes());
    out.extend(b"Exif\0\0");
    out.extend(tiff);
    out.extend(&bytes[2..]);
    Ok(out)
}

pub fn rotate_jpeg(
    path: &Path,
    clockwise: bool,
    sidecar: &Path,
    policy: &std::sync::RwLock<crate::privacy::PrivacySnapshot>,
) -> Result<()> {
    rotate_jpeg_impl(path, clockwise, sidecar, policy, || {})
}

pub(crate) fn rotate_jpeg_impl(
    path: &Path,
    clockwise: bool,
    sidecar: &Path,
    policy: &std::sync::RwLock<crate::privacy::PrivacySnapshot>,
    before_publish: impl FnMut(),
) -> Result<()> {
    let identity = crate::crop::source_identity(path)?;
    rewrite_photo(path, sidecar, &identity, policy, before_publish, |output| {
        let bytes = read_photo_bytes(path)?;
        let new = jpeg_with_orientation(
            &bytes,
            rotated_orientation(read(path).orientation, clockwise),
        )?;
        output.write_all(&new)?;
        Ok(())
    })
}

pub(crate) const MAX_REWRITE_BYTES: u64 = 512 * 1024 * 1024;

pub(crate) fn read_photo_bytes(path: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MAX_REWRITE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_REWRITE_BYTES,
        tr("the-file-is-too-large-for-an-atomic")
    );
    Ok(bytes)
}

pub(crate) fn rewrite_photo(
    path: &Path,
    sidecar: &Path,
    expected: &crate::crop::SourceIdentity,
    policy: &std::sync::RwLock<crate::privacy::PrivacySnapshot>,
    mut before_publish: impl FnMut(),
    write: impl FnOnce(&mut fs::File) -> Result<()>,
) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        meta.is_file() && !meta.file_type().is_symlink(),
        tr("cannot-modify-a-link-or-folder")
    );
    ensure!(!meta.permissions().readonly(), tr("the-file-is-read-only"));
    ensure!(
        meta.len() <= MAX_REWRITE_BYTES,
        tr("the-file-is-too-large-for-an-atomic")
    );
    ensure!(
        crate::crop::SourceIdentity::from_metadata(&meta) == *expected,
        tr("another-application-changed-the-file")
    );
    let mut tmp =
        tempfile::NamedTempFile::new_in(path.parent().context(tr("the-folder-is-missing"))?)?;
    write(tmp.as_file_mut())?;
    tmp.as_file().set_permissions(meta.permissions())?;
    let times = fs::FileTimes::new().set_modified(meta.modified()?);
    tmp.as_file().set_times(times)?;
    tmp.as_file().sync_all()?;
    #[cfg(windows)]
    let mut tmp = tmp;
    #[cfg(not(windows))]
    let tmp = tmp;
    #[cfg(windows)]
    let mut delays = [5, 10, 20, 40, 80].into_iter();
    #[cfg_attr(
        not(windows),
        allow(clippy::never_loop, reason = "Only Windows retries sharing violations")
    )]
    loop {
        before_publish();
        let now = fs::symlink_metadata(path)?;
        ensure!(
            now.is_file()
                && !now.file_type().is_symlink()
                && crate::crop::SourceIdentity::from_metadata(&now) == *expected,
            tr("another-application-changed-the-file")
        );
        let guard = crate::privacy::commit_guard(
            policy,
            &[
                path,
                sidecar,
                path.parent().context(tr("the-folder-is-missing"))?,
            ],
        )?;
        let result = tmp.persist(path);
        drop(guard);
        match result {
            Ok(_) => return Ok(()),
            Err(error) => {
                #[cfg(windows)]
                if matches!(error.error.raw_os_error(), Some(5 | 32 | 33))
                    && let Some(ms) = delays.next()
                {
                    tmp = error.file;
                    std::thread::sleep(std::time::Duration::from_millis(ms));
                    continue;
                }
                return Err(error.error.into());
            }
        }
    }
}
