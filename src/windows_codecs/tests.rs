use super::*;
use anyhow::ensure;
use image::{ExtendedColorType, ImageEncoder};
use std::{hint::black_box, time::Instant};
use windows::{
    Win32::{
        Foundation::HGLOBAL,
        Graphics::Imaging::{GUID_ContainerFormatPng, WICBitmapEncoderNoCache},
        System::Com::{
            STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET, StructuredStorage::CreateStreamOnHGlobal,
        },
    },
    core::GUID,
};

fn encode_wic(image: &RgbaImage, format: &GUID) -> Result<Vec<u8>> {
    let _apartment = crate::jpeg_native::Apartment::new()?;
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
        let encoder = factory.CreateEncoder(format, ptr_null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let (mut frame, mut options) = (None, None);
        encoder.CreateNewFrame(&mut frame, &mut options)?;
        let frame = frame.context("WIC encoder returned no frame")?;
        frame.Initialize(options.as_ref())?;
        frame.SetSize(image.width(), image.height())?;
        let bitmap = factory.CreateBitmapFromMemory(
            image.width(),
            image.height(),
            &GUID_WICPixelFormat32bppRGBA,
            image.width() * 4,
            image.as_raw(),
        )?;
        frame.WriteSource(&bitmap, ptr_null())?;
        frame.Commit()?;
        encoder.Commit()?;
        let mut stat = STATSTG::default();
        stream.Stat(&mut stat, STATFLAG_NONAME)?;
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut output = vec![0_u8; usize::try_from(stat.cbSize)?];
        let mut count = 0;
        stream
            .Read(
                output.as_mut_ptr().cast(),
                u32::try_from(output.len())?,
                Some(&mut count),
            )
            .ok()?;
        ensure!(count as usize == output.len(), "WIC stream ended early");
        Ok(output)
    }
}

use std::ptr::null as ptr_null;

#[test]
fn decodes_extended_windows_format_using_wic() {
    let dir = tempfile::tempdir().unwrap();
    let source = RgbaImage::from_fn(19, 13, |x, y| {
        image::Rgba([(x * 11) as u8, (y * 17) as u8, 180, 255])
    });
    let path = dir.path().join("test.jxr");
    let encoded = encode_wic(&source, &GUID_ContainerFormatWmp).unwrap();
    std::fs::write(&path, encoded).unwrap();
    assert!(crate::files::is_image(&path));
    let (photo, _) =
        super::super::system_codecs::decode(&File::open(&path).unwrap(), &path, None).unwrap();
    assert_eq!((photo.width(), photo.height()), (19, 13));
    let pixel = photo.to_rgba8().get_pixel(7, 7).0;
    assert!(pixel[..3].iter().any(|channel| *channel != 0), "{pixel:?}");

    let policy = std::sync::RwLock::new(crate::privacy::PrivacySnapshot {
        canonical_locations: Default::default(),
        epoch: 0,
        folders: vec![],
        unlocked: false,
    });
    let thumb = crate::thumbnails::comparison_thumbnail(&path, 8, true, &policy).unwrap();
    let expected = photo.thumbnail(8, 8).into_rgba8();
    let expected = eframe::egui::ColorImage::from_rgba_unmultiplied(
        [expected.width() as usize, expected.height() as usize],
        expected.as_raw(),
    );
    assert_eq!(thumb, expected);
}

#[test]
fn wic_keeps_orientation_when_scaling_a_thumbnail() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("oriented.jpg");
    image::RgbImage::new(120, 80).save(&path).unwrap();
    let bytes = crate::metadata::jpeg_with_orientation(&std::fs::read(&path).unwrap(), 6).unwrap();
    std::fs::write(&path, bytes).unwrap();
    let (mut pixels, orientation) = decode_wic(&File::open(&path).unwrap(), Some(30)).unwrap();
    assert_eq!((pixels.width(), pixels.height()), (30, 20));
    assert_eq!(orientation, Orientation::Rotate90);
    pixels.apply_orientation(orientation);
    assert_eq!((pixels.width(), pixels.height()), (20, 30));
}

fn median_pair(mut native: impl FnMut(), mut system: impl FnMut()) -> (f64, f64) {
    native();
    system();
    let (mut native_ms, mut system_ms) = (Vec::new(), Vec::new());
    let run = |function: &mut dyn FnMut(), times: &mut Vec<f64>| {
        let start = Instant::now();
        function();
        times.push(start.elapsed().as_secs_f64() * 1000.0);
    };
    for pair in 0..15 {
        if pair % 2 == 0 {
            run(&mut native, &mut native_ms);
            run(&mut system, &mut system_ms);
        } else {
            run(&mut system, &mut system_ms);
            run(&mut native, &mut native_ms);
        }
    }
    native_ms.sort_by(f64::total_cmp);
    system_ms.sort_by(f64::total_cmp);
    (native_ms[7], system_ms[7])
}

#[test]
#[ignore = "run in release mode on a quiet Windows machine"]
fn benchmark_windows_codecs() {
    let dir = tempfile::tempdir().unwrap();
    let (width, height) = (3000, 2000);
    let image = RgbaImage::from_fn(width, height, |x, y| {
        image::Rgba([
            (y / 9 + x / 11) as u8,
            (x ^ y) as u8,
            (x * 3 / 7 + y / 11) as u8,
            255,
        ])
    });
    for format in ["jpg", "png"] {
        let path = dir.path().join(format!("sample.{format}"));
        DynamicImage::ImageRgba8(image.clone()).save(&path).unwrap();
        let (native, wic) = median_pair(
            || {
                black_box(image::open(&path).unwrap().into_rgba8());
            },
            || {
                black_box(
                    decode_wic(&File::open(&path).unwrap(), None)
                        .unwrap()
                        .0
                        .into_rgba8(),
                );
            },
        );
        println!("{format} decode RGBA {width}x{height}: built-in {native:.2} ms, WIC {wic:.2} ms");
    }
    let native_encode = || {
        let mut bytes = Vec::new();
        image::codecs::png::PngEncoder::new(&mut bytes)
            .write_image(image.as_raw(), width, height, ExtendedColorType::Rgba8)
            .unwrap();
        bytes
    };
    let wic_encode = || encode_wic(&image, &GUID_ContainerFormatPng).unwrap();
    let (native, wic) = median_pair(
        || {
            black_box(native_encode());
        },
        || {
            black_box(wic_encode());
        },
    );
    let (native_bytes, wic_bytes) = (native_encode(), wic_encode());
    for encoded in [&native_bytes, &wic_bytes] {
        assert_eq!(
            image::load_from_memory(encoded).unwrap().into_rgba8(),
            image
        );
    }
    println!(
        "png encode {width}x{height}: built-in {native:.2} ms ({} B), WIC {wic:.2} ms ({} B)",
        native_bytes.len(),
        wic_bytes.len()
    );
}
