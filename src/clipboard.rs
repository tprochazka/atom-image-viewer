use anyhow::Result;
#[cfg(any(windows, target_os = "linux", target_os = "macos", test))]
use anyhow::{Context, ensure};
use eframe::egui::ColorImage;
#[cfg(any(windows, target_os = "macos", test))]
use image::ImageEncoder;
use std::path::Path;

#[cfg(any(windows, target_os = "linux", target_os = "macos", test))]
const MAX_DIMENSION: usize = 8192;

// Both PNG and DIBV5 use straight alpha, whereas Color32 stores premultiplied RGB.
#[cfg(any(windows, target_os = "linux", target_os = "macos", test))]
fn pixels(image: &ColorImage) -> Result<Vec<u8>> {
    let [width, height] = image.size;
    ensure!(
        width > 0 && height > 0 && width <= MAX_DIMENSION && height <= MAX_DIMENSION,
        "Unsupported image dimensions"
    );
    let count = width
        .checked_mul(height)
        .context("Image dimensions overflow")?;
    ensure!(
        image.pixels.len() == count,
        "Image pixel count does not match dimensions"
    );
    let capacity = count.checked_mul(4).context("Image buffer overflow")?;
    let mut rgba = Vec::with_capacity(capacity);
    for pixel in &image.pixels {
        rgba.extend_from_slice(&pixel.to_srgba_unmultiplied());
    }
    Ok(rgba)
}

#[cfg(any(windows, target_os = "macos", test))]
fn png(image: &ColorImage, rgba: &[u8]) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    image::codecs::png::PngEncoder::new(&mut output)
        .write_image(
            rgba,
            image.size[0] as u32,
            image.size[1] as u32,
            image::ExtendedColorType::Rgba8,
        )
        .context("Could not encode clipboard PNG")?;
    Ok(output)
}

#[cfg(any(windows, test))]
fn dibv5(image: &ColorImage, rgba: &[u8]) -> Result<Vec<u8>> {
    let size = 124usize
        .checked_add(rgba.len())
        .context("Bitmap buffer overflow")?;
    let mut out = vec![0u8; size];
    fn put(out: &mut [u8], offset: usize, value: u32) {
        out[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    put(&mut out, 0, 124);
    put(&mut out, 4, image.size[0] as u32);
    put(&mut out, 8, (-(image.size[1] as i32)) as u32); // top-down
    out[12..14].copy_from_slice(&1u16.to_le_bytes());
    out[14..16].copy_from_slice(&32u16.to_le_bytes());
    put(&mut out, 16, 3); // BI_BITFIELDS
    put(
        &mut out,
        20,
        u32::try_from(rgba.len()).context("Bitmap too large")?,
    );
    put(&mut out, 40, 0x00ff0000);
    put(&mut out, 44, 0x0000ff00);
    put(&mut out, 48, 0x000000ff);
    put(&mut out, 52, 0xff000000);
    put(&mut out, 56, 0x73524742); // LCS_sRGB
    put(&mut out, 108, 4); // LCS_GM_IMAGES
    for (dst, src) in out[124..]
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(rgba.as_chunks::<4>().0)
    {
        dst.copy_from_slice(&[src[2], src[1], src[0], src[3]]);
    }
    Ok(out)
}

// Input is a canonical Windows path, but verbatim prefixes are not accepted by all consumers.
#[cfg(any(windows, test))]
fn dropfiles(path: &[u16]) -> Result<Vec<u8>> {
    ensure!(
        !path.is_empty() && !path.contains(&0),
        "Invalid clipboard file path"
    );
    let verbatim: Vec<u16> = r"\\?\".encode_utf16().collect();
    let unc: Vec<u16> = r"\\?\UNC\".encode_utf16().collect();
    let normalized = if path.starts_with(&unc) {
        let mut p: Vec<u16> = r"\\".encode_utf16().collect();
        p.extend_from_slice(&path[unc.len()..]);
        p
    } else if path.starts_with(&verbatim) {
        path[verbatim.len()..].to_vec()
    } else {
        path.to_vec()
    };
    ensure!(!normalized.is_empty(), "Invalid clipboard file path");
    let mut out = vec![0u8; 20]; // DROPFILES, pFiles=20, fWide=TRUE
    out[0..4].copy_from_slice(&20u32.to_le_bytes());
    out[16..20].copy_from_slice(&1u32.to_le_bytes());
    for word in normalized.into_iter().chain([0, 0]) {
        out.extend_from_slice(&word.to_le_bytes());
    }
    Ok(out)
}

#[cfg(windows)]
pub fn copy_image(
    image: &ColorImage,
    source: &Path,
    hwnd: isize,
    policy: &std::sync::RwLock<crate::privacy::PrivacySnapshot>,
    include_original_file: bool,
) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    ensure!(hwnd != 0, "Clipboard requires a window handle");
    ensure!(
        crate::privacy::allows_worker(policy, source),
        "Image is protected"
    );
    let rgba = pixels(image)?;
    let bitmap = dibv5(image, &rgba)?;
    let png_data = png(image, &rgba)?;
    let file = dropfiles(&source.as_os_str().encode_wide().collect::<Vec<_>>())?;
    win::publish(
        hwnd,
        &bitmap,
        &png_data,
        include_original_file.then_some(file.as_slice()),
        source,
        policy,
    )
}

pub(crate) const fn available() -> bool {
    cfg!(any(windows, target_os = "linux", target_os = "macos"))
}

#[cfg(target_os = "linux")]
static CLIPBOARD: std::sync::Mutex<Option<arboard::Clipboard>> = std::sync::Mutex::new(None);

pub fn finish() {
    #[cfg(target_os = "linux")]
    if let Ok(mut clipboard) = CLIPBOARD.lock() {
        // X11 owns the image through this handle. Dropping it at normal exit lets
        // a running clipboard manager take ownership before the process exits.
        clipboard.take();
    }
}

#[cfg(target_os = "linux")]
pub fn copy_image(
    image: &ColorImage,
    source: &Path,
    _hwnd: isize,
    policy: &std::sync::RwLock<crate::privacy::PrivacySnapshot>,
    _include_original_file: bool,
) -> Result<()> {
    ensure!(
        crate::privacy::allows_worker(policy, source),
        "Image is protected"
    );
    let rgba = pixels(image)?;
    let mut slot = CLIPBOARD
        .lock()
        .map_err(|_| anyhow::anyhow!("Clipboard is busy"))?;
    if slot.is_none() {
        *slot = Some(arboard::Clipboard::new().context("Could not open clipboard")?);
    }
    let _guard = crate::privacy::commit_guard(policy, &[source])?;
    slot.as_mut()
        .expect("Clipboard initialized")
        .set_image(arboard::ImageData {
            width: image.size[0],
            height: image.size[1],
            bytes: rgba.into(),
        })?;
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn copy_image(
    image: &ColorImage,
    source: &Path,
    _hwnd: isize,
    policy: &std::sync::RwLock<crate::privacy::PrivacySnapshot>,
    include_original_file: bool,
) -> Result<()> {
    use objc2::rc::autoreleasepool;
    use objc2::runtime::ProtocolObject;
    use objc2_app_kit::{
        NSPasteboard, NSPasteboardItem, NSPasteboardTypeFileURL, NSPasteboardTypePNG,
    };
    use objc2_foundation::{NSArray, NSData, NSURL};

    ensure!(
        crate::privacy::allows_worker(policy, source),
        "Image is protected"
    );
    let rgba = pixels(image)?;
    let data = png(image, &rgba)?;
    autoreleasepool(|_| {
        let item = NSPasteboardItem::new();
        // SAFETY: These are AppKit's immutable, process-lifetime pasteboard type constants.
        let (png_type, file_type) = unsafe { (NSPasteboardTypePNG, NSPasteboardTypeFileURL) };
        ensure!(
            item.setData_forType(&NSData::from_vec(data), png_type),
            "Could not prepare clipboard PNG"
        );
        if include_original_file {
            let url = NSURL::from_file_path(source)
                .and_then(|url| url.absoluteString())
                .context("Invalid clipboard file URL")?;
            ensure!(
                item.setString_forType(&url, file_type),
                "Could not prepare clipboard file URL"
            );
        }
        let items = NSArray::from_slice(&[ProtocolObject::from_ref(&*item)]);
        let board = NSPasteboard::generalPasteboard();
        let _guard = crate::privacy::commit_guard(policy, &[source])?;
        board.clearContents();
        ensure!(board.writeObjects(&items), "Could not write clipboard");
        Ok(())
    })
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub fn copy_image(
    _image: &ColorImage,
    _source: &Path,
    _hwnd: isize,
    _policy: &std::sync::RwLock<crate::privacy::PrivacySnapshot>,
    _include_original_file: bool,
) -> Result<()> {
    anyhow::bail!("The system clipboard is unavailable")
}

#[cfg(windows)]
mod win {
    use anyhow::{Result, bail, ensure};
    use std::{ffi::c_void, ptr, thread, time::Duration};
    type Handle = *mut c_void;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn OpenClipboard(hwnd: Handle) -> i32;
        fn CloseClipboard() -> i32;
        fn EmptyClipboard() -> i32;
        fn SetClipboardData(format: u32, data: Handle) -> Handle;
        fn RegisterClipboardFormatW(name: *const u16) -> u32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalAlloc(flags: u32, bytes: usize) -> Handle;
        fn GlobalLock(memory: Handle) -> Handle;
        fn GlobalUnlock(memory: Handle) -> i32;
        fn GlobalFree(memory: Handle) -> Handle;
    }
    struct Memory(Handle);
    impl Memory {
        fn new(bytes: &[u8]) -> Result<Self> {
            unsafe {
                let memory = Self(GlobalAlloc(0x0002, bytes.len())); // GMEM_MOVEABLE
                ensure!(!memory.0.is_null(), "Could not allocate clipboard memory");
                let target = GlobalLock(memory.0);
                ensure!(!target.is_null(), "Could not lock clipboard memory");
                ptr::copy_nonoverlapping(bytes.as_ptr(), target.cast::<u8>(), bytes.len());
                GlobalUnlock(memory.0);
                Ok(memory)
            }
        }
        fn set(mut self, format: u32) -> Result<()> {
            unsafe {
                ensure!(
                    !SetClipboardData(format, self.0).is_null(),
                    "Could not publish clipboard format {format}"
                );
                self.0 = ptr::null_mut(); // ownership transferred to the system
            }
            Ok(())
        }
    }
    impl Drop for Memory {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    GlobalFree(self.0);
                }
            }
        }
    }
    struct Clipboard;
    impl Drop for Clipboard {
        fn drop(&mut self) {
            unsafe {
                CloseClipboard();
            }
        }
    }
    pub fn publish(
        hwnd: isize,
        bitmap: &[u8],
        png: &[u8],
        file: Option<&[u8]>,
        source: &std::path::Path,
        policy: &std::sync::RwLock<crate::privacy::PrivacySnapshot>,
    ) -> Result<()> {
        let bitmap = Memory::new(bitmap)?;
        let png = Memory::new(png)?;
        let file = file.map(Memory::new).transpose()?;
        let png_name: Vec<u16> = "PNG\0".encode_utf16().collect();
        let png_format = unsafe { RegisterClipboardFormatW(png_name.as_ptr()) };
        ensure!(png_format != 0, "Could not register PNG clipboard format");
        let mut opened = false;
        for attempt in 0..5 {
            if unsafe { OpenClipboard(hwnd as Handle) } != 0 {
                opened = true;
                break;
            }
            if attempt < 4 {
                thread::sleep(Duration::from_millis(20));
            }
        }
        if !opened {
            bail!("Clipboard is busy");
        }
        let _clipboard = Clipboard;
        let _policy_guard = crate::privacy::commit_guard(policy, &[source])?;
        ensure!(
            unsafe { EmptyClipboard() } != 0,
            "Could not empty clipboard"
        );
        bitmap.set(17)?; // CF_DIBV5
        png.set(png_format)?;
        if let Some(file) = file {
            file.set(15)?;
        } // CF_HDROP only for unedited originals.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Color32;
    #[test]
    fn bitmap_and_png_preserve_straight_color_and_alpha() {
        let image = ColorImage::new(
            [2, 1],
            vec![
                Color32::from_rgb(1, 2, 3),
                Color32::from_rgba_unmultiplied(200, 100, 50, 128),
            ],
        );
        let rgba = pixels(&image).unwrap();
        let bitmap = dibv5(&image, &rgba).unwrap();
        assert_eq!(&bitmap[..4], &124u32.to_le_bytes());
        assert_eq!(&bitmap[4..8], &2u32.to_le_bytes());
        assert_eq!(&bitmap[8..12], &(-1i32).to_le_bytes());
        assert_eq!(&bitmap[40..44], &0x00ff0000u32.to_le_bytes());
        assert_eq!(&bitmap[52..56], &0xff000000u32.to_le_bytes());
        assert_eq!(&bitmap[56..60], &0x73524742u32.to_le_bytes());
        assert_eq!(&bitmap[124..128], &[3, 2, 1, 255]);
        assert_eq!(&bitmap[128..132], &[rgba[6], rgba[5], rgba[4], 128]);
        let decoded = image::load_from_memory(&png(&image, &rgba).unwrap())
            .unwrap()
            .to_rgba8();
        assert_eq!(decoded.as_raw(), &rgba);
    }
    #[test]
    fn dropfiles_paths_are_wide_and_double_terminated() {
        for (input, expected) in [
            (r"\\?\C:\žluťoučký.png", r"C:\žluťoučký.png"),
            (r"\\?\UNC\server\share\фото.png", r"\\server\share\фото.png"),
        ] {
            let bytes = dropfiles(&input.encode_utf16().collect::<Vec<_>>()).unwrap();
            assert_eq!(&bytes[0..4], &20u32.to_le_bytes());
            assert_eq!(&bytes[16..20], &1u32.to_le_bytes());
            let words: Vec<u16> = bytes[20..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect();
            assert_eq!(
                words,
                expected.encode_utf16().chain([0, 0]).collect::<Vec<_>>()
            );
        }
        assert!(dropfiles(&[65, 0, 66]).is_err());
    }
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires an isolated X11 or Wayland clipboard session"]
    fn clipboard_image_survives_the_copy_worker_and_is_readable_externally() {
        const CHILD: &str = "ATOMIMAGEVIEWER_CLIPBOARD_TEST_CHILD";
        let image = ColorImage::new(
            [2, 1],
            vec![
                eframe::egui::Color32::from_rgb(25, 50, 75),
                eframe::egui::Color32::from_rgba_unmultiplied(32, 96, 128, 128),
            ],
        );
        let expected = pixels(&image).unwrap();
        if std::env::var_os(CHILD).is_some() {
            let actual = arboard::Clipboard::new().unwrap().get_image().unwrap();
            assert_eq!((actual.width, actual.height), (2, 1));
            assert_eq!(actual.bytes.as_ref(), expected);
            return;
        }
        let source = tempfile::NamedTempFile::new().unwrap();
        let path = source.path().canonicalize().unwrap();
        let policy = crate::privacy::snapshot(&Default::default(), false);
        std::thread::spawn(move || {
            copy_image(&image, &path, 0, &std::sync::RwLock::new(policy), false).unwrap();
        })
        .join()
        .unwrap();
        let reader = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "clipboard::tests::clipboard_image_survives_the_copy_worker_and_is_readable_externally",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        finish();
        assert!(reader.status.success(), "{reader:?}");
    }

    #[test]
    fn rejects_invalid_dimensions_and_pixel_counts() {
        let mut image = ColorImage::new([1, 1], vec![Color32::WHITE]);
        image.size = [0, 1];
        assert!(pixels(&image).is_err());
        image.size = [8193, 1];
        assert!(pixels(&image).is_err());
        image.size = [2, 1];
        assert!(pixels(&image).is_err());
    }
}
