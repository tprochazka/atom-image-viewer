//! Shared delayed loading indicator for canvas and thumbnails.
use eframe::egui;
use std::time::Duration;

/// Logical space for the large indicator, including its full vertical travel.
pub const WAVE_SIZE: egui::Vec2 = egui::vec2(40.0, 24.0);

#[derive(Clone, Copy)]
pub enum Style {
    Compact,
    Wave,
}

pub fn paint(ui: &egui::Ui, center: egui::Pos2, elapsed: Duration, style: Style) {
    const DELAY: Duration = Duration::from_millis(500);
    if elapsed < DELAY {
        ui.ctx().request_repaint_after(DELAY - elapsed);
        return;
    }
    match style {
        Style::Compact => {
            let phase = elapsed.as_secs_f32() * 3.0;
            for dot in 0..3 {
                let brightness =
                    (90.0 + 55.0 * (phase - dot as f32 * 0.8).sin().mul_add(0.5, 0.5)) as u8;
                ui.painter().circle_filled(
                    center + egui::vec2((dot as f32 - 1.0) * 8.0, 0.0),
                    2.0,
                    egui::Color32::from_gray(brightness),
                );
            }
        }
        Style::Wave => {
            const PERIOD: Duration = Duration::from_millis(860);
            let progress =
                (elapsed - DELAY).as_secs_f64() % PERIOD.as_secs_f64() / PERIOD.as_secs_f64();
            for dot in 0..3 {
                let phase = progress as f32 * std::f32::consts::TAU - dot as f32;
                let wave = phase.sin();
                let vertical = -wave * 6.0;
                let brightness = (155.0 + 85.0 * wave.mul_add(0.5, 0.5)) as u8;
                ui.painter().circle(
                    center + egui::vec2((dot as f32 - 1.0) * 14.0, vertical),
                    4.0,
                    egui::Color32::from_gray(brightness),
                    egui::Stroke::new(1.0, egui::Color32::from_gray(55)),
                );
            }
        }
    }
    // Loading feedback remains active independently of UI transitions.
    ui.ctx()
        .request_repaint_after(Duration::from_millis(match style {
            Style::Compact => 50,
            Style::Wave => 16,
        }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loading_dots_wait_for_delay_and_animate_in_both_styles() {
        let center = egui::pos2(100.0, 100.0);
        let render = |elapsed, style| {
            let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
                paint(ui, center, elapsed, style)
            });
            output.textures_delta.clear();
            output
                .shapes
                .into_iter()
                .filter_map(|shape| match shape.shape {
                    egui::Shape::Circle(dot) => Some(dot),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let elapsed = Duration::from_millis(500);
        let later = elapsed + Duration::from_millis(215);
        for style in [Style::Wave, Style::Compact] {
            assert!(render(elapsed - Duration::from_millis(1), style).is_empty());
            assert_eq!(render(elapsed, style).len(), 3);
        }

        let wave = render(elapsed, Style::Wave);
        let wave_later = render(later, Style::Wave);
        assert!(wave[0].center.y < wave[1].center.y);
        assert_ne!(wave[0].center.y, wave_later[0].center.y);
        assert_ne!(wave[1].center.y, wave_later[1].center.y);
        assert_ne!(wave[0].fill, wave_later[0].fill);
        assert!(wave[0].fill.r() > wave[1].fill.r());
        let bounds = egui::Rect::from_center_size(center, WAVE_SIZE);
        assert!(
            wave.iter()
                .chain(&wave_later)
                .all(|dot| bounds.contains_rect(dot.visual_bounding_rect()))
        );

        let compact = render(elapsed, Style::Compact);
        let compact_later = render(later, Style::Compact);
        assert!(
            compact
                .iter()
                .chain(&compact_later)
                .all(|dot| dot.center.y == center.y && dot.radius == 2.0)
        );
        assert_ne!(compact[0].fill, compact_later[0].fill);
    }
}
