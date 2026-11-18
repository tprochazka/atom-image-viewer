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

pub fn paint(
    ui: &egui::Ui,
    center: egui::Pos2,
    elapsed: Duration,
    reduce_motion: bool,
    style: Style,
) {
    const DELAY: Duration = Duration::from_millis(500);
    if elapsed < DELAY {
        ui.ctx().request_repaint_after(DELAY - elapsed);
        return;
    }
    match style {
        Style::Compact => {
            let phase = elapsed.as_secs_f32() * 3.0;
            for dot in 0..3 {
                let brightness = if reduce_motion {
                    110
                } else {
                    (90.0 + 55.0 * (phase - dot as f32 * 0.8).sin().mul_add(0.5, 0.5)) as u8
                };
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
                let vertical = if reduce_motion {
                    0.0
                } else {
                    let phase = progress as f32 * std::f32::consts::TAU - dot as f32;
                    -phase.sin() * 6.0
                };
                ui.painter().circle(
                    center + egui::vec2((dot as f32 - 1.0) * 14.0, vertical),
                    4.0,
                    egui::Color32::from_gray(230),
                    egui::Stroke::new(1.0, egui::Color32::from_gray(55)),
                );
            }
        }
    }
    if !reduce_motion {
        ui.ctx()
            .request_repaint_after(Duration::from_millis(match style {
                Style::Compact => 50,
                Style::Wave => 16,
            }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn three_dots_appear_only_after_delay_and_reduce_motion_is_static() {
        for (elapsed, expected) in [
            (Duration::from_millis(499), 0),
            (Duration::from_millis(500), 3),
        ] {
            let ctx = egui::Context::default();
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                paint(ui, egui::pos2(100.0, 100.0), elapsed, true, Style::Compact)
            });
            let dots: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|shape| {
                    if let egui::Shape::Circle(circle) = &shape.shape {
                        Some(circle)
                    } else {
                        None
                    }
                })
                .collect();
            assert_eq!(dots.len(), expected);
            if expected == 3 {
                assert!(
                    dots.iter()
                        .all(|dot| dot.fill == egui::Color32::from_gray(110))
                );
            }
            output.textures_delta.clear();
        }
    }

    #[test]
    fn large_dots_follow_a_wave_but_stay_flat_with_reduced_motion() {
        let center = egui::pos2(100.0, 100.0);
        let render = |elapsed, reduced, style| {
            let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
                paint(ui, center, elapsed, reduced, style)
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
        assert!(render(elapsed - Duration::from_millis(1), false, Style::Wave).is_empty());
        let wave = render(elapsed, false, Style::Wave);
        let later = render(elapsed + Duration::from_millis(215), false, Style::Wave);
        let still = render(elapsed, true, Style::Wave);
        let compact = render(elapsed, false, Style::Compact);
        assert_eq!(wave.len(), 3);
        assert_eq!(compact.len(), 3);
        assert!(wave[0].center.y < wave[1].center.y);
        assert_ne!(wave[0].center.y, later[0].center.y);
        assert_ne!(wave[1].center.y, later[1].center.y);
        assert!(still.iter().all(|dot| dot.center.y == center.y));
        assert!(
            compact
                .iter()
                .all(|dot| dot.center.y == center.y && dot.radius == 2.0)
        );
        let bounds = egui::Rect::from_center_size(center, WAVE_SIZE);
        assert!(
            wave.iter()
                .chain(&later)
                .all(|dot| bounds.contains_rect(dot.visual_bounding_rect()))
        );
    }
}
