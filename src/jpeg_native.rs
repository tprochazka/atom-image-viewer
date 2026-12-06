use anyhow::{Context, Result, bail, ensure};
use image::{DynamicImage, RgbaImage};
use std::{os::windows::ffi::OsStrExt, path::Path};
use windows::{
    Win32::{
        Foundation::{GENERIC_READ, RPC_E_CHANGED_MODE},
        Graphics::Imaging::{
            CLSID_WICImagingFactory, GUID_WICPixelFormat24bppBGR, GUID_WICPixelFormat24bppRGB,
            GUID_WICPixelFormat32bppBGRA, GUID_WICPixelFormat32bppRGBA, IWICBitmapSourceTransform,
            IWICImagingFactory, WICBitmapTransformRotate0, WICDecodeMetadataCacheOnDemand,
        },
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        },
    },
    core::{Interface, PCWSTR},
};

pub(crate) struct Apartment(bool);
impl Apartment {
    pub(crate) fn new() -> Result<Self> {
        let result = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if result == RPC_E_CHANGED_MODE {
            // COM is already usable. Do not uninitialize the caller's apartment.
            return Ok(Self(false));
        }
        result.ok()?;
        Ok(Self(true))
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() }
        }
    }
}

/// Decode using JPEG native scaling. The caller verifies file identity and applies EXIF orientation.
pub(crate) fn decode(path: &Path, expected: (u32, u32)) -> Result<DynamicImage> {
    let _apartment = Apartment::new()?;
    let name: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let decoder = factory.CreateDecoderFromFilename(
            PCWSTR(name.as_ptr()),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = decoder.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        ensure!(
            (w, h) == expected && w > 0 && h > 0 && w <= 32768 && h <= 32768,
            "JPEG dimensions changed or invalid"
        );
        let source: IWICBitmapSourceTransform = frame.cast()?;
        let divisor = w.max(h).div_ceil(4096).next_power_of_two().min(8);
        let (mut width, mut height) = (w.div_ceil(divisor), h.div_ceil(divisor));
        source.GetClosestSize(&mut width, &mut height)?;
        ensure!(
            width > 0 && height > 0 && width <= 32768 && height <= 32768,
            "invalid preview dimensions"
        );
        let mut format = GUID_WICPixelFormat32bppRGBA;
        source.GetClosestPixelFormat(&mut format)?;
        let (bpp, bgr, alpha) = if format == GUID_WICPixelFormat32bppRGBA {
            (4u32, false, true)
        } else if format == GUID_WICPixelFormat32bppBGRA {
            (4, true, true)
        } else if format == GUID_WICPixelFormat24bppRGB {
            (3, false, false)
        } else if format == GUID_WICPixelFormat24bppBGR {
            (3, true, false)
        } else {
            bail!("unsupported JPEG pixel format")
        };
        let stride = width.checked_mul(bpp).context("stride overflow")?;
        let len = (stride as usize)
            .checked_mul(height as usize)
            .context("buffer overflow")?;
        ensure!(len <= 384 * 1024 * 1024, "preview too large");
        let mut raw = vec![0u8; len];
        source.CopyPixels(
            std::ptr::null(),
            width,
            height,
            &format,
            WICBitmapTransformRotate0,
            stride,
            &mut raw,
        )?;
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for p in raw.chunks_exact(bpp as usize) {
            rgba.extend_from_slice(&[
                if bgr { p[2] } else { p[0] },
                p[1],
                if bgr { p[0] } else { p[2] },
                if alpha { p[3] } else { 255 },
            ]);
        }
        let image = RgbaImage::from_raw(width, height, rgba).context("invalid pixel buffer")?;
        let mut result = DynamicImage::ImageRgba8(image);
        if width > 4096 || height > 4096 {
            result = result.resize(4096, 4096, image::imageops::FilterType::Triangle);
        }
        Ok(result)
    }
}
