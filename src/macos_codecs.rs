//! Image I/O fallback. Input comes from the already-authorized open file.
use crate::image_formats::{SystemFormat, normalized_extension};
use anyhow::{Context, Result, ensure};
use core_foundation::{
    array::{CFArray, CFArrayRef},
    base::TCFType,
    boolean::CFBoolean,
    data::CFData,
    dictionary::CFDictionary,
    number::CFNumber,
    string::CFString,
};
use image::{DynamicImage, RgbaImage, metadata::Orientation};
use std::{
    ffi::c_void,
    fs::File,
    io::{Read, Seek, SeekFrom},
    ptr,
};

type CfRef = *const c_void;

struct Owned(CfRef);

impl Owned {
    fn new(value: CfRef) -> Result<Self> {
        ensure!(!value.is_null(), "Image I/O object could not be created");
        Ok(Self(value))
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) };
    }
}

#[repr(C)]
struct Rect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(value: CfRef);
    fn CFDictionaryGetValue(dict: CfRef, key: CfRef) -> CfRef;
    fn CFNumberGetValue(number: CfRef, kind: isize, output: *mut i32) -> bool;
}

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageSourceCopyTypeIdentifiers() -> CFArrayRef;
    fn CGImageDestinationCopyTypeIdentifiers() -> CFArrayRef;
    fn CGImageSourceCreateWithData(data: CfRef, options: CfRef) -> CfRef;
    fn CGImageSourceGetPrimaryImageIndex(source: CfRef) -> usize;
    fn CGImageSourceCopyPropertiesAtIndex(source: CfRef, index: usize, options: CfRef) -> CfRef;
    fn CGImageSourceCreateImageAtIndex(source: CfRef, index: usize, options: CfRef) -> CfRef;
    fn CGImageSourceCreateThumbnailAtIndex(source: CfRef, index: usize, options: CfRef) -> CfRef;
    static kCGImageSourceCreateThumbnailFromImageIfAbsent: CfRef;
    static kCGImageSourceThumbnailMaxPixelSize: CfRef;
    static kCGImagePropertyPixelWidth: CfRef;
    static kCGImagePropertyPixelHeight: CfRef;
    static kCGImagePropertyOrientation: CfRef;
}

pub(crate) fn formats() -> Result<Vec<SystemFormat>> {
    use objc2::rc::autoreleasepool;
    use objc2_foundation::NSString;
    use objc2_uniform_type_identifiers::{UTTagClassFilenameExtension, UTType};
    use std::collections::BTreeSet;

    fn identifiers(array: CFArrayRef) -> Result<Vec<String>> {
        ensure!(
            !array.is_null(),
            "Image I/O did not return its supported types"
        );
        let array = unsafe { CFArray::<CFString>::wrap_under_create_rule(array) };
        Ok(array.iter().map(|value| value.to_string()).collect())
    }

    let readable = identifiers(unsafe { CGImageSourceCopyTypeIdentifiers() })?;
    let writable: BTreeSet<_> = identifiers(unsafe { CGImageDestinationCopyTypeIdentifiers() })?
        .into_iter()
        .collect();
    Ok(autoreleasepool(|_| {
        readable
            .into_iter()
            .filter_map(|identifier| {
                let content_type = UTType::typeWithIdentifier(&NSString::from_str(&identifier))?;
                if !content_type
                    .conformsToType(unsafe { objc2_uniform_type_identifiers::UTTypeImage })
                {
                    return None;
                }
                let tags = content_type.tags();
                let extensions: Vec<_> = tags
                    .objectForKey(unsafe { UTTagClassFilenameExtension })
                    .into_iter()
                    .flat_map(|values| values.to_vec())
                    .filter_map(|value| normalized_extension(&value.to_string()))
                    .collect();
                let name = content_type
                    .localizedDescription()
                    .map(|name| name.to_string())
                    .unwrap_or_else(|| identifier.clone());
                Some(SystemFormat {
                    name,
                    writable: if writable.contains(&identifier) {
                        extensions.clone()
                    } else {
                        Vec::new()
                    },
                    extensions,
                    associations: vec![identifier],
                })
            })
            .collect()
    }))
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGImageGetWidth(image: CfRef) -> usize;
    fn CGImageGetHeight(image: CfRef) -> usize;
    fn CGColorSpaceCreateWithName(name: CfRef) -> CfRef;
    static kCGColorSpaceSRGB: CfRef;
    fn CGBitmapContextCreate(
        data: *mut u8,
        width: usize,
        height: usize,
        bits_per_component: usize,
        row_bytes: usize,
        color_space: CfRef,
        bitmap_info: u32,
    ) -> CfRef;
    fn CGContextDrawImage(context: CfRef, rect: Rect, image: CfRef);
}

pub(crate) fn decode(
    mut file: &File,
    longest_side: Option<u32>,
) -> Result<(DynamicImage, Orientation)> {
    const INPUT_LIMIT: u64 = 128 * 1024 * 1024;
    file.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    file.take(INPUT_LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= INPUT_LIMIT,
        "Image I/O input too large"
    );
    let data = CFData::from_buffer(&bytes);
    // Every Create/Copy result is kept alive through the draw. The bitmap
    // context borrows our buffer and is released before we change the pixels.
    unsafe {
        let source = Owned::new(CGImageSourceCreateWithData(
            data.as_CFTypeRef(),
            ptr::null(),
        ))?;
        let index = CGImageSourceGetPrimaryImageIndex(source.0);
        let props = Owned::new(CGImageSourceCopyPropertiesAtIndex(
            source.0,
            index,
            ptr::null(),
        ))?;
        let number = |key| {
            let value = CFDictionaryGetValue(props.0, key);
            let mut output = 0_i32;
            // kCFNumberSInt32Type
            (!value.is_null() && CFNumberGetValue(value, 3, &mut output)).then_some(output)
        };
        let width = number(kCGImagePropertyPixelWidth).context("unknown image width")? as u32;
        let height = number(kCGImagePropertyPixelHeight).context("unknown image height")? as u32;
        super::system_codecs::rgba_len(width, height).context("invalid image dimensions")?;
        let orientation = number(kCGImagePropertyOrientation)
            .and_then(|value| u8::try_from(value).ok())
            .and_then(Orientation::from_exif)
            .unwrap_or(Orientation::NoTransforms);
        let target = super::system_codecs::thumbnail_dimensions(width, height, longest_side);
        let thumbnail = target != (width, height);
        let image = if thumbnail {
            let key = |value: CfRef| CFString::wrap_under_get_rule(value.cast());
            let options = CFDictionary::from_CFType_pairs(&[
                (
                    key(kCGImageSourceCreateThumbnailFromImageIfAbsent),
                    CFBoolean::true_value().as_CFType(),
                ),
                (
                    key(kCGImageSourceThumbnailMaxPixelSize),
                    CFNumber::from(target.0.max(target.1) as i32).as_CFType(),
                ),
            ]);
            Owned::new(CGImageSourceCreateThumbnailAtIndex(
                source.0,
                index,
                options.as_CFTypeRef(),
            ))?
        } else {
            Owned::new(CGImageSourceCreateImageAtIndex(
                source.0,
                index,
                ptr::null(),
            ))?
        };
        let actual = (
            u32::try_from(CGImageGetWidth(image.0))?,
            u32::try_from(CGImageGetHeight(image.0))?,
        );
        ensure!(
            if thumbnail {
                actual.0.max(actual.1) <= target.0.max(target.1)
            } else {
                actual == (width, height)
            },
            "unexpected Image I/O output dimensions"
        );
        Ok((rgba_from_cg_image(image.0, actual)?, orientation))
    }
}

/// # Safety
/// The caller keeps a valid CGImage alive until this function returns.
pub(crate) unsafe fn rgba_thumbnail(image: *const c_void, max_size: u32) -> Option<DynamicImage> {
    let width = u32::try_from(unsafe { CGImageGetWidth(image) }).ok()?;
    let height = u32::try_from(unsafe { CGImageGetHeight(image) }).ok()?;
    if width.max(height) > max_size {
        return None;
    }
    unsafe { rgba_from_cg_image(image, (width, height)).ok() }
}

/// Safety: keep a valid CGImage of the specified dimensions alive through the draw.
unsafe fn rgba_from_cg_image(
    image: *const c_void,
    (width, height): (u32, u32),
) -> Result<DynamicImage> {
    unsafe {
        let len =
            super::system_codecs::rgba_len(width, height).context("invalid output dimensions")?;
        let space = Owned::new(CGColorSpaceCreateWithName(kCGColorSpaceSRGB))?;
        let mut pixels = vec![0_u8; len];
        {
            // kCGBitmapByteOrder32Big | kCGImageAlphaPremultipliedLast
            let context = Owned::new(CGBitmapContextCreate(
                pixels.as_mut_ptr(),
                width as usize,
                height as usize,
                8,
                width as usize * 4,
                space.0,
                (4 << 12) | 1,
            ))?;
            CGContextDrawImage(
                context.0,
                Rect {
                    x: 0.0,
                    y: 0.0,
                    width: f64::from(width),
                    height: f64::from(height),
                },
                image,
            );
        }
        for pixel in pixels.as_chunks_mut::<4>().0 {
            let alpha = u32::from(pixel[3]);
            if alpha != 0 && alpha != 255 {
                for channel in &mut pixel[..3] {
                    *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
                }
            }
        }
        let image =
            RgbaImage::from_raw(width, height, pixels).context("invalid Image I/O pixel buffer")?;
        Ok(DynamicImage::ImageRgba8(image))
    }
}
