use resvg::{tiny_skia, usvg};
use std::sync::{Arc, OnceLock};

const MAX_SVG_INPUT: usize = 16 * 1024 * 1024;
const MAX_RENDER_SIDE: f32 = 4096.0;

pub(super) fn decode(input: &[u8]) -> Option<image::RgbaImage> {
    render(input, None)
}

pub(super) fn decode_at_size(input: &[u8], longest_side: u32) -> Option<image::RgbaImage> {
    let target = if longest_side == 0 {
        MAX_RENDER_SIDE
    } else {
        (longest_side as f32).min(MAX_RENDER_SIDE)
    };
    render(input, Some(target))
}

fn render(input: &[u8], target: Option<f32>) -> Option<image::RgbaImage> {
    if input.len() > MAX_SVG_INPUT {
        return None;
    }

    let xml_options = roxmltree::ParsingOptions {
        allow_dtd: true,
        nodes_limit: 100_000,
        ..Default::default()
    };
    let doc =
        roxmltree::Document::parse_with_options(std::str::from_utf8(input).ok()?, xml_options)
            .ok()?;
    let mut options = usvg::Options {
        max_depth: 256,
        image_href_resolver: usvg::ImageHrefResolver {
            // An image opened for viewing may only reference assets carried in
            // the document. In particular, never follow local or UNC paths.
            resolve_string: Box::new(|_, _| None),
            resolve_data: Box::new(|_, data, _| {
                use imagesize::ImageType;

                let kind = match imagesize::image_type(&data).ok()? {
                    ImageType::Jpeg => usvg::ImageKind::JPEG,
                    ImageType::Png => usvg::ImageKind::PNG,
                    ImageType::Gif => usvg::ImageKind::GIF,
                    ImageType::Webp => usvg::ImageKind::WEBP,
                    _ => return None,
                };
                let size = imagesize::blob_size(&data).ok()?;
                let width = u32::try_from(size.width).ok()?;
                let height = u32::try_from(size.height).ok()?;
                super::rgba_len(width, height)?;
                Some(kind(data))
            }),
        },
        ..usvg::Options::default()
    };
    if doc.descendants().any(|node| node.has_tag_name("text")) {
        static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
        options.fontdb = Arc::clone(FONTS.get_or_init(|| {
            let mut fonts = usvg::fontdb::Database::new();
            fonts.load_system_fonts();
            Arc::new(fonts)
        }));
    }
    let tree = usvg::Tree::from_xmltree(&doc, &options).ok()?;
    let size = tree.size();
    let longest = size.width().max(size.height());
    let target = target.unwrap_or(longest.min(MAX_RENDER_SIDE));
    let scale = target / longest;
    let width = (size.width() * scale).ceil().clamp(1.0, target.ceil()) as u32;
    let height = (size.height() * scale).ceil().clamp(1.0, target.ceil()) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(width, height)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    image::RgbaImage::from_raw(width, height, pixmap.take_demultiplied())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fmt::Write as _, io::Write as _};

    #[test]
    fn renders_svg_with_straight_alpha_and_svg2_href() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="24">
            <defs><rect id="patch" x="4" y="4" width="12" height="12" fill="#ff0000" opacity=".5"/></defs>
            <use href="#patch"/>
        </svg>"##;
        let image = decode(svg).unwrap();
        assert_eq!(image.dimensions(), (32, 24));
        assert_eq!(image.get_pixel(0, 0).0, [0, 0, 0, 0]);
        assert_eq!(image.get_pixel(8, 8).0, [255, 0, 0, 128]);
    }

    #[test]
    fn preserves_aspect_ratio_when_limiting_large_canvases() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="12000" height="6000">
            <rect width="100%" height="100%" fill="blue"/>
        </svg>"#;
        let image = decode(svg).unwrap();
        assert_eq!(image.dimensions(), (4096, 2048));
        assert_eq!(image.get_pixel(1000, 1000).0, [0, 0, 255, 255]);
    }

    #[test]
    fn renders_embedded_raster_and_ignores_external_raster() {
        let mut raster = tiny_skia::Pixmap::new(1, 1).unwrap();
        raster.fill(tiny_skia::Color::from_rgba8(0, 255, 0, 255));
        let png = raster.encode_png().unwrap();
        let mut data_url = String::from("data:image/png,");
        for byte in &png {
            write!(data_url, "%{byte:02X}").unwrap();
        }

        let path =
            std::env::temp_dir().join(format!("atomviewer-svg-test-{}.png", std::process::id()));
        let mut file = std::fs::File::create_new(&path).unwrap();
        file.write_all(&png).unwrap();
        drop(file);
        let external_path = path
            .to_str()
            .unwrap()
            .replace('&', "&amp;")
            .replace('"', "&quot;");
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="16">
                <image width="16" height="16" href="{data_url}"/>
                <image x="16" width="16" height="16" href="{external_path}"/>
            </svg>"#
        );
        let decoded = decode(svg.as_bytes());
        std::fs::remove_file(path).unwrap();
        let image = decoded.unwrap();
        assert_eq!(image.get_pixel(8, 8).0, [0, 255, 0, 255]);
        assert_eq!(image.get_pixel(24, 8).0, [0, 0, 0, 0]);
    }

    #[cfg(windows)]
    #[test]
    fn renders_text_with_a_system_font() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="32">
            <text x="2" y="24" font-family="Arial" font-size="24">SVG</text>
        </svg>"#;
        let image = decode(svg).unwrap();
        assert!(image.pixels().any(|pixel| pixel[3] > 200));
    }
}
