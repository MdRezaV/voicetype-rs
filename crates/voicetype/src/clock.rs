//! The clock the animations run on.
//!
//! `Instant::now().elapsed()` is almost always zero: it measures the time
//! that passed since the instant it was taken, and the instant was taken a
//! moment ago.  The animations need the time since the *process* started, so
//! the base is taken once and kept.

use std::sync::OnceLock;
use std::time::Instant;

/// The seconds since the process started.
pub fn monotonic() -> f64 {
    static BASE: OnceLock<Instant> = OnceLock::new();
    BASE.get_or_init(Instant::now).elapsed().as_secs_f64()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_moves_forward() {
        let first = monotonic();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let second = monotonic();
        assert!(second > first, "{second} should be later than {first}");
        assert!(
            second < 5.0,
            "the clock should count the seconds of the process"
        );
    }
}
