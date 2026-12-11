//! Windows fallback for formats outside the built-in decoder set.
use crate::{
    image_formats::{SystemFormat, normalized_extension},
    system_codecs::{rgba_len, thumbnail_dimensions},
};
use anyhow::{Context, Result};
use image::{DynamicImage, RgbaImage, metadata::Orientation};
use std::{
    fs::File,
    io::{Seek, SeekFrom},
    os::windows::io::AsRawHandle,
};
use windows::{
    Win32::{
        Graphics::Imaging::{
            CLSID_WICImagingFactory, GUID_ContainerFormatWmp, GUID_WICPixelFormat32bppRGBA,
            IWICBitmapCodecInfo, IWICBitmapSource, IWICImagingFactory, IWICPalette,
            WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
            WICComponentEnumerateDefault, WICDecodeMetadataCacheOnDemand, WICDecoder, WICEncoder,
        },
        System::Com::{
            CLSCTX_INPROC_SERVER, CoCreateInstance,
            StructuredStorage::{PROPVARIANT, PropVariantClear, PropVariantToUInt16},
        },
    },
    core::Interface,
};

pub(crate) fn formats() -> Result<Vec<SystemFormat>> {
    let _apartment = crate::jpeg_native::Apartment::new()?;
    let mut decoders = Vec::new();
    let mut encoders = std::collections::HashMap::<_, Vec<String>>::new();
    let text = |buffer: &[u16]| {
        String::from_utf16_lossy(buffer.split(|unit| *unit == 0).next().unwrap_or_default())
    };
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        for kind in [WICDecoder, WICEncoder] {
            let entries = factory
                .CreateComponentEnumerator(kind.0 as u32, WICComponentEnumerateDefault.0 as u32)?;
            loop {
                let mut next = [None];
                let mut fetched = 0;
                entries.Next(&mut next, Some(&mut fetched)).ok()?;
                let Some(component) = next[0].take() else {
                    break;
                };
                let Ok(info) = component.cast::<IWICBitmapCodecInfo>() else {
                    continue;
                };
                let Ok(container) = info.GetContainerFormat() else {
                    continue;
                };
                let mut extensions = [0; 4096];
                let mut used = 0;
                if info.GetFileExtensions(&mut extensions, &mut used).is_err() {
                    continue;
                }
                let extensions: Vec<_> = text(&extensions)
                    .split(',')
                    .filter_map(normalized_extension)
                    .collect();
                if kind == WICEncoder {
                    encoders.entry(container).or_default().extend(extensions);
                } else {
                    let mut name = [0; 1024];
                    let _ = info.GetFriendlyName(&mut name, &mut used);
                    let name = text(&name);
                    let name = name.strip_suffix(" Decoder").unwrap_or(&name);
                    let name = name.strip_prefix("Microsoft ").unwrap_or(name);
                    decoders.push((container, name.to_owned(), extensions));
                }
            }
        }
    }
    Ok(decoders
        .into_iter()
        .map(|(container, name, extensions)| SystemFormat {
            name: if name.is_empty() {
                extensions.first().cloned().unwrap_or_default()
            } else {
                name
            },
            extensions,
            writable: encoders.get(&container).cloned().unwrap_or_default(),
        })
        .collect())
}

pub(crate) fn decode_wic(
    mut file: &File,
    longest_side: Option<u32>,
) -> Result<(DynamicImage, Orientation)> {
    let _apartment = crate::jpeg_native::Apartment::new()?;
    file.seek(SeekFrom::Start(0))?;
    // Drop WIC's frame and stream before reusing the authorized file handle.
    let (image, orientation) = unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let decoder = factory.CreateDecoderFromFileHandle(
            file.as_raw_handle() as usize,
            std::ptr::null(),
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = decoder.GetFrame(0)?;
        let (mut width, mut height) = (0, 0);
        frame.GetSize(&mut width, &mut height)?;
        rgba_len(width, height).context("invalid image dimensions")?;
        let orientation = frame.GetMetadataQueryReader().ok().and_then(|reader| {
            [
                windows::core::w!("/ifd/{ushort=274}"),
                windows::core::w!("/app1/ifd/{ushort=274}"),
            ]
            .into_iter()
            .find_map(|query| {
                let mut value = PROPVARIANT::default();
                let result = reader
                    .GetMetadataByName(query, &mut value)
                    .and_then(|()| PropVariantToUInt16(&value));
                let _ = PropVariantClear(&mut value);
                result
                    .ok()
                    .and_then(|value| u8::try_from(value).ok())
                    .and_then(Orientation::from_exif)
            })
        });
        let mut size = thumbnail_dimensions(width, height, longest_side);
        if size != (width, height)
            && decoder
                .GetContainerFormat()
                .is_ok_and(|format| format == GUID_ContainerFormatWmp)
        {
            // The WIC scaler can clip floating-point JPEG XR highlights before
            // conversion to RGBA8. Decode like the detail view and let the
            // thumbnail worker resize the result after orientation is applied.
            size = (width, height);
        }
        let source: IWICBitmapSource = if size == (width, height) {
            frame.into()
        } else {
            let scaler = factory.CreateBitmapScaler()?;
            scaler.Initialize(&frame, size.0, size.1, WICBitmapInterpolationModeFant)?;
            scaler.into()
        };
        let (width, height) = size;
        let len = rgba_len(width, height).context("invalid scaled dimensions")?;
        let converter = factory.CreateFormatConverter()?;
        converter.Initialize(
            &source,
            &GUID_WICPixelFormat32bppRGBA,
            WICBitmapDitherTypeNone,
            None::<&IWICPalette>,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let mut pixels = vec![0; len];
        converter.CopyPixels(std::ptr::null(), width * 4, &mut pixels)?;
        let image = DynamicImage::ImageRgba8(
            RgbaImage::from_raw(width, height, pixels).context("invalid WIC pixel buffer")?,
        );
        (image, orientation)
    };
    let orientation = orientation
        .or_else(|| {
            use std::io::BufReader;
            file.seek(SeekFrom::Start(0)).ok()?;
            let exif = exif::Reader::new()
                .read_from_container(&mut BufReader::new(file))
                .ok()?;
            let value = exif
                .get_field(exif::Tag::Orientation, exif::In::PRIMARY)?
                .value
                .get_uint(0)?;
            Orientation::from_exif(u8::try_from(value).ok()?)
        })
        .unwrap_or(Orientation::NoTransforms);
    Ok((image, orientation))
}

#[cfg(test)]
mod tests;
