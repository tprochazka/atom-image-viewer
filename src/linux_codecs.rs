//! Optional distribution-provided GdkPixbuf loaders. No startup dependency.
use crate::image_formats::{SystemFormat, normalized_extension};
use anyhow::{Context, Result, ensure};
use image::{DynamicImage, RgbaImage, metadata::Orientation};
use std::{
    cell::Cell,
    ffi::{CStr, c_char, c_int, c_void},
    fs::File,
    io::{Read, Seek, SeekFrom},
    ptr,
    rc::Rc,
    sync::OnceLock,
};

fn library() -> Result<&'static libloading::Library> {
    // Loaders can register GObject types, so keep their owning library resident.
    static LIBRARY: OnceLock<Result<libloading::Library, String>> = OnceLock::new();
    LIBRARY
        .get_or_init(|| {
            unsafe { libloading::Library::new("libgdk_pixbuf-2.0.so.0") }
                .map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(|error| anyhow::anyhow!("GdkPixbuf is unavailable: {error}"))
}

pub(crate) fn formats() -> Result<Vec<SystemFormat>> {
    use gio::glib::ffi::{GSList, g_free, g_slist_free, g_strfreev};
    type Strings = unsafe extern "C" fn(*mut c_void) -> *mut *mut c_char;
    type Flag = unsafe extern "C" fn(*mut c_void) -> c_int;
    let lib = library()?;
    let mut formats = Vec::new();
    unsafe {
        let all = lib.get::<unsafe extern "C" fn() -> *mut GSList>(b"gdk_pixbuf_get_formats")?;
        let extensions = lib.get::<Strings>(b"gdk_pixbuf_format_get_extensions")?;
        let mime = lib.get::<Strings>(b"gdk_pixbuf_format_get_mime_types")?;
        let name = lib.get::<unsafe extern "C" fn(*mut c_void) -> *mut c_char>(
            b"gdk_pixbuf_format_get_name",
        )?;
        let disabled = lib.get::<Flag>(b"gdk_pixbuf_format_is_disabled")?;
        let writable = lib.get::<Flag>(b"gdk_pixbuf_format_is_writable")?;
        let take_strings = |values: *mut *mut c_char| {
            let mut list = Vec::new();
            if !values.is_null() {
                let mut cursor = values;
                while !(*cursor).is_null() {
                    if let Ok(value) = CStr::from_ptr(*cursor).to_str() {
                        list.push(value.to_owned());
                    }
                    cursor = cursor.add(1);
                }
                g_strfreev(values);
            }
            list
        };
        let head = all();
        let mut item = head;
        while let Some(entry) = item.as_ref() {
            item = entry.next;
            let data = entry.data;
            if disabled(data) != 0 {
                continue;
            }
            let value = name(data);
            if value.is_null() {
                continue;
            }
            let name = CStr::from_ptr(value).to_string_lossy().to_ascii_uppercase();
            g_free(value.cast());
            let extensions: Vec<_> = take_strings(extensions(data))
                .iter()
                .filter_map(|extension| normalized_extension(extension))
                .collect();
            formats.push(SystemFormat {
                name,
                writable: if writable(data) != 0 {
                    extensions.clone()
                } else {
                    Vec::new()
                },
                extensions,
                associations: take_strings(mime(data))
                    .into_iter()
                    .filter(|value| value.starts_with("image/"))
                    .collect(),
            });
        }
        g_slist_free(head);
    }
    Ok(formats)
}

pub(crate) fn decode(
    mut file: &File,
    longest_side: Option<u32>,
) -> Result<(DynamicImage, Orientation)> {
    use crate::system_codecs::{rgba_len, thumbnail_dimensions};
    use gio::glib::{Object, gobject_ffi::GObject, prelude::*, translate::from_glib_full};

    type Write = unsafe extern "C" fn(*mut c_void, *const u8, usize, *mut *mut c_void) -> c_int;
    type Close = unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> c_int;
    type SetSize = unsafe extern "C" fn(*mut c_void, c_int, c_int);
    type Int = unsafe extern "C" fn(*mut c_void) -> c_int;
    type ReadPixels = unsafe extern "C" fn(*mut c_void) -> *const u8;
    type ByteLength = unsafe extern "C" fn(*mut c_void) -> usize;
    type OptionValue = unsafe extern "C" fn(*mut c_void, *const c_char) -> *const c_char;
    // Feed the already-authorized bytes. A loader receives no filename or
    // base directory to resolve external resources against.
    let lib = library()?;
    unsafe {
        let new_loader =
            lib.get::<unsafe extern "C" fn() -> *mut GObject>(b"gdk_pixbuf_loader_new")?;
        let write = lib.get::<Write>(b"gdk_pixbuf_loader_write")?;
        let close = lib.get::<Close>(b"gdk_pixbuf_loader_close")?;
        let set_size = *lib.get::<SetSize>(b"gdk_pixbuf_loader_set_size")?;
        let pixbuf = lib.get::<unsafe extern "C" fn(*mut c_void) -> *mut c_void>(
            b"gdk_pixbuf_loader_get_pixbuf",
        )?;
        let width_of = lib.get::<Int>(b"gdk_pixbuf_get_width")?;
        let height_of = lib.get::<Int>(b"gdk_pixbuf_get_height")?;
        let channels_of = lib.get::<Int>(b"gdk_pixbuf_get_n_channels")?;
        let stride_of = lib.get::<Int>(b"gdk_pixbuf_get_rowstride")?;
        let depth_of = lib.get::<Int>(b"gdk_pixbuf_get_bits_per_sample")?;
        let read = lib.get::<ReadPixels>(b"gdk_pixbuf_read_pixels")?;
        let byte_length = lib.get::<ByteLength>(b"gdk_pixbuf_get_byte_length")?;
        let option = lib.get::<OptionValue>(b"gdk_pixbuf_get_option")?;
        let loader = new_loader();
        ensure!(!loader.is_null(), "GdkPixbuf loader allocation failed");
        let loader: Object = from_glib_full(loader);
        let size = Rc::new(Cell::new(None));
        let signal_size = Rc::clone(&size);
        loader.connect_local("size-prepared", false, move |values| {
            let loader = values[0].get::<Object>().ok()?;
            let width = values[1].get::<i32>().ok()? as u32;
            let height = values[2].get::<i32>().ok()? as u32;
            let target =
                rgba_len(width, height).map(|_| thumbnail_dimensions(width, height, longest_side));
            signal_size.set(Some(target));
            // Ask the loader to avoid output allocation for invalid dimensions,
            // even if it finishes decoding before this chunk returns to Rust.
            if target != Some((width, height)) {
                let (width, height) = target.unwrap_or((1, 1));
                set_size(loader.as_ptr().cast(), width as i32, height as i32);
            }
            None
        });
        let loader = loader.as_ptr().cast::<c_void>();
        let input = (|| {
            const INPUT_LIMIT: usize = 128 * 1024 * 1024;
            file.seek(SeekFrom::Start(0))?;
            let mut total = 0;
            let mut bytes = [0; 32 * 1024];
            loop {
                let count = file.read(&mut bytes)?;
                if count == 0 {
                    return Ok(());
                }
                total += count;
                ensure!(total <= INPUT_LIMIT, "GdkPixbuf input too large");
                ensure!(
                    write(loader, bytes.as_ptr(), count, ptr::null_mut()) != 0,
                    "GdkPixbuf decode failed"
                );
                ensure!(size.get() != Some(None), "invalid image dimensions");
            }
        })();
        let closed = close(loader, ptr::null_mut()) != 0;
        input?;
        ensure!(closed, "GdkPixbuf could not finish decoding");
        let (target_width, target_height) =
            size.get().flatten().context("invalid image dimensions")?;
        let raw = pixbuf(loader);
        ensure!(!raw.is_null(), "GdkPixbuf returned no image");
        let width = width_of(raw);
        let height = height_of(raw);
        let len = rgba_len(width as u32, height as u32).context("invalid output dimensions")?;
        let channels = channels_of(raw);
        let stride = stride_of(raw);
        ensure!(
            width as u32 <= target_width
                && height as u32 <= target_height
                && depth_of(raw) == 8
                && matches!(channels, 3 | 4)
                && stride >= width * channels,
            "invalid GdkPixbuf output"
        );
        let data = read(raw);
        ensure!(!data.is_null(), "missing GdkPixbuf output");
        let row_len = (width * channels) as usize;
        let stride = stride as usize;
        let end = (height as usize - 1)
            .checked_mul(stride)
            .and_then(|offset| offset.checked_add(row_len))
            .context("invalid pixbuf stride")?;
        ensure!(byte_length(raw) >= end, "incomplete GdkPixbuf output");
        let mut pixels = Vec::with_capacity(len);
        // The last GdkPixbuf row need not contain the padding included in the stride.
        for row in 0..height as usize {
            let row = std::slice::from_raw_parts(data.add(row * stride), row_len);
            if channels == 4 {
                pixels.extend_from_slice(row);
            } else {
                for rgb in row.as_chunks::<3>().0 {
                    pixels.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                }
            }
        }
        let orientation = option(raw, c"orientation".as_ptr());
        let orientation = if orientation.is_null() {
            None
        } else {
            CStr::from_ptr(orientation)
                .to_str()
                .ok()
                .and_then(|value| value.parse().ok())
                .and_then(Orientation::from_exif)
        }
        .unwrap_or(Orientation::NoTransforms);
        let image = RgbaImage::from_raw(width as u32, height as u32, pixels)
            .context("invalid GdkPixbuf pixel buffer")?;
        Ok((DynamicImage::ImageRgba8(image), orientation))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_a_thumbnail_from_the_open_file_without_its_path() {
        if library().is_err() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("synthetic.png");
        RgbaImage::from_pixel(120, 80, image::Rgba([90, 30, 180, 255]))
            .save(&path)
            .unwrap();
        let file = File::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        let (pixels, orientation) = decode(&file, Some(30)).unwrap();
        assert_eq!((pixels.width(), pixels.height()), (30, 20));
        assert_eq!(pixels.to_rgba8().get_pixel(5, 5).0, [90, 30, 180, 255]);
        assert_eq!(orientation, Orientation::NoTransforms);
    }
}
