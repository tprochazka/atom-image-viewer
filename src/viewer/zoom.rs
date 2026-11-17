use super::Viewer;
use std::time::{Duration, Instant};

const OMEGA: f32 = 27.0;

pub(super) struct SmoothZoom {
    target: f32,
    velocity: f32,
    last_tick: Instant,
}

impl SmoothZoom {
    fn new(current: f32, now: Instant) -> Self {
        Self {
            target: current.ln(),
            velocity: 0.0,
            last_tick: now,
        }
    }

    fn retarget(&mut self, factor: f32) {
        self.target = (self.target + factor.ln()).clamp(0.01_f32.ln(), 64.0_f32.ln());
    }

    fn advance(&mut self, current: f32, dt: f32) -> (f32, bool) {
        let x = current.ln();
        let delta = x - self.target;
        // A reversed target must not first continue away from it or overshoot it.
        if self.velocity * delta > 0.0 {
            self.velocity = 0.0;
        }
        let dt = dt.clamp(0.0, 0.05);
        let decay = (-OMEGA * dt).exp();
        let c = self.velocity + OMEGA * delta;
        let next_delta = (delta + c * dt) * decay;
        self.velocity = (self.velocity - OMEGA * c * dt) * decay;
        if next_delta * delta < 0.0 || (next_delta.abs() < 0.0001 && self.velocity.abs() < 0.003) {
            return (self.target.exp(), false);
        }
        ((self.target + next_delta).exp(), true)
    }
}

impl Viewer {
    pub(super) fn adjust_detail_zoom(&mut self, factor: f32, dpi: f32) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        self.keyboard_pan = None;
        self.leave_fit(dpi);
        let now = Instant::now();
        let state = self
            .smooth_zoom
            .get_or_insert_with(|| SmoothZoom::new(self.zoom, now));
        state.retarget(factor);
        if self.config.reduce_motion {
            self.zoom = state.target.exp();
            self.smooth_zoom = None;
        } else {
            self.ctx.request_repaint();
        }
    }

    pub(super) fn tick_detail_zoom(&mut self) {
        let Some(state) = &mut self.smooth_zoom else {
            return;
        };
        if self.config.reduce_motion {
            self.zoom = state.target.exp();
            self.smooth_zoom = None;
            return;
        }
        let now = Instant::now();
        let dt = now.saturating_duration_since(state.last_tick).as_secs_f32();
        state.last_tick = now;
        let (zoom, moving) = state.advance(self.zoom, dt);
        self.zoom = zoom;
        if moving {
            self.ctx.request_repaint_after(Duration::from_millis(16));
        } else {
            self.smooth_zoom = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn converges_monotonically_without_overshoot() {
        let mut state = SmoothZoom::new(1.0, Instant::now());
        state.retarget(2.0);
        let mut value = 1.0;
        for _ in 0..120 {
            let (next, moving) = state.advance(value, 1.0 / 60.0);
            assert!(next >= value && next <= 2.00001);
            value = next;
            if !moving {
                break;
            }
        }
        assert!((value - 2.0).abs() < 0.0001);
    }
    #[test]
    fn repeated_and_reversed_targets_are_relative_to_target() {
        let mut state = SmoothZoom::new(1.0, Instant::now());
        state.retarget(2.0);
        let (value, _) = state.advance(1.0, 0.016);
        state.retarget(2.0);
        assert!((state.target.exp() - 4.0).abs() < 0.0001);
        state.retarget(0.125);
        let (next, _) = state.advance(value, 0.016);
        assert!(next < value && next >= 0.5);
    }
}
