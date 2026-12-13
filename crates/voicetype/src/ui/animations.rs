//! Animation primitives for the overlay.
//!
//! Two envelopes are left here: the fade that shows and hides the card, and the
//! adaptive gain that lets a quiet microphone still fill the waveform.

use std::time::Instant;

use super::easing::{clamp, ease_out_cubic};

/// Adaptive gain so quiet microphones still fill the meter.
#[derive(Debug, Clone)]
pub struct AutoGain {
    pub min_gain: f64,
    pub noise_floor: f64,
    pub envelope: f64,
}

impl AutoGain {
    pub const TARGET_PEAK: f64 = 0.7;
    pub const MAX_GAIN: f64 = 80.0;
    pub const RELEASE: f64 = 0.995; // per-frame decay; ~3 s time constant at 60 FPS
    pub const GATE_FRACTION: f64 = 0.2; // relaxed gate as a share of the envelope

    pub fn new(min_gain: f64, noise_floor: f64) -> AutoGain {
        AutoGain {
            min_gain,
            noise_floor,
            envelope: 0.0,
        }
    }

    /// Feed this frame's peak amplitude and get the gain to apply to it.
    pub fn update(&mut self, peak: f64) -> f64 {
        if peak > self.envelope {
            self.envelope = peak;
        } else {
            self.envelope *= Self::RELEASE;
        }
        if self.envelope <= self.noise_floor {
            return self.min_gain;
        }
        let gain = Self::TARGET_PEAK / self.envelope;
        f64::max(self.min_gain, f64::min(Self::MAX_GAIN, gain))
    }

    /// Forget the tracked envelope.
    pub fn reset(&mut self) {
        self.envelope = 0.0;
    }

    /// Scale a fixed noise gate down for quiet inputs.
    pub fn gate(&self, default: f64) -> f64 {
        if self.envelope <= self.noise_floor {
            return default;
        }
        f64::min(default, self.envelope * Self::GATE_FRACTION)
    }
}

/// A one-dimensional fade used for the overlay's show/hide transitions.
pub struct FadeEnvelope {
    pub duration: f64,
    from: f64,
    to: f64,
    started_at: f64,
    now: f64,
}

impl FadeEnvelope {
    /// The envelope with the system clock.
    pub fn new(duration_ms: i64) -> FadeEnvelope {
        FadeEnvelope::with_clock(duration_ms, || {
            Instant::now().elapsed().as_secs_f64()
        })
    }

    /// The envelope with an injected clock.
    pub fn with_clock(duration_ms: i64, clock: impl Fn() -> f64 + 'static) -> FadeEnvelope {
        let now = clock();
        FadeEnvelope {
            duration: f64::max(0.0, duration_ms as f64 / 1000.0),
            from: 0.0,
            to: 0.0,
            started_at: now,
            now,
        }
    }

    pub fn target(&self) -> f64 {
        self.to
    }

    /// The current opacity in `0..1`.
    pub fn value(&self) -> f64 {
        self.value_at(self.now)
    }

    /// True when the fade has reached its target.
    pub fn settled(&self) -> bool {
        (self.value() - self.to).abs() < 1e-4
    }

    /// Start a fade towards `target`.  Returns true when it changed.
    pub fn set_target(&mut self, target: f64) -> bool {
        self.set_target_at(target, self.now)
    }

    /// Start a fade towards `target` at the time `now`.
    pub fn set_target_at(&mut self, target: f64, now: f64) -> bool {
        let target = clamp(target, 0.0, 1.0);
        if (target - self.to).abs() < 1e-6 {
            return false;
        }
        self.from = self.value_at(now);
        self.to = target;
        self.started_at = now;
        self.now = now;
        true
    }

    /// Advance the clock and return the current value.
    pub fn tick(&mut self, now: f64) -> f64 {
        self.now = now;
        self.value()
    }

    fn value_at(&self, now: f64) -> f64 {
        if self.duration <= 0.0 {
            return self.to;
        }
        let t = clamp((now - self.started_at) / self.duration, 0.0, 1.0);
        self.from + (self.to - self.from) * ease_out_cubic(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gain_follows_the_envelope() {
        let mut gain = AutoGain::new(1.0, 0.01);
        assert_eq!(gain.update(0.5), 1.4);
        gain.reset();
        assert_eq!(gain.envelope, 0.0);
    }

    #[test]
    fn the_fade_settles() {
        let mut envelope = FadeEnvelope::with_clock(100, || 0.0);
        assert!(envelope.set_target(1.0));
        assert!(!envelope.set_target(1.0));
        assert!(envelope.tick(0.2) > 0.9);
        assert!(envelope.settled());
    }
}
