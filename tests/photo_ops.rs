use atom_image_viewer::{files, metadata};
use image::{GenericImageView, ImageBuffer, Rgb, codecs::jpeg::JpegEncoder};
use std::{fs, io::Cursor};

fn rotate_jpeg(path: &std::path::Path, clockwise: bool) -> anyhow::Result<()> {
    let policy = std::sync::RwLock::new(atom_image_viewer::privacy::PrivacySnapshot {
        canonical_locations: Default::default(),
        epoch: 0,
        folders: vec![],
        unlocked: false,
    });
    metadata::rotate_jpeg(path, clockwise, path, &policy)
}

#[test]
fn incomplete_jpeg_is_rejected_without_replacing_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("broken.jpg");
    for bytes in [
        vec![0xff, 0xd8],
        vec![0xff, 0xd8, 0xff, 0xd9],
        jpeg()[..30].to_vec(),
    ] {
        fs::write(&path, &bytes).unwrap();
        assert!(rotate_jpeg(&path, true).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}

fn jpeg() -> Vec<u8> {
    let image = ImageBuffer::from_fn(13, 7, |x, y| {
        Rgb([(x * 15) as u8, (y * 25) as u8, ((x + y) * 9) as u8])
    });
    let mut out = Cursor::new(Vec::new());
    JpegEncoder::new_with_quality(&mut out, 90)
        .encode_image(&image)
        .unwrap();
    out.into_inner()
}

fn scan(bytes: &[u8]) -> &[u8] {
    let mut p = 2;
    loop {
        assert_eq!(bytes[p], 0xff);
        let marker = bytes[p + 1];
        if marker == 0xda {
            return &bytes[p..];
        }
        let len = u16::from_be_bytes([bytes[p + 2], bytes[p + 3]]) as usize;
        p += 2 + len;
    }
}

fn u16_bytes(n: u16, le: bool) -> [u8; 2] {
    if le { n.to_le_bytes() } else { n.to_be_bytes() }
}
fn u32_bytes(n: u32, le: bool) -> [u8; 4] {
    if le { n.to_le_bytes() } else { n.to_be_bytes() }
}

// A private ASCII field points outside IFD0; edits must preserve that offset and data.
fn with_exif(image: &[u8], le: bool, orientation: Option<u16>) -> Vec<u8> {
    let mut t = if le { b"II".to_vec() } else { b"MM".to_vec() };
    t.extend(u16_bytes(42, le));
    t.extend(u32_bytes(8, le));
    let n = if orientation.is_some() { 2 } else { 1 };
    t.extend(u16_bytes(n, le));
    t.extend(u16_bytes(0xc001, le));
    t.extend(u16_bytes(2, le));
    t.extend(u32_bytes(6, le));
    let data_offset = 8 + 2 + n as u32 * 12 + 4;
    t.extend(u32_bytes(data_offset, le));
    if let Some(value) = orientation {
        t.extend(u16_bytes(0x112, le));
        t.extend(u16_bytes(3, le));
        t.extend(u32_bytes(1, le));
        t.extend(u16_bytes(value, le));
        t.extend([0, 0]);
    }
    t.extend(u32_bytes(0, le));
    t.extend(b"hello\0");
    let mut out = image[..2].to_vec();
    out.extend([0xff, 0xe1]);
    out.extend(((t.len() + 8) as u16).to_be_bytes());
    out.extend(b"Exif\0\0");
    out.extend(t);
    out.extend(&image[2..]);
    out
}

#[test]
fn four_rotations_preserve_image_data_and_restore_all_orientations() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.jpg");
    let raw = jpeg();
    for initial in 1..=8 {
        let bytes = metadata::jpeg_with_orientation(&raw, initial).unwrap();
        fs::write(&path, &bytes).unwrap();
        let expected_scan = scan(&bytes).to_vec();
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        let clockwise = [0, 6, 7, 8, 5, 2, 3, 4, 1];
        let mut expected = initial as u32;
        for _ in 0..4 {
            rotate_jpeg(&path, true).unwrap();
            expected = clockwise[expected as usize];
            let actual = fs::read(&path).unwrap();
            assert_eq!(metadata::read(&path).orientation, expected);
            assert_eq!(scan(&actual), expected_scan);
            assert_eq!(
                image::load_from_memory(&actual).unwrap().dimensions(),
                (13, 7)
            );
            assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
        }
        assert_eq!(expected, initial as u32);
        rotate_jpeg(&path, false).unwrap();
        rotate_jpeg(&path, true).unwrap();
        assert_eq!(metadata::read(&path).orientation, initial as u32);
    }
}

#[test]
fn tiff_byte_orders_preserve_private_field_when_updating_or_adding_orientation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("exif.jpg");
    for le in [true, false] {
        for old in [None, Some(3)] {
            let source = with_exif(&jpeg(), le, old);
            let result = metadata::jpeg_with_orientation(&source, 6).unwrap();
            fs::write(&path, &result).unwrap();
            assert_eq!(metadata::read(&path).orientation, 6);
            assert_eq!(scan(&source), scan(&result));
            let exif = exif::Reader::new()
                .read_from_container(&mut Cursor::new(&result))
                .unwrap();
            let field = exif
                .get_field(exif::Tag(exif::Context::Tiff, 0xc001), exif::In::PRIMARY)
                .unwrap();
            assert!(matches!(&field.value, exif::Value::Ascii(v) if v == &vec![b"hello".to_vec()]));
        }
    }
}

#[test]
fn rotation_normalizes_inline_slong_orientation_without_reencoding_the_jpeg() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("legacy-orientation.jpg");
    // JPEG APP1 header, TIFF header, IFD0 count and the preceding private entry.
    let orientation = 12 + 8 + 2 + 12;
    for little_endian in [true, false] {
        let mut bytes = with_exif(&jpeg(), little_endian, Some(1));
        bytes[orientation + 2..orientation + 4].copy_from_slice(&u16_bytes(9, little_endian));
        bytes[orientation + 8..orientation + 12].copy_from_slice(&u32_bytes(1, little_endian));
        fs::write(&path, &bytes).unwrap();

        rotate_jpeg(&path, true).unwrap();

        let actual = fs::read(&path).unwrap();
        assert_eq!(metadata::read(&path).orientation, 6);
        assert_eq!(scan(&actual), scan(&bytes));
        assert_eq!(
            &actual[orientation + 2..orientation + 4],
            &u16_bytes(3, little_endian)
        );
        assert_eq!(&actual[..orientation + 2], &bytes[..orientation + 2]);
        assert_eq!(&actual[orientation + 12..], &bytes[orientation + 12..]);
    }
}

#[test]
fn malformed_inputs_fail_without_changing_original() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("broken.jpg");
    let malformed = [vec![1, 2, 3], vec![0xff, 0xd8, 0xff, 0xe1, 0, 20, 1], {
        let mut data = jpeg();
        data.splice(
            2..2,
            [
                0xff, 0xe1, 0, 16, b'E', b'x', b'i', b'f', 0, 0, b'X', b'X', 0, 0, 0, 0, 0, 0,
            ],
        );
        data
    }];
    for bytes in malformed {
        fs::write(&path, &bytes).unwrap();
        assert!(rotate_jpeg(&path, true).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}

#[test]
fn rename_rejects_invalid_names_and_collisions() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.jpg");
    fs::write(&source, b"original").unwrap();
    for name in [
        "",
        " ",
        " photo.jpg",
        "photo.jpg ",
        "../photo.jpg",
        "a\\b.jpg",
        "CON.jpg",
        "lpt1.png",
        "bad?.jpg",
        "file.txt",
        "file.jpg.",
    ] {
        assert!(files::rename_photo(&source, name).is_err(), "{name:?}");
        assert_eq!(fs::read(&source).unwrap(), b"original");
    }
    fs::write(dir.path().join("taken.jpg"), b"other").unwrap();
    assert!(files::rename_photo(&source, "taken.jpg").is_err());
    assert_eq!(fs::read(dir.path().join("taken.jpg")).unwrap(), b"other");
    let renamed = files::rename_photo(&source, "new.jpg").unwrap();
    assert_eq!(fs::read(renamed).unwrap(), b"original");
}

#[test]
fn move_preserves_bytes_and_modified_time_and_refuses_collision() {
    let dir = tempfile::tempdir().unwrap();
    let from = dir.path().join("from");
    let to = dir.path().join("to");
    fs::create_dir(&from).unwrap();
    fs::create_dir(&to).unwrap();
    let source = from.join("photo.jpg");
    let dest = to.join("photo.jpg");
    let bytes = jpeg();
    fs::write(&source, &bytes).unwrap();
    fs::write(&dest, b"existing").unwrap();
    assert!(files::move_photo(&source, &to).is_err());
    assert_eq!(fs::read(&source).unwrap(), bytes);
    assert_eq!(fs::read(&dest).unwrap(), b"existing");
    fs::remove_file(&dest).unwrap();
    let modified = fs::metadata(&source).unwrap().modified().unwrap();
    assert_eq!(files::move_photo(&source, &to).unwrap(), dest);
    assert!(!source.exists());
    assert_eq!(fs::read(&dest).unwrap(), bytes);
    assert_eq!(fs::metadata(&dest).unwrap().modified().unwrap(), modified);
}
