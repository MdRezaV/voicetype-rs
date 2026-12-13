//! Adaptive silence detection (pattern from hyprwhspr app/silence.py).
//!
//! * Calibrates the noise floor from the first ~0.6 s of audio.
//! * Only counts silence *after* speech was heard ("armed"), so it can't fire while the
//!   user is still composing the first sentence.

pub const CALIBRATION_SAMPLES: usize = 6; // × 100 ms
pub const MIN_THRESHOLD: f64 = 2e-4;

/// Python's `round()`: half to even.
pub fn py_round(value: f64) -> f64 {
    if !value.is_finite() {
        return value;
    }
    let frac = value - value.trunc();
    if frac.abs() == 0.5 {
        let floor = value.floor();
        if (floor as i64) % 2 == 0 {
            floor
        } else {
            floor + 1.0
        }
    } else {
        value.round()
    }
}

/// Feed one RMS level per `poll_interval` seconds; `feed` returns true when it's time to stop.
#[derive(Debug, Clone)]
pub struct SilenceDetector {
    pub timeout_seconds: f64,
    pub poll_interval: f64,
    pub fixed_threshold: f64,
    pub threshold: f64,
    pub armed: bool,
    needed: i64,
    calib: Vec<f64>,
    silent: i64,
}

impl SilenceDetector {
    pub fn new(timeout_seconds: f64) -> SilenceDetector {
        SilenceDetector::with_options(timeout_seconds, 0.1, 0.0)
    }

    pub fn with_options(
        timeout_seconds: f64,
        poll_interval: f64,
        fixed_threshold: f64,
    ) -> SilenceDetector {
        let mut detector = SilenceDetector {
            timeout_seconds,
            poll_interval,
            fixed_threshold,
            threshold: 0.0,
            armed: false,
            needed: 1,
            calib: Vec::new(),
            silent: 0,
        };
        if fixed_threshold > 0.0 {
            detector.threshold = fixed_threshold;
        }
        // round(), not int(): 0.3 / 0.1 == 2.9999999999999996 would stop one tick early
        detector.needed = std::cmp::max(1, py_round(timeout_seconds / poll_interval) as i64);
        detector
    }

    /// True once the noise floor is known.
    pub fn calibrated(&self) -> bool {
        self.threshold > 0.0
    }

    /// Feed one level; returns true when the utterance is over.
    pub fn feed(&mut self, level: f64) -> bool {
        if !self.calibrated() {
            self.calib.push(level);
            if self.calib.len() >= CALIBRATION_SAMPLES {
                let min = self.calib.iter().copied().fold(f64::INFINITY, f64::min);
                self.threshold = f64::max(min * 2.0, MIN_THRESHOLD);
            }
            return false;
        }
        if level >= self.threshold {
            self.armed = true;
            self.silent = 0;
            return false;
        }
        if self.armed {
            self.silent += 1;
            return self.silent >= self.needed;
        }
        false
    }
}

/// Averages variable-size chunk levels into fixed 100 ms ticks.
#[derive(Debug, Clone)]
pub struct LevelAccumulator {
    pub samples_per_tick: usize,
    energy: f64,
    count: usize,
}

impl LevelAccumulator {
    pub fn new(samples_per_tick: usize) -> LevelAccumulator {
        LevelAccumulator {
            samples_per_tick,
            energy: 0.0,
            count: 0,
        }
    }

    /// Add a chunk's RMS `level` covering `n_samples`; returns the ticks completed.
    pub fn add(&mut self, level: f64, n_samples: usize) -> Vec<f64> {
        let mut out = Vec::new();
        self.energy += level * level * n_samples as f64;
        self.count += n_samples;
        while self.count >= self.samples_per_tick {
            let mean_sq = self.energy / self.count as f64;
            out.push(mean_sq.powf(0.5));
            self.energy = 0.0;
            self.count -= self.samples_per_tick;
            if self.count > 0 {
                // carry the remainder with the same energy density
                self.energy = mean_sq * self.count as f64;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_rounds_half_to_even() {
        assert_eq!(py_round(2.5), 2.0);
        assert_eq!(py_round(0.5), 0.0);
        assert_eq!(py_round(-2.5), -2.0);
        assert_eq!(py_round(3.5), 4.0);
    }

    #[test]
    fn the_detector_calibrates_before_it_fires() {
        let mut detector = SilenceDetector::new(0.3);
        for _ in 0..6 {
            assert!(!detector.feed(0.001));
        }
        assert!(detector.calibrated());
        assert!(!detector.feed(0.5));
        assert!(detector.armed);
        // Three silent ticks of 100 ms are needed for a 300 ms timeout.
        assert!(!detector.feed(0.0));
        assert!(!detector.feed(0.0));
        assert!(detector.feed(0.0));
    }

    #[test]
    fn the_accumulator_produces_fixed_ticks() {
        let mut acc = LevelAccumulator::new(1600);
        assert_eq!(acc.add(0.5, 1600).len(), 1);
        assert_eq!(acc.add(0.5, 1600).len(), 1);
        assert!(acc.add(0.5, 800).is_empty());
    }
}
