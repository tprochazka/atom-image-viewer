use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Quintic easing with zero velocity and acceleration at both ends.
pub(crate) fn rotation_fraction(progress: f32) -> f32 {
    let t = progress.clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[cfg(test)]
mod rotation_tests {
    #[test]
    fn rotation_eases_in_and_out_without_overshoot() {
        let f = super::rotation_fraction;
        assert_eq!(f(-1.0), 0.0);
        assert_eq!(f(2.0), 1.0);
        assert!((f(0.5) - 0.5).abs() < 1e-6);
        for n in 0..100 {
            assert!(f(n as f32 / 100.0) <= f((n + 1) as f32 / 100.0));
        }
        assert!(f(0.01) < 0.0001);
        assert!(1.0 - f(0.99) < 0.0001);
    }
}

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

/// Short, non-interactive feedback independent of navigation transitions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedbackKind {
    Discard,
    Restore,
    FavoriteAdded,
    FavoriteRemoved,
    PlaybackStarted,
    PlaybackPaused,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FeedbackSample {
    pub alpha: f32,
    pub scale: f32,
    /// Vertical displacement as a fraction of the photo viewport height.
    pub offset_y: f32,
    pub finished: bool,
}

pub const NAVIGATION_NOTICE_DURATION: Duration = Duration::from_millis(2600);

/// A navigation notice remains readable independently of reduced animation.
pub fn navigation_notice_sample(elapsed: Duration, reduce_motion: bool) -> FeedbackSample {
    let finished = elapsed >= NAVIGATION_NOTICE_DURATION;
    if finished {
        return FeedbackSample {
            alpha: 0.0,
            scale: 1.0,
            offset_y: 0.0,
            finished: true,
        };
    }
    if reduce_motion {
        return FeedbackSample {
            alpha: 1.0,
            scale: 1.0,
            offset_y: 0.0,
            finished: false,
        };
    }
    let smooth = |value: f32| {
        let value = value.clamp(0.0, 1.0);
        value * value * (3.0 - 2.0 * value)
    };
    let ms = elapsed.as_secs_f32() * 1000.0;
    let entrance = smooth(ms / 180.0);
    let exit = 1.0 - smooth((ms - 2200.0) / 400.0);
    FeedbackSample {
        alpha: entrance * exit,
        scale: 0.92 + 0.08 * entrance,
        offset_y: 0.0,
        finished: false,
    }
}

/// Avoid continuous repaints while the notice is fully visible.
pub fn navigation_notice_repaint_after(elapsed: Duration, reduce_motion: bool) -> Duration {
    if reduce_motion {
        NAVIGATION_NOTICE_DURATION.saturating_sub(elapsed)
    } else if elapsed >= Duration::from_millis(180) && elapsed < Duration::from_millis(2200) {
        Duration::from_millis(2200).saturating_sub(elapsed)
    } else {
        Duration::from_millis(16)
    }
}

/// Shared gentle appearance/disappearance for transient UI, independent of Undo TTL.
pub fn popup_sample(progress: f32, from: f32, hiding: bool, reduce_motion: bool) -> FeedbackSample {
    let finished = reduce_motion || !progress.is_finite() || progress >= 1.0;
    let t = if finished {
        1.0
    } else {
        progress.clamp(0.0, 1.0)
    };
    let eased = t * t * (3.0 - 2.0 * t);
    let from = if from.is_finite() {
        from.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let target = if hiding { 0.0 } else { 1.0 };
    let visibility = from + (target - from) * eased;
    FeedbackSample {
        alpha: visibility,
        scale: 0.965 + 0.035 * visibility,
        offset_y: 0.0,
        finished,
    }
}

pub const fn feedback_duration_ms(kind: FeedbackKind) -> u64 {
    match kind {
        FeedbackKind::Discard | FeedbackKind::FavoriteRemoved => 480,
        FeedbackKind::Restore => 420,
        FeedbackKind::FavoriteAdded
        | FeedbackKind::PlaybackStarted
        | FeedbackKind::PlaybackPaused => 680,
    }
}

pub fn feedback_sample(kind: FeedbackKind, progress: f32, reduce_motion: bool) -> FeedbackSample {
    let playback = matches!(
        kind,
        FeedbackKind::PlaybackStarted | FeedbackKind::PlaybackPaused
    );
    let finished = (reduce_motion && !playback) || !progress.is_finite() || progress >= 1.0;
    let t = if finished {
        1.0
    } else {
        progress.clamp(0.0, 1.0)
    };
    let smooth = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        v * v * (3.0 - 2.0 * v)
    };
    let (alpha, scale, offset_y) = match kind {
        FeedbackKind::Discard | FeedbackKind::Restore => {
            let travel = if kind == FeedbackKind::Restore {
                1.0 - t
            } else {
                t
            };
            let depth = smooth(travel);
            (1.0 - depth, 1.0 - 0.88 * depth, 0.65 * travel * travel)
        }
        FeedbackKind::FavoriteAdded
        | FeedbackKind::PlaybackStarted
        | FeedbackKind::PlaybackPaused => {
            if reduce_motion && playback {
                return FeedbackSample {
                    alpha: if finished { 0.0 } else { 1.0 },
                    scale: 1.0,
                    offset_y: 0.0,
                    finished,
                };
            }
            let alpha = smooth(t / 0.22) * (1.0 - smooth((t - 0.55) / 0.45));
            let scale = if t < 0.32 {
                0.55 + 0.63 * smooth(t / 0.32)
            } else {
                1.18 - 0.18 * smooth((t - 0.32) / 0.23)
            };
            (alpha, scale, 0.0)
        }
        FeedbackKind::FavoriteRemoved => {
            let depth = smooth(t);
            (1.0 - depth, 1.0 - 0.65 * depth, 0.32 * t * t)
        }
    };
    FeedbackSample {
        alpha,
        scale,
        offset_y,
        finished,
    }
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
    #[test]
    fn navigation_notice_holds_and_finishes_with_or_without_motion() {
        use super::*;
        for reduced in [false, true] {
            for ms in [1000, 2000] {
                let sample = navigation_notice_sample(Duration::from_millis(ms), reduced);
                assert_eq!(sample.alpha, 1.0);
                assert_eq!(sample.scale, 1.0);
                assert!(!sample.finished);
            }
            assert!(!navigation_notice_sample(Duration::from_millis(2599), reduced).finished);
            assert!(navigation_notice_sample(Duration::from_millis(2600), reduced).finished);
        }
        assert_eq!(navigation_notice_sample(Duration::ZERO, true).alpha, 1.0);
        assert_eq!(navigation_notice_sample(Duration::ZERO, false).alpha, 0.0);
        assert!(
            navigation_notice_repaint_after(Duration::from_millis(1000), false)
                >= Duration::from_millis(1000)
        );
        assert_eq!(
            navigation_notice_repaint_after(Duration::from_millis(1000), true),
            Duration::from_millis(1600)
        );
        assert_eq!(feedback_duration_ms(FeedbackKind::PlaybackStarted), 680);
        assert_eq!(feedback_duration_ms(FeedbackKind::FavoriteAdded), 680);
    }
    #[test]
    fn popup_fades_scales_and_reverses_without_a_visibility_jump() {
        let mut previous = popup_sample(0.0, 0.0, false, false);
        assert_eq!(previous.alpha, 0.0);
        for i in 1..=100 {
            let next = popup_sample(i as f32 / 100.0, 0.0, false, false);
            assert!(next.alpha >= previous.alpha && next.scale >= previous.scale);
            previous = next;
        }
        assert_eq!(previous.alpha, 1.0);
        assert_eq!(previous.scale, 1.0);
        let interrupted = popup_sample(0.3, 0.0, false, false).alpha;
        assert_eq!(
            popup_sample(0.0, interrupted, true, false).alpha,
            interrupted
        );
        let mut previous = interrupted;
        for i in 1..=100 {
            let next = popup_sample(i as f32 / 100.0, interrupted, true, false);
            assert!(next.alpha <= previous);
            previous = next.alpha;
        }
        assert_eq!(previous, 0.0);
        assert_eq!(popup_sample(0.0, 0.0, false, true).alpha, 1.0);
        assert_eq!(popup_sample(0.0, 1.0, true, true).alpha, 0.0);
        assert!(popup_sample(f32::NAN, 0.0, false, false).finished);
    }
    use super::*;

    #[test]
    fn discard_and_restore_are_inverse_and_depth_is_monotone() {
        let mut previous = feedback_sample(FeedbackKind::Discard, 0.0, false);
        assert_eq!(previous.alpha, 1.0);
        assert_eq!(previous.scale, 1.0);
        assert_eq!(previous.offset_y, 0.0);
        for step in 1..=100 {
            let t = step as f32 / 100.0;
            let next = feedback_sample(FeedbackKind::Discard, t, false);
            let back = feedback_sample(FeedbackKind::Restore, 1.0 - t, false);
            assert!((next.alpha - back.alpha).abs() < 0.00001);
            assert!((next.scale - back.scale).abs() < 0.00001);
            assert!((next.offset_y - back.offset_y).abs() < 0.00001);
            assert!(next.alpha <= previous.alpha && next.scale <= previous.scale);
            assert!(next.offset_y >= previous.offset_y);
            previous = next;
        }
        assert_eq!(previous.alpha, 0.0);
        assert!(previous.finished);
        let restored = feedback_sample(FeedbackKind::Restore, 1.0, false);
        assert_eq!(
            (restored.alpha, restored.scale, restored.offset_y),
            (1.0, 1.0, 0.0)
        );
    }

    #[test]
    fn star_feedback_has_readable_peak_and_no_motion_after_completion() {
        let appearing = feedback_sample(FeedbackKind::FavoriteAdded, 0.0, false);
        let peak = feedback_sample(FeedbackKind::FavoriteAdded, 0.32, false);
        assert_eq!(appearing.alpha, 0.0);
        assert_eq!(peak.alpha, 1.0);
        assert!(peak.scale > 1.0 && peak.scale > appearing.scale);
        let falling = feedback_sample(FeedbackKind::FavoriteRemoved, 0.7, false);
        assert!(falling.alpha < 1.0 && falling.scale < 1.0 && falling.offset_y > 0.0);
        for kind in [FeedbackKind::FavoriteAdded, FeedbackKind::FavoriteRemoved] {
            assert_eq!(feedback_sample(kind, 1.0, false).alpha, 0.0);
        }
    }
    #[test]
    fn playback_feedback_matches_star_and_remains_visible_with_reduced_motion() {
        for kind in [FeedbackKind::PlaybackStarted, FeedbackKind::PlaybackPaused] {
            assert_eq!(feedback_duration_ms(kind), 680);
            assert_eq!(
                feedback_sample(kind, 0.32, false),
                feedback_sample(FeedbackKind::FavoriteAdded, 0.32, false)
            );
            let reduced = feedback_sample(kind, 0.5, true);
            assert_eq!(
                (reduced.alpha, reduced.scale, reduced.finished),
                (1.0, 1.0, false)
            );
            assert!(feedback_sample(kind, 1.0, true).finished);
        }
    }

    #[test]
    fn feedback_is_bounded_and_reduced_motion_finishes_without_a_trail() {
        for kind in [
            FeedbackKind::Discard,
            FeedbackKind::Restore,
            FeedbackKind::FavoriteAdded,
            FeedbackKind::FavoriteRemoved,
        ] {
            for t in [0.0, 0.1, 0.5, 0.9, 1.0] {
                let value = feedback_sample(kind, t, false);
                assert!((0.0..=1.0).contains(&value.alpha));
                assert!((0.1..=1.2).contains(&value.scale));
                assert!((0.0..=0.65).contains(&value.offset_y));
                assert_eq!(
                    feedback_sample(kind, t, true),
                    feedback_sample(kind, 1.0, false)
                );
            }
            for t in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                assert_eq!(
                    feedback_sample(kind, t, false),
                    feedback_sample(kind, 1.0, false)
                );
            }
            assert_eq!(
                feedback_sample(kind, -1.0, false),
                feedback_sample(kind, 0.0, false)
            );
            assert!((100..=1000).contains(&feedback_duration_ms(kind)));
        }
    }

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
