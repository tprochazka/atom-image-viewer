use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransitionStyle {
    None,
    #[default]
    CrossFade,
    FadeZoom,
    Slide,
    Cover,
    FadeBlack,
}

impl TransitionStyle {
    pub const ALL: [Self; 6] = [
        Self::None,
        Self::CrossFade,
        Self::FadeZoom,
        Self::Slide,
        Self::Cover,
        Self::FadeBlack,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "Bez přechodu",
            Self::CrossFade => "Prolnutí",
            Self::FadeZoom => "Prolnutí s přiblížením",
            Self::Slide => "Posunutí",
            Self::Cover => "Překrytí",
            Self::FadeBlack => "Prolnutí přes černou",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionSample {
    pub old_alpha: f32,
    pub new_alpha: f32,
    pub new_scale: f32,
    /// Horizontal displacement as a fraction of viewport width.
    pub old_offset: f32,
    pub new_offset: f32,
    pub opaque_planes: bool,
    pub finished: bool,
}

fn complete() -> MotionSample {
    MotionSample {
        old_alpha: 0.0,
        new_alpha: 1.0,
        new_scale: 1.0,
        old_offset: 0.0,
        new_offset: 0.0,
        opaque_planes: false,
        finished: true,
    }
}

/// Returns normalized elapsed time; zero duration finishes immediately.
pub fn elapsed_progress(elapsed: Duration, ms: u64) -> f32 {
    if ms == 0 {
        return 1.0;
    }
    (elapsed.as_secs_f64() / Duration::from_millis(ms).as_secs_f64()).clamp(0.0, 1.0) as f32
}

/// Samples a transition. Smoothstep gives a gentle start and stop. Non-finite
/// progress finishes safely; direction is normalized to the sign of navigation.
pub fn sample(
    style: TransitionStyle,
    progress: f32,
    direction: i32,
    opening: bool,
    reduce_motion: bool,
) -> MotionSample {
    if reduce_motion
        || !progress.is_finite()
        || progress >= 1.0
        || (!opening && style == TransitionStyle::None)
    {
        return complete();
    }
    let t = progress.clamp(0.0, 1.0);
    let ease = t * t * (3.0 - 2.0 * t);
    let dir = if direction < 0 { -1.0 } else { 1.0 };
    let mut result = MotionSample {
        old_alpha: 0.0,
        new_alpha: ease,
        new_scale: 1.0,
        old_offset: 0.0,
        new_offset: 0.0,
        opaque_planes: false,
        finished: false,
    };
    if opening {
        result.new_scale = 0.965 + 0.035 * ease;
        return result;
    }
    match style {
        TransitionStyle::None => unreachable!(),
        TransitionStyle::CrossFade => result.old_alpha = 1.0 - ease,
        TransitionStyle::FadeZoom => {
            result.old_alpha = 1.0 - ease;
            result.new_scale = 0.97 + 0.03 * ease;
        }
        TransitionStyle::Slide => {
            result.old_alpha = 1.0;
            result.new_alpha = 1.0;
            result.old_offset = -dir * ease;
            result.new_offset = dir * (1.0 - ease);
            result.opaque_planes = true;
        }
        TransitionStyle::Cover => {
            result.old_alpha = 1.0;
            result.new_alpha = 1.0;
            result.new_offset = dir * (1.0 - ease);
            result.opaque_planes = true;
        }
        TransitionStyle::FadeBlack => {
            result.old_alpha = (1.0 - 2.0 * ease).max(0.0);
            result.new_alpha = (2.0 * ease - 1.0).max(0.0);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints_and_invalid_progress_finish_safely() {
        for style in TransitionStyle::ALL {
            for p in [1.0, 2.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                assert_eq!(sample(style, p, 1, false, false), complete());
            }
            assert_eq!(
                sample(style, -1.0, 1, false, false),
                sample(style, 0.0, 1, false, false)
            );
            assert_eq!(sample(style, 0.2, 1, false, true), complete());
        }
        assert_eq!(
            sample(TransitionStyle::None, 0.0, 1, false, false),
            complete()
        );
        assert_eq!(elapsed_progress(Duration::ZERO, 0), 1.0);
        assert_eq!(elapsed_progress(Duration::from_millis(500), 1000), 0.5);
        assert_eq!(elapsed_progress(Duration::from_secs(2), 1000), 1.0);
    }

    #[test]
    fn opening_is_independent_and_monotone() {
        let mut previous = sample(TransitionStyle::None, 0.0, 1, true, false);
        assert_eq!(previous.old_alpha, 0.0);
        assert_eq!(previous.new_alpha, 0.0);
        assert_eq!(previous.new_scale, 0.965);
        for i in 1..=100 {
            let next = sample(TransitionStyle::Slide, i as f32 / 100.0, 1, true, false);
            assert!(next.new_alpha >= previous.new_alpha && next.new_scale >= previous.new_scale);
            assert_eq!(next.old_alpha, 0.0);
            previous = next;
        }
        assert_eq!(previous, complete());
    }

    #[test]
    fn horizontal_transitions_mirror_and_position_planes() {
        for style in [TransitionStyle::Slide, TransitionStyle::Cover] {
            let start = sample(style, 0.0, 1, false, false);
            assert_eq!((start.old_offset, start.new_offset), (0.0, 1.0));
            let forward = sample(style, 0.25, 1, false, false);
            let back = sample(style, 0.25, -1, false, false);
            assert_eq!(forward.old_offset, -back.old_offset);
            assert_eq!(forward.new_offset, -back.new_offset);
            assert!(forward.opaque_planes && forward.new_offset > 0.0);
            assert_eq!(forward.old_offset < 0.0, style == TransitionStyle::Slide);
            assert_eq!((forward.old_alpha, forward.new_alpha), (1.0, 1.0));
        }
    }

    #[test]
    fn fade_black_is_black_at_midpoint() {
        let mid = sample(TransitionStyle::FadeBlack, 0.5, 1, false, false);
        assert_eq!((mid.old_alpha, mid.new_alpha), (0.0, 0.0));
        let early = sample(TransitionStyle::FadeBlack, 0.25, 1, false, false);
        let late = sample(TransitionStyle::FadeBlack, 0.75, 1, false, false);
        assert!(early.old_alpha > 0.0 && early.new_alpha == 0.0);
        assert!(late.new_alpha > 0.0 && late.old_alpha == 0.0);
    }
}
