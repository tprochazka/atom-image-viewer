//! Public Quick Look Thumbnailing, only used for local, public, unedited gallery images.
use block2::RcBlock;
use image::DynamicImage;
use objc2::{AnyThread, rc::autoreleasepool};
use objc2_foundation::{NSError, NSSize, NSURL};
use objc2_quick_look_thumbnailing::{
    QLThumbnailGenerationRequest, QLThumbnailGenerationRequestRepresentationTypes,
    QLThumbnailGenerator, QLThumbnailRepresentation,
};
use std::{
    ffi::CString,
    os::unix::ffi::OsStrExt,
    path::Path,
    ptr::NonNull,
    sync::{Mutex, mpsc},
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_millis(40);
const COOLDOWN: Duration = Duration::from_secs(2);
static SKIP_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);

pub(super) fn thumbnail(path: &Path, size: u32) -> Option<DynamicImage> {
    // Limit requests to raster photos. SVG and animated GIF keep their viewer rendering paths.
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    if !matches!(
        extension.as_str(),
        "jpeg"
            | "jpg"
            | "jpe"
            | "jfif"
            | "png"
            | "webp"
            | "tif"
            | "tiff"
            | "heic"
            | "heif"
            | "hif"
            | "avif"
    ) || SKIP_UNTIL
        .lock()
        .ok()?
        .is_some_and(|until| until > Instant::now())
    {
        return None;
    }

    match request(path, size, WAIT) {
        Ok(image) => image,
        Err(mpsc::RecvTimeoutError::Disconnected) => None,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            // Avoid adding the full wait to every tile when the service is slow.
            if let Ok(mut until) = SKIP_UNTIL.lock() {
                *until = Some(Instant::now() + COOLDOWN);
            }
            None
        }
    }
}

fn request(
    path: &Path,
    size: u32,
    wait: Duration,
) -> Result<Option<DynamicImage>, mpsc::RecvTimeoutError> {
    let Ok(path_bytes) = CString::new(path.as_os_str().as_bytes()) else {
        return Ok(None);
    };
    autoreleasepool(|_| unsafe {
        // The URL copies the filesystem path. Use actual filesystem bytes for non-UTF-8 paths.
        let url = NSURL::fileURLWithFileSystemRepresentation_isDirectory_relativeToURL(
            NonNull::from(path_bytes.as_c_str()).cast(),
            false,
            None,
        );
        let points = f64::from(size);
        let request =
            QLThumbnailGenerationRequest::initWithFileAtURL_size_scale_representationTypes(
                QLThumbnailGenerationRequest::alloc(),
                &url,
                NSSize::new(points, points),
                1.0,
                QLThumbnailGenerationRequestRepresentationTypes::Thumbnail,
            );
        let generator = QLThumbnailGenerator::sharedGenerator();
        let (send, receive) = mpsc::sync_channel(1);
        let completion = RcBlock::new(
            move |representation: *mut QLThumbnailRepresentation, error: *mut NSError| {
                // Only owned pixels leave the callback. A late reply cannot touch viewer state.
                let pixels = representation
                    .as_ref()
                    .filter(|_| error.is_null())
                    .and_then(|rep| {
                        let image = rep.CGImage();
                        crate::macos_codecs::rgba_thumbnail(
                            std::ptr::from_ref(&*image).cast(),
                            size,
                        )
                    });
                let _ = send.try_send(pixels);
            },
        );
        generator.generateBestRepresentationForRequest_completionHandler(&request, &completion);
        let result = receive.recv_timeout(wait);
        if matches!(result, Err(mpsc::RecvTimeoutError::Timeout)) {
            generator.cancelRequest(&request);
        }
        result
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a running macOS Quick Look service"]
    fn native_quick_look_returns_photo_pixels_and_handles_missing_files() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("photo.png");
        image::RgbImage::from_pixel(120, 80, image::Rgb([37, 114, 198]))
            .save(&path)
            .unwrap();
        let thumbnail = request(&path, 120, Duration::from_secs(5))
            .unwrap()
            .expect("Quick Look must return a photo thumbnail");
        assert_eq!((thumbnail.width(), thumbnail.height()), (120, 80));
        let rgb = thumbnail.to_rgb8();
        let [red, green, blue] = rgb.get_pixel(60, 40).0;
        assert!(blue > green && green > red);
        let missing = directory.path().join("missing.png");
        assert!(
            request(&missing, 120, Duration::from_secs(5))
                .unwrap()
                .is_none()
        );
    }
}
