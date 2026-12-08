//! Read-only consumer of the freedesktop.org Thumbnail Managing Standard.
use gio::glib;
use gio::prelude::*;
use image::{DynamicImage, ImageBuffer};
use std::{
    fs::{File, OpenOptions},
    io::BufReader,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

const SIZES: [(&str, u32); 4] = [
    ("normal", 128),
    ("large", 256),
    ("x-large", 512),
    ("xx-large", 1024),
];
const MAX_PNG_BYTES: u64 = 8 * 1024 * 1024;

pub(super) fn load(path: &Path, size: u32) -> Option<DynamicImage> {
    let base = directories::BaseDirs::new()?;
    load_from(&base.cache_dir().join("thumbnails"), path, size)
}

fn load_from(cache: &Path, path: &Path, size: u32) -> Option<DynamicImage> {
    if !path.is_absolute() {
        return None;
    }
    let uri = gio::File::for_path(path).uri();
    // MD5 is the thumbnail filename mandated by the spec, not the identity
    // check. The PNG must also name this exact URI and match the original.
    let key = glib::compute_checksum_for_string(glib::ChecksumType::Md5, &uri)?;
    let name = format!("{key}.png");
    let mut source = None;
    for (directory, limit) in SIZES.into_iter().filter(|(_, limit)| *limit >= size) {
        let candidate = cache.join(directory).join(&name);
        let Ok(file) = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(candidate)
        else {
            continue;
        };
        let Ok(info) = file.metadata() else { continue };
        if !info.is_file() || info.len() > MAX_PNG_BYTES {
            continue;
        }
        // Check the user can still read the original. Do not return old
        // cached pixels for a removed or now-unreadable photo.
        if source.is_none() {
            let readable = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(path)
                .ok()?;
            let metadata = readable.metadata().ok()?;
            if !metadata.is_file() {
                return None;
            }
            source = Some(metadata);
        }
        if let Some(image) = decode(file, limit, size, &uri, source.as_ref()?) {
            return Some(image);
        }
    }
    None
}

fn decode(
    file: File,
    limit: u32,
    size: u32,
    uri: &str,
    source: &std::fs::Metadata,
) -> Option<DynamicImage> {
    let mut decoder = png::Decoder::new(BufReader::new(file));
    decoder.set_limits(png::Limits {
        bytes: MAX_PNG_BYTES as usize,
    });
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let (width, height) = reader.info().size();
    if !(size..=limit).contains(&width.max(height)) {
        return None;
    }

    let mut pixels = vec![0; reader.output_buffer_size()?];
    let out = reader.next_frame(&mut pixels).ok()?;
    // Text chunks are valid on either side of the image data.
    reader.finish().ok()?;
    let text = |name| {
        let mut matches = reader
            .info()
            .uncompressed_latin1_text
            .iter()
            .filter(|chunk| chunk.keyword == name);
        let value = matches.next().map(|chunk| chunk.text.as_str());
        matches.next().is_none().then_some(value)
    };
    if text("Thumb::URI")? != Some(uri)
        || text("Thumb::MTime")??.parse::<i64>().ok()? != source.mtime()
        || text("Thumb::Size")?.is_some_and(|size| size.parse::<u64>().ok() != Some(source.len()))
    {
        return None;
    }

    pixels.truncate(out.buffer_size());
    let (width, height) = (out.width, out.height);
    match out.color_type {
        png::ColorType::Grayscale => {
            ImageBuffer::from_raw(width, height, pixels).map(DynamicImage::ImageLuma8)
        }
        png::ColorType::GrayscaleAlpha => {
            ImageBuffer::from_raw(width, height, pixels).map(DynamicImage::ImageLumaA8)
        }
        png::ColorType::Rgb => {
            ImageBuffer::from_raw(width, height, pixels).map(DynamicImage::ImageRgb8)
        }
        png::ColorType::Rgba => {
            ImageBuffer::from_raw(width, height, pixels).map(DynamicImage::ImageRgba8)
        }
        png::ColorType::Indexed => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuses_valid_cache_and_ignores_stale_or_undersized_entries() {
        let temp = tempfile::tempdir().unwrap();
        let original = temp.path().join("photo é.jpg");
        // This is deliberately not a decodable photo. A returned image
        // proves that only the cache pixels were decoded.
        std::fs::write(&original, b"source").unwrap();
        let uri = gio::File::for_path(&original).uri();
        assert!(uri.contains("%20"));
        let key = glib::compute_checksum_for_string(glib::ChecksumType::Md5, &uri).unwrap();
        let cache = temp.path().join("thumbnails");
        let tier = cache.join("normal");
        std::fs::create_dir_all(&tier).unwrap();
        let path = tier.join(format!("{key}.png"));
        let metadata = original.metadata().unwrap();
        let create = |source_uri: &str, mtime: i64, size: u64| {
            let mut png = png::Encoder::new(File::create(&path).unwrap(), 128, 64);
            png.set_color(png::ColorType::Rgba);
            for (key, value) in [
                ("Thumb::URI", source_uri.to_owned()),
                ("Thumb::MTime", mtime.to_string()),
                ("Thumb::Size", size.to_string()),
            ] {
                png.add_text_chunk(key.to_owned(), value).unwrap();
            }
            png.write_header()
                .unwrap()
                .write_image_data(&[40, 60, 200, 255].repeat(128 * 64))
                .unwrap();
        };
        create("file:///wrong.jpg", metadata.mtime(), metadata.len());
        assert!(load_from(&cache, &original, 128).is_none());
        create(&uri, metadata.mtime() - 1, metadata.len());
        assert!(load_from(&cache, &original, 128).is_none());
        create(&uri, metadata.mtime(), metadata.len() + 1);
        assert!(load_from(&cache, &original, 128).is_none());
        create(&uri, metadata.mtime(), metadata.len());
        assert!(load_from(&cache, &original, 129).is_none());
        let image = load_from(&cache, &original, 128).unwrap();
        assert_eq!((image.width(), image.height()), (128, 64));
        assert_eq!(image.to_rgba8().get_pixel(7, 7).0, [40, 60, 200, 255]);
        std::fs::remove_file(original.clone()).unwrap();
        assert!(load_from(&cache, &original, 128).is_none());
    }
}
