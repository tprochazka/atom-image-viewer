//! Optional crop guides from strong, coherent horizontal/vertical content edges.
//! Runs only on the crop worker; no decoding, disk cache or automatic crop decision.
use eframe::egui::ColorImage;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
pub struct Hints {
    pub vertical: Vec<f32>,
    pub horizontal: Vec<f32>,
}

pub fn detect(image: &ColorImage, cancel: &AtomicBool) -> Hints {
    let [width, height] = image.size;
    if width < 3 || height < 3 || image.pixels.len() != width.saturating_mul(height) {
        return Hints::default();
    }
    let axis = |vertical: bool| {
        let (length, across) = if vertical {
            (width, height)
        } else {
            (height, width)
        };
        let stride = across.div_ceil(512).max(1);
        let mut candidates = Vec::new();
        for line in 1..length {
            if line.is_multiple_of(64) && cancel.load(Ordering::Relaxed) {
                return Vec::new();
            }
            let mut signed = [0i64; 3];
            let mut supported = 0usize;
            let mut black_transition = 0usize;
            let mut count = 0usize;
            for along in (0..across).step_by(stride) {
                let index = if vertical {
                    along * width + line
                } else {
                    line * width + along
                };
                let previous = if vertical { index - 1 } else { index - width };
                let a = image.pixels[previous].to_array();
                let b = image.pixels[index].to_array();
                // ColorImage stores premultiplied channels; transparent padding
                // therefore already compares as its displayed dark background.
                let rgb = |p: [u8; 4]| [p[0], p[1], p[2]].map(u16::from);
                let a = rgb(a);
                let b = rgb(b);
                let mut difference = 0u16;
                for channel in 0..3 {
                    signed[channel] += i64::from(b[channel]) - i64::from(a[channel]);
                    difference += a[channel].abs_diff(b[channel]);
                }
                supported += usize::from(difference >= 30);
                let black_a = a.iter().all(|v| *v <= 24);
                let black_b = b.iter().all(|v| *v <= 24);
                let light_a = a.iter().any(|v| *v >= 48);
                let light_b = b.iter().any(|v| *v >= 48);
                black_transition += usize::from(black_a && light_b || black_b && light_a);
                count += 1;
            }
            let support = supported as f32 / count as f32;
            let black = black_transition as f32 / count as f32;
            let coherence = signed.iter().map(|v| v.unsigned_abs() as f32).sum::<f32>()
                / (count as f32 * 765.0);
            // A coherent change across a substantial part of the line suppresses
            // isolated phone UI text and ordinary texture/noise inside a photo.
            if support >= 0.25 && (coherence >= 0.035 || black >= 0.25) {
                candidates.push((line, coherence * 0.7 + black * 0.3));
            }
        }
        candidates.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let separation = (length / 1000).max(3);
        let mut selected: Vec<usize> = Vec::new();
        for (line, _) in candidates {
            if selected
                .iter()
                .all(|other| line.abs_diff(*other) > separation)
            {
                selected.push(line);
                if selected.len() == 16 {
                    break;
                }
            }
        }
        selected.sort_unstable();
        selected
            .into_iter()
            .map(|line| line as f32 / length as f32)
            .collect()
    };
    let vertical = axis(true);
    if cancel.load(Ordering::Relaxed) {
        return Hints::default();
    }
    let horizontal = axis(false);
    Hints {
        vertical,
        horizontal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Color32;

    #[test]
    fn screenshot_content_edges_are_exact_despite_phone_ui_text() {
        let mut image = ColorImage::filled([240, 500], Color32::BLACK);
        for y in 110..380 {
            for x in 20..220 {
                image[(x, y)] = Color32::from_rgb(60 + (x % 100) as u8, 100, 180);
            }
        }
        // Small white UI labels should not hide the much longer content border.
        for y in 25..32 {
            for x in 30..60 {
                image[(x, y)] = Color32::WHITE;
            }
        }
        let hints = detect(&image, &AtomicBool::new(false));
        for x in [20, 220] {
            assert!(
                hints
                    .vertical
                    .iter()
                    .any(|v| (v * 240.0 - x as f32).abs() < 0.01)
            );
        }
        for y in [110, 380] {
            assert!(
                hints
                    .horizontal
                    .iter()
                    .any(|v| (v * 500.0 - y as f32).abs() < 0.01)
            );
        }
        assert!(
            !hints
                .horizontal
                .iter()
                .any(|v| (v * 500.0 - 25.0).abs() < 1.0)
        );
        assert!(hints.vertical.len() <= 16 && hints.horizontal.len() <= 16);
    }

    #[test]
    fn uniform_and_cancelled_input_has_no_content_guides() {
        let image = ColorImage::filled([500, 300], Color32::from_rgb(80, 90, 100));
        let hints = detect(&image, &AtomicBool::new(false));
        assert!(hints.vertical.is_empty() && hints.horizontal.is_empty());
        let hints = detect(&image, &AtomicBool::new(true));
        assert!(hints.vertical.is_empty() && hints.horizontal.is_empty());
    }
    #[test]
    fn straight_edges_on_a_colored_background_are_guides_too() {
        let mut image = ColorImage::filled([600, 1000], Color32::from_rgb(160, 40, 100));
        for y in 260..800 {
            for x in 100..500 {
                image[(x, y)] = Color32::from_rgb(30, 170, 150);
            }
        }
        let hints = detect(&image, &AtomicBool::new(false));
        for x in [100, 500] {
            assert!(
                hints
                    .vertical
                    .iter()
                    .any(|v| (v * 600.0 - x as f32).abs() < 0.01)
            );
        }
        for y in [260, 800] {
            assert!(
                hints
                    .horizontal
                    .iter()
                    .any(|v| (v * 1000.0 - y as f32).abs() < 0.01)
            );
        }
    }
}
