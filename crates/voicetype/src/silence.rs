//! Adaptive silence detection (pattern from hyprwhspr app/silence.py).
//!
//! * Calibrates the noise floor from the first ~0.6 s of audio.
//! * Only counts silence *after* speech was heard ("armed"), so it can't fire while the
//!   user is still composing the first sentence.
//!
//! Two detectors live here:
//!
//! * [`SilenceDetector`] is the algorithm of the Python original, kept verbatim so the
//!   conformance harness can still compare it with the original.
//! * [`AdaptiveSilenceDetector`] is what the daemon uses: it follows the noise floor of
//!   the room instead of trusting the first half second, and it judges the silence
//!   against the speech it has just heard.  See `PORT_NOTES.md`.

use std::collections::VecDeque;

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

/// The median of a set of levels; the average of the two middle ones when the
/// count is even (like Python's `statistics.median`).
pub fn median(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted: Vec<f64> = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[mid]
    } else {
        (sorted[mid - 1] + sorted[mid]) / 2.0
    }
}

/// How many quiet ticks the noise floor window keeps (5 s).
pub const FLOOR_WINDOW: usize = 50;
/// The window must hold this many ticks before it is trusted.
pub const MIN_FLOOR_SAMPLES: usize = 10;
/// How much louder than the noise floor a tick has to be to count as speech.
pub const SPEECH_FACTOR: f64 = 1.8;
/// A tick below this share of the speech peak counts as silence.
pub const SILENCE_RATIO: f64 = 0.15;
/// The silence sits this far below the speech threshold.
pub const GREY: f64 = 0.8;
/// Consecutive loud ticks before we believe that the user started speaking.
pub const ARM_TICKS: i64 = 2;

/// The silence detector of the daemon.
///
/// Unlike [`SilenceDetector`] it does not trust the first half second of the recording
/// forever: the noise floor follows the room (the median of the last five seconds of
/// quiet ticks), and the silence after the speech is judged against the speech itself.
/// That way the recording also ends when the room gets louder while the user talks, and
/// a single bang in the room no longer ends the recording on its own.
#[derive(Debug, Clone)]
pub struct AdaptiveSilenceDetector {
    pub timeout_seconds: f64,
    pub poll_interval: f64,
    pub fixed_threshold: f64,
    /// The current speech/silence boundary.
    pub threshold: f64,
    /// The current noise floor estimate.
    pub floor: f64,
    pub armed: bool,
    needed: i64,
    calib: Vec<f64>,
    window: VecDeque<f64>,
    loud_run: i64,
    speech_ref: f64,
    silent: i64,
}

impl AdaptiveSilenceDetector {
    pub fn new(timeout_seconds: f64) -> AdaptiveSilenceDetector {
        AdaptiveSilenceDetector::with_options(timeout_seconds, 0.1, 0.0)
    }

    pub fn with_options(
        timeout_seconds: f64,
        poll_interval: f64,
        fixed_threshold: f64,
    ) -> AdaptiveSilenceDetector {
        AdaptiveSilenceDetector {
            timeout_seconds,
            poll_interval,
            fixed_threshold,
            threshold: 0.0,
            floor: 0.0,
            armed: false,
            needed: std::cmp::max(1, py_round(timeout_seconds / poll_interval) as i64),
            calib: Vec::new(),
            window: VecDeque::new(),
            loud_run: 0,
            speech_ref: 0.0,
            silent: 0,
        }
    }

    /// True once the noise floor is known.
    pub fn calibrated(&self) -> bool {
        self.threshold > 0.0
    }

    /// The level under which the recording is considered silent.
    pub fn silence_bar(&self) -> f64 {
        f64::max(self.threshold * GREY, self.speech_ref * SILENCE_RATIO)
    }

    /// Feed one level; returns true when the utterance is over.
    pub fn feed(&mut self, level: f64) -> bool {
        if self.fixed_threshold > 0.0 {
            self.threshold = self.fixed_threshold;
        } else if self.threshold <= 0.0 {
            // The calibration: the first ticks tell us how loud the room is.  A tick of
            // exactly zero is a mute, not a measurement, so it does not count.
            if level > 0.0 {
                self.calib.push(level);
            }
            if self.calib.len() >= CALIBRATION_SAMPLES {
                let loud = median(&self.calib);
                let quiet = self.calib.iter().copied().fold(f64::INFINITY, f64::min);
                // A loud and uneven calibration means the user was already talking:
                // then the quietest tick is the better guess for the noise floor.
                self.floor = if loud > quiet * 1.5 { quiet } else { loud };
                self.threshold = f64::max(self.floor * SPEECH_FACTOR, MIN_THRESHOLD);
                self.window.clear();
            }
            return false;
        }

        let loud = level >= self.threshold;
        if loud {
            self.loud_run += 1;
            self.speech_ref = f64::max(self.speech_ref * 0.99, level);
        } else {
            self.loud_run = 0;
            if level > 0.0 {
                self.window.push_back(level);
                while self.window.len() > FLOOR_WINDOW {
                    self.window.pop_front();
                }
            }
            if self.window.len() >= MIN_FLOOR_SAMPLES {
                self.floor = median(&self.window.iter().copied().collect::<Vec<_>>());
                self.threshold = f64::max(self.floor * SPEECH_FACTOR, MIN_THRESHOLD);
            }
        }

        if !self.armed && self.loud_run >= ARM_TICKS {
            self.armed = true;
        }
        if self.armed {
            if level < self.silence_bar() {
                self.silent += 1;
                if self.silent >= self.needed {
                    return true;
                }
            } else {
                self.silent = 0;
            }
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

    /// The room: quiet, with a little wobble, like a real microphone.
    fn room(ticks: usize, level: f64) -> Vec<f64> {
        (0..ticks)
            .map(|i| level * if i % 3 == 0 { 1.4 } else { 0.9 })
            .collect()
    }

    /// Feed the levels and return the tick where the detector gave up.
    fn fires_at(levels: &[f64], timeout: f64) -> Option<usize> {
        let mut detector = AdaptiveSilenceDetector::new(timeout);
        levels.iter().position(|l| detector.feed(*l))
    }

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

    // --------------------------------------------------------- the adaptive detector

    #[test]
    fn the_adaptive_detector_waits_for_the_speech() {
        // A quiet room and nothing else: the recording must not end on its own.
        assert_eq!(fires_at(&room(100, 0.0017), 3.0), None);
    }

    #[test]
    fn the_adaptive_detector_ends_the_recording_after_the_silence() {
        let mut levels = room(10, 0.0017);
        levels.extend(room(30, 0.08)); // the user talks
        levels.extend(room(80, 0.0017)); // and then stops
        let fired = fires_at(&levels, 3.0).expect("the recording ends");
        // The speech ends at tick 39, so the silence has to last 30 ticks.
        assert!(
            (69..=71).contains(&fired),
            "it stopped at the wrong time: {fired}"
        );
    }

    #[test]
    fn the_adaptive_detector_follows_a_louder_room() {
        // The room gets louder while the user talks: the old detector never sees the
        // silence again, the adaptive one does.
        let mut levels = room(10, 0.0017);
        levels.extend(room(30, 0.08));
        levels.extend(room(80, 0.006)); // the fan starts
        let fired = fires_at(&levels, 3.0).expect("the recording ends");
        assert!(
            (69..=71).contains(&fired),
            "it stopped at the wrong time: {fired}"
        );

        let mut old = SilenceDetector::new(3.0);
        assert!(
            !levels.iter().any(|l| old.feed(*l)),
            "the old detector should not see the silence here"
        );
    }

    #[test]
    fn a_single_bang_does_not_end_the_recording() {
        let mut levels = room(60, 0.0017);
        levels[10] = 0.5; // somebody drops a pen
        assert_eq!(fires_at(&levels, 3.0), None);
    }

    #[test]
    fn a_pause_in_the_middle_does_not_end_the_recording() {
        let mut levels = room(10, 0.0017);
        levels.extend(room(30, 0.08));
        levels.extend(room(20, 0.0017)); // a two second pause
        levels.extend(room(30, 0.08));
        levels.extend(room(80, 0.0017));
        let fired = fires_at(&levels, 3.0).expect("the recording ends");
        // The second pause is shorter than the timeout, so the speech continues.
        assert!(fired >= 110, "it stopped during the pause: {fired}");
    }

    #[test]
    fn the_adaptive_detector_ignores_a_muted_microphone() {
        // A tick of zero is a mute, not a measurement: it must not lower the floor.
        let mut levels = room(10, 0.0017);
        levels[3] = 0.0;
        levels.extend(room(30, 0.08));
        levels.extend(room(80, 0.0017));
        let fired = fires_at(&levels, 3.0).expect("the recording ends");
        assert!(
            (69..=71).contains(&fired),
            "it stopped at the wrong time: {fired}"
        );
    }
}
