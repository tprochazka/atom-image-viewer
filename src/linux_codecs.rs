//! Optional distribution-provided GdkPixbuf loaders. No startup dependency.
use crate::image_formats::{SystemFormat, normalized_extension};
use anyhow::{Context, Result, ensure};
use image::{DynamicImage, RgbaImage, metadata::Orientation};
use std::{
    ffi::{CStr, c_char, c_int, c_void},
    fs::File,
    os::fd::AsRawFd,
    ptr::{self, NonNull},
    sync::OnceLock,
};

struct Pixbuf(NonNull<c_void>);

impl Drop for Pixbuf {
    fn drop(&mut self) {
        unsafe { gio::glib::gobject_ffi::g_object_unref(self.0.as_ptr().cast()) };
    }
}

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

pub(crate) fn decode(file: &File) -> Result<(DynamicImage, Orientation)> {
    type Query = unsafe extern "C" fn(*const c_char, *mut c_int, *mut c_int) -> *mut c_void;
    type Open = unsafe extern "C" fn(*const c_char, *mut *mut c_void) -> *mut c_void;
    type Int = unsafe extern "C" fn(*mut c_void) -> c_int;
    type ReadPixels = unsafe extern "C" fn(*mut c_void) -> *const u8;
    type ByteLength = unsafe extern "C" fn(*mut c_void) -> usize;
    type OptionValue = unsafe extern "C" fn(*mut c_void, *const c_char) -> *const c_char;
    let path = std::ffi::CString::new(format!("/proc/self/fd/{}", file.as_raw_fd()))?;
    // Load only the distribution library. No executable, environment override,
    // temporary photo, or path re-open outside the already-open descriptor.
    let lib = library()?;
    unsafe {
        let query = lib.get::<Query>(b"gdk_pixbuf_get_file_info")?;
        let open = lib.get::<Open>(b"gdk_pixbuf_new_from_file")?;
        let width_of = lib.get::<Int>(b"gdk_pixbuf_get_width")?;
        let height_of = lib.get::<Int>(b"gdk_pixbuf_get_height")?;
        let channels_of = lib.get::<Int>(b"gdk_pixbuf_get_n_channels")?;
        let stride_of = lib.get::<Int>(b"gdk_pixbuf_get_rowstride")?;
        let depth_of = lib.get::<Int>(b"gdk_pixbuf_get_bits_per_sample")?;
        let read = lib.get::<ReadPixels>(b"gdk_pixbuf_read_pixels")?;
        let byte_length = lib.get::<ByteLength>(b"gdk_pixbuf_get_byte_length")?;
        let option = lib.get::<OptionValue>(b"gdk_pixbuf_get_option")?;
        let (mut width, mut height) = (0, 0);
        ensure!(
            !query(path.as_ptr(), &mut width, &mut height).is_null(),
            "no installed GdkPixbuf loader accepted the image"
        );
        let len = super::system_codecs::rgba_len(width as u32, height as u32)
            .context("invalid image dimensions")?;
        let pixbuf = Pixbuf(
            NonNull::new(open(path.as_ptr(), ptr::null_mut()))
                .context("GdkPixbuf decode failed")?,
        );
        let raw = pixbuf.0.as_ptr();
        let channels = channels_of(raw);
        let stride = stride_of(raw);
        ensure!(
            width_of(raw) == width
                && height_of(raw) == height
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
