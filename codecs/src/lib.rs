use std::ffi::c_void;

#[cfg(feature = "jp2")]
use jp2::decode;
#[cfg(feature = "jp2")]
mod jp2;

#[cfg(any(
    all(feature = "tga", feature = "pnm"),
    all(feature = "tga", feature = "jxl"),
    all(feature = "pnm", feature = "jxl"),
    all(
        feature = "heif",
        any(feature = "tga", feature = "pnm", feature = "jxl")
    ),
    all(
        feature = "svg",
        any(feature = "tga", feature = "pnm", feature = "jxl", feature = "heif")
    ),
    all(
        feature = "jp2",
        any(
            feature = "tga",
            feature = "pnm",
            feature = "jxl",
            feature = "heif",
            feature = "svg"
        )
    ),
    all(
        feature = "jxr",
        any(
            feature = "tga",
            feature = "pnm",
            feature = "jxl",
            feature = "heif",
            feature = "svg",
            feature = "jp2"
        )
    ),
    not(any(
        feature = "tga",
        feature = "pnm",
        feature = "jxl",
        feature = "heif",
        feature = "svg",
        feature = "jp2",
        feature = "jxr"
    ))
))]
compile_error!("Select exactly one codec feature: tga, pnm, jxl, heif, svg, jp2 or jxr");

#[cfg(feature = "svg")]
use svg::decode;
#[cfg(feature = "svg")]
mod svg;

#[cfg(feature = "jxr")]
mod jxr;
#[cfg(feature = "jxr")]
use jxr::decode;

const MAX_INPUT: usize = 128 * 1024 * 1024;
const MAX_RGBA: u64 = 384 * 1024 * 1024;
type Allocate = unsafe extern "C" fn(*mut c_void, u32, u32) -> *mut u8;

fn rgba_len(width: u32, height: u32) -> Option<usize> {
    if !(1..=32768).contains(&width) || !(1..=32768).contains(&height) {
        return None;
    }
    let len = u64::from(width) * u64::from(height) * 4;
    (len <= MAX_RGBA).then_some(len as usize)
}

#[cfg(any(feature = "tga", feature = "pnm"))]
fn decode(input: &[u8]) -> Option<image::RgbaImage> {
    use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
    use std::io::Cursor;

    let format = if cfg!(feature = "tga") {
        ImageFormat::Tga
    } else {
        ImageFormat::Pnm
    };
    let mut reader = ImageReader::with_format(Cursor::new(input), format);
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_RGBA);
    limits.max_image_width = Some(32768);
    limits.max_image_height = Some(32768);
    reader.limits(limits);
    let decoder = reader.into_decoder().ok()?;
    let (width, height) = decoder.dimensions();
    rgba_len(width, height)?;
    Some(DynamicImage::from_decoder(decoder).ok()?.into_rgba8())
}

#[cfg(feature = "heif")]
fn decode(input: &[u8]) -> Option<image::RgbaImage> {
    let info = heifer::read_info(input).ok()?;
    rgba_len(info.width, info.height)?;
    // The viewer already runs concurrent decode workers. Keep each optional
    // decode bounded and convert embedded wide-gamut data to display sRGB.
    let options = heifer::Options::new()
        .with_max_threads(1)
        .with_max_memory_bytes(MAX_RGBA);
    let decoded = heifer::decode_srgb_rgba8(input, &options).ok()?;
    rgba_len(decoded.width, decoded.height)?;
    image::RgbaImage::from_raw(decoded.width, decoded.height, decoded.data)
}

#[cfg(feature = "jxl")]
fn decode(input: &[u8]) -> Option<image::RgbaImage> {
    use jxl_oxide::{AllocTracker, EnumColourEncoding, JxlImage, Moxcms, RenderingIntent};

    let mut image = JxlImage::builder()
        .alloc_tracker(AllocTracker::with_limit(MAX_RGBA as usize))
        .read(input)
        .ok()?;
    rgba_len(image.width(), image.height())?;
    image.set_cms(Moxcms);
    image.request_color_encoding(EnumColourEncoding::srgb(RenderingIntent::Relative));
    if image.pixel_format().has_black() {
        return None;
    }
    let frame = image.render_frame(0).ok()?;
    let mut stream = frame.stream();
    let (width, height) = (stream.width(), stream.height());
    let mut rgba = vec![0; rgba_len(width, height)?];
    let channels = stream.channels() as usize;
    if !(1..=4).contains(&channels) {
        return None;
    }
    if channels == 4 {
        if stream.write_to_buffer(&mut rgba) != rgba.len() {
            return None;
        }
    } else {
        let mut row = vec![0; width as usize * channels];
        for rgba_row in rgba.chunks_exact_mut(width as usize * 4) {
            if stream.write_to_buffer(&mut row) != row.len() {
                return None;
            }
            for (source, target) in row
                .chunks_exact(channels)
                .zip(rgba_row.as_chunks_mut::<4>().0)
            {
                *target = match source {
                    [gray] => [*gray, *gray, *gray, 255],
                    [gray, alpha] => [*gray, *gray, *gray, *alpha],
                    [red, green, blue] => [*red, *green, *blue, 255],
                    _ => return None,
                };
            }
        }
    }
    image::RgbaImage::from_raw(width, height, rgba)
}

/// # Safety
/// The caller supplies readable input bytes and a synchronous allocator
/// returning writable storage for width × height × 4 bytes, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn atomviewer_decode_rgba_v1(
    input: *const u8,
    len: usize,
    context: *mut c_void,
    allocate: Allocate,
) -> i32 {
    unsafe { decode_rgba(input, len, context, allocate, decode) }
}

/// # Safety
/// The caller supplies readable input bytes and a synchronous allocator
/// returning writable storage for width × height × 4 bytes, or null.
/// A longest side of zero requests the codec's full-size output.
#[cfg(any(feature = "svg", feature = "jp2", feature = "jxr"))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn atomviewer_decode_rgba_at_size_v1(
    input: *const u8,
    len: usize,
    context: *mut c_void,
    allocate: Allocate,
    longest_side: u32,
) -> i32 {
    #[cfg(feature = "jp2")]
    use jp2::decode_at_size;
    #[cfg(feature = "jxr")]
    use jxr::decode_at_size;
    #[cfg(feature = "svg")]
    use svg::decode_at_size;
    unsafe {
        decode_rgba(input, len, context, allocate, |bytes| {
            decode_at_size(bytes, longest_side)
        })
    }
}

unsafe fn decode_rgba(
    input: *const u8,
    len: usize,
    context: *mut c_void,
    allocate: Allocate,
    decode: impl FnOnce(&[u8]) -> Option<image::RgbaImage> + std::panic::UnwindSafe,
) -> i32 {
    if input.is_null() || context.is_null() || len == 0 || len > MAX_INPUT {
        return 1;
    }
    let result = std::panic::catch_unwind(|| {
        let rgba = decode(unsafe { std::slice::from_raw_parts(input, len) })?;
        let dst = unsafe { allocate(context, rgba.width(), rgba.height()) };
        if dst.is_null() {
            return None;
        }
        unsafe { std::ptr::copy_nonoverlapping(rgba.as_raw().as_ptr(), dst, rgba.as_raw().len()) };
        Some(())
    });
    if matches!(result, Ok(Some(()))) { 0 } else { 1 }
}

#[cfg(all(test, feature = "heif"))]
mod tests {
    use super::*;

    #[test]
    fn decodes_color_heic_and_avif() {
        let fixtures: [&[u8]; 2] = [
            include_bytes!("../tests/fixtures/synthetic.heic"),
            include_bytes!("../tests/fixtures/synthetic.avif"),
        ];
        for encoded in fixtures {
            let image = decode(encoded).expect("fixture should decode");
            assert_eq!(image.dimensions(), (32, 24));
            let pixel = image.get_pixel(16, 12);
            assert!((90..145).contains(&pixel[0]));
            assert!((95..145).contains(&pixel[1]));
            assert!((145..185).contains(&pixel[2]));
            assert_eq!(pixel[3], 255);
        }
    }
}
