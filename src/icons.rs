//! Embedded window and gallery icons packaged from generated gradient artwork.
use eframe::egui;
use std::sync::OnceLock;

fn decoded(bytes: &[u8]) -> egui::ColorImage {
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .expect("embedded icon PNG is valid")
        .into_rgba8();
    egui::ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    )
}

pub fn app_icon() -> egui::IconData {
    static ICON: OnceLock<egui::IconData> = OnceLock::new();
    ICON.get_or_init(|| {
        let image = image::load_from_memory_with_format(
            include_bytes!("../assets/icons/app-64.png"),
            image::ImageFormat::Png,
        )
        .expect("embedded application icon PNG is valid")
        .into_rgba8();
        egui::IconData {
            width: image.width(),
            height: image.height(),
            rgba: image.into_raw(),
        }
    })
    .clone()
}

pub fn file_placeholder() -> egui::ColorImage {
    static ICON: OnceLock<egui::ColorImage> = OnceLock::new();
    ICON.get_or_init(|| decoded(include_bytes!("../assets/icons/file-64.png")))
        .clone()
}

#[cfg(test)]
mod tests {
    #[test]
    fn embedded_png_icons_are_valid() {
        let app = super::app_icon();
        assert_eq!(
            (app.width, app.height, app.rgba.len()),
            (64, 64, 64 * 64 * 4)
        );
        let file = super::file_placeholder();
        assert_eq!(file.size, [64, 64]);
    }
}
