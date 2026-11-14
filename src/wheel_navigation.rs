use eframe::egui::{self, Event, Id, MouseWheelUnit};

const POINT_THRESHOLD: f32 = 48.0;
const COOLDOWN_SECONDS: f64 = 0.15;

#[derive(Clone, Default)]
struct WheelState {
    points: f32,
    last_step: Option<f64>,
}

/// Converts raw, predominantly horizontal wheel input into at most one image step.
/// Positive X moves content right, revealing the previous image; negative X reveals
/// the next. Point deltas accumulate, while line/page events count as one tick.
/// Events during the cooldown are discarded so momentum cannot queue later steps.
/// The caller must establish canvas eligibility before calling this, and call it
/// with `false` when eligibility is lost to discard an unfinished gesture.
/// Eligible horizontal event components are consumed without changing their Y
/// components; egui's already-computed smooth scroll delta is separate state.
pub(crate) fn step(ctx: &egui::Context, eligible: bool) -> Option<i32> {
    let id = Id::unique("viewer_horizontal_wheel_navigation");
    let mut state = ctx.data_mut(|data| data.get_temp::<WheelState>(id).unwrap_or_default());
    if !eligible {
        ctx.data_mut(|data| data.remove::<WheelState>(id));
        return None;
    }
    let result = ctx.input_mut(|input| {
        let now = input.time;
        let mut result = None;
        for event in &mut input.events {
            if let Event::MouseWheel {
                unit,
                delta,
                modifiers,
                ..
            } = event
            {
                if modifiers.ctrl || modifiers.shift || modifiers.alt || modifiers.command {
                    state.points = 0.0;
                    continue;
                }
                let x = delta.x;
                if x == 0.0 || x.abs() <= delta.y.abs() {
                    continue;
                }
                delta.x = 0.0;
                if result.is_some()
                    || state
                        .last_step
                        .is_some_and(|last| now - last < COOLDOWN_SECONDS)
                {
                    state.points = 0.0;
                    continue;
                }
                let ready = match unit {
                    MouseWheelUnit::Point => {
                        if state.points != 0.0 && state.points.signum() != x.signum() {
                            state.points = 0.0;
                        }
                        state.points += x;
                        state.points.abs() >= POINT_THRESHOLD
                    }
                    MouseWheelUnit::Line | MouseWheelUnit::Page => true,
                };
                if ready {
                    result = Some(if x > 0.0 { -1 } else { 1 });
                    state.points = 0.0;
                    state.last_step = Some(now);
                }
            }
        }
        result
    });
    ctx.data_mut(|data| data.insert_temp(id, state));
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Modifiers, MouseWheelSource, RawInput, TouchPhase, Vec2};

    fn wheel(unit: MouseWheelUnit, x: f32, y: f32, modifiers: Modifiers) -> Event {
        Event::MouseWheel {
            unit,
            delta: Vec2::new(x, y),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Unknown,
            modifiers,
        }
    }
    fn frame(
        ctx: &egui::Context,
        time: f64,
        events: Vec<Event>,
        eligible: bool,
    ) -> (Option<i32>, Vec<Event>) {
        ctx.begin_pass(RawInput {
            time: Some(time),
            events,
            ..Default::default()
        });
        let result = step(ctx, eligible);
        let remaining = ctx.input(|i| i.events.clone());
        let mut output = ctx.end_pass();
        output.textures_delta.clear();
        (result, remaining)
    }
    #[test]
    fn line_direction_cooldown_and_bounded_events() {
        let ctx = egui::Context::default();
        let ev = || wheel(MouseWheelUnit::Line, 1.0, 0.2, Modifiers::NONE);
        let (result, events) = frame(&ctx, 1.0, vec![ev(), ev()], true);
        assert_eq!(result, Some(-1));
        assert!(
            matches!(&events[0], Event::MouseWheel { delta, .. } if delta.x == 0.0 && delta.y == 0.2)
        );
        assert_eq!(frame(&ctx, 1.1, vec![ev()], true).0, None);
        assert_eq!(
            frame(
                &ctx,
                1.2,
                vec![wheel(MouseWheelUnit::Line, -1.0, 0.0, Modifiers::NONE)],
                true
            )
            .0,
            Some(1)
        );
    }
    #[test]
    fn points_accumulate_and_direction_change_resets() {
        let ctx = egui::Context::default();
        let ev = |x| wheel(MouseWheelUnit::Point, x, 0.0, Modifiers::NONE);
        assert_eq!(frame(&ctx, 1.0, vec![ev(30.0)], true).0, None);
        assert_eq!(frame(&ctx, 1.1, vec![ev(-30.0)], true).0, None);
        assert_eq!(frame(&ctx, 1.2, vec![ev(-20.0)], true).0, Some(1));
    }
    #[test]
    fn vertical_diagonal_modifiers_and_ineligible_are_untouched() {
        let ctx = egui::Context::default();
        let events = vec![
            wheel(MouseWheelUnit::Line, 0.0, 2.0, Modifiers::NONE),
            wheel(MouseWheelUnit::Line, 1.0, 1.0, Modifiers::NONE),
            wheel(
                MouseWheelUnit::Line,
                3.0,
                0.0,
                Modifiers {
                    ctrl: true,
                    ..Modifiers::NONE
                },
            ),
        ];
        let (result, remaining) = frame(&ctx, 1.0, events.clone(), true);
        assert_eq!(result, None);
        assert_eq!(remaining, events);
        let ev = wheel(MouseWheelUnit::Point, 30.0, 0.0, Modifiers::NONE);
        assert_eq!(frame(&ctx, 1.1, vec![ev.clone()], true).0, None);
        let (result, remaining) = frame(&ctx, 1.2, vec![ev.clone()], false);
        assert_eq!(result, None);
        assert_eq!(remaining, vec![ev.clone()]);
        assert_eq!(frame(&ctx, 1.3, vec![ev], true).0, None);
    }
}
