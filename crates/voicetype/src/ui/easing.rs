//! Easing curves and small math helpers shared by the overlay animations.
//!
//! Pure functions only: no GTK, no cairo.  Every curve takes and returns plain
//! floats so the animation maths can be unit-tested without a compositor.

/// Constrain `value` to `[minimum, maximum]`.
pub fn clamp(value: f64, minimum: f64, maximum: f64) -> f64 {
    f64::max(minimum, f64::min(maximum, value))
}

/// Linear interpolation between `a` and `b`.
pub fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// Decelerating curve; fast start, soft landing.
pub fn ease_out_cubic(value: f64) -> f64 {
    let value = clamp(value, 0.0, 1.0);
    1.0 - (1.0 - value).powi(3)
}

/// Symmetric smoothstep.
pub fn ease_in_out(value: f64) -> f64 {
    let value = clamp(value, 0.0, 1.0);
    value * value * (3.0 - 2.0 * value)
}

/// Quadratic decelerating curve.
pub fn ease_out_quad(value: f64) -> f64 {
    let value = clamp(value, 0.0, 1.0);
    1.0 - (1.0 - value).powi(2)
}

/// Slight overshoot; used for the overlay's appear transition.
pub fn ease_out_back(value: f64) -> f64 {
    let value = clamp(value, 0.0, 1.0);
    let c1 = 1.70158;
    let c3 = c1 + 1.0;
    1.0 + c3 * (value - 1.0).powi(3) + c1 * (value - 1.0).powi(2)
}

/// Normalised `[0, 1]` progress of an animation `duration` long.
pub fn progress(elapsed: f64, duration: f64, delay: f64) -> f64 {
    if duration <= 0.0 {
        return 1.0;
    }
    clamp((elapsed - delay) / duration, 0.0, 1.0)
}

/// Blend two RGBA colours; `t=0` returns `a`, `t=1` returns `b`.
pub fn mix_rgba(a: [f64; 4], b: [f64; 4], t: f64) -> [f64; 4] {
    let t = clamp(t, 0.0, 1.0);
    [
        lerp(a[0], b[0], t),
        lerp(a[1], b[1], t),
        lerp(a[2], b[2], t),
        lerp(a[3], b[3], t),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curves_stay_in_range() {
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert_eq!(ease_in_out(-1.0), 0.0);
        assert_eq!(ease_in_out(2.0), 1.0);
        // The "back" curve overshoots in the middle and lands exactly on 1.
        assert!(ease_out_back(0.5) > 1.0);
        assert_eq!(ease_out_back(1.0), 1.0);
    }

    #[test]
    fn the_progress_is_clamped() {
        assert_eq!(progress(0.0, 1.0, 0.0), 0.0);
        assert_eq!(progress(2.0, 1.0, 0.0), 1.0);
        assert_eq!(progress(0.0, 0.0, 0.0), 1.0);
    }
}
