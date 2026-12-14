//! What does the daemon hear?
//!
//! It captures the microphone the way the daemon does and prints the levels
//! of the 100 ms ticks, with the decision of the silence detector next to
//! them.  Nothing is injected anywhere: the microphone is only read.
use std::sync::{Arc, Mutex};

use voicetype::audio::{rms_level, Capture, PipeWireCapture, SAMPLE_RATE, SAMPLE_WIDTH};
use voicetype::silence::{AdaptiveSilenceDetector, LevelAccumulator};

fn main() {
    let detector = Arc::new(Mutex::new(AdaptiveSilenceDetector::new(3.0)));
    let accumulator = Arc::new(Mutex::new(LevelAccumulator::new(
        (0.1 * SAMPLE_RATE as f64) as usize,
    )));
    let on_chunk = {
        let detector = Arc::clone(&detector);
        let accumulator = Arc::clone(&accumulator);
        move |chunk: Vec<u8>| {
            let level = rms_level(&chunk);
            let ticks = {
                let mut accumulator = accumulator.lock().unwrap();
                accumulator.add(level, chunk.len() / SAMPLE_WIDTH)
            };
            for tick in ticks {
                let mut detector = detector.lock().unwrap();
                let fired = detector.feed(tick);
                println!(
                    "level {:>9.6}  floor {:>9.6}  threshold {:>9.6}  armed {:<5}  {}",
                    tick,
                    detector.floor,
                    detector.threshold,
                    detector.armed,
                    if fired { "the recording ends" } else { "" }
                );
            }
        }
    };
    let capture = PipeWireCapture::new(Arc::new(on_chunk), None, "", 1600, 60.0);
    let _ = capture.start();
    std::thread::sleep(std::time::Duration::from_secs(8));
    let _ = capture.stop();
}
