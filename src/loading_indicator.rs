//! Shared delayed loading indicator for canvas and thumbnails.
use eframe::egui;
use std::time::Duration;

pub fn paint(ui: &egui::Ui, center: egui::Pos2, elapsed: Duration, reduce_motion: bool) {
    const DELAY: Duration = Duration::from_millis(500);
    if elapsed < DELAY {
        ui.ctx().request_repaint_after(DELAY - elapsed);
        return;
    }
    let phase = if reduce_motion {
        0.0
    } else {
        elapsed.as_secs_f32() * 3.0
    };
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
    if !reduce_motion {
        ui.ctx().request_repaint_after(Duration::from_millis(50));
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
                paint(ui, egui::pos2(100.0, 100.0), elapsed, true)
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
}
