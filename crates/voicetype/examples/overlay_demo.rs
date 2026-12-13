//! Shows the overlay card on the desktop — a picture of it.
//!
//! Run it with `cargo run -p voicetype --example overlay_demo`; the card
//! stays on screen for a few seconds, so a screenshot can be taken of it.

use std::time::Duration;

use voicetype::config::OverlayConfig;

fn main() {
    let cfg = OverlayConfig {
        enabled: true,
        ..OverlayConfig::default()
    };
    let overlay = voicetype::overlay::create_overlay(&cfg);
    overlay.show_listening();
    // The live preview: the words of the partial transcript fade in one by
    // one while the user talks.
    let words = ["سلام", "دنیا", "این", "یک", "آزمون", "است"];
    for index in 0..words.len() {
        let text = words[..=index].join(" ");
        overlay.set_partial(&text);
        std::thread::sleep(Duration::from_millis(320));
    }
    for step in 0..20 {
        overlay.set_audio_level(0.2 + 0.6 * ((step as f64) / 6.0).sin().abs());
        std::thread::sleep(Duration::from_millis(60));
    }
    overlay.show_success("Hello world, this is a test", "GERMAN");
    std::thread::sleep(Duration::from_secs(4));
    overlay.hide();
    std::thread::sleep(Duration::from_millis(500));
}
