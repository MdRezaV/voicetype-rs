//! An end-to-end check of the ChatGPT backend.
//!
//! It transcribes a file of raw PCM (16 kHz, mono, 16 bits) with the
//! session of the user and prints the transcript.  It needs a signed-in
//! ChatGPT account, so it is not part of the test suite — it is a tool.
//!
//! Usage:  cargo run -p voicetype --example chatgpt_check -- recording.pcm

use std::time::Duration;

use voicetype::stt::base::SttBackend;
use voicetype::stt::chatgpt::ChatGptBackend;

fn main() {
    let path = match std::env::args().nth(1) {
        Some(path) => path,
        None => {
            eprintln!("usage: chatgpt_check <recording.pcm>");
            std::process::exit(2);
        }
    };
    let pcm = match std::fs::read(&path) {
        Ok(pcm) => pcm,
        Err(e) => {
            eprintln!("the recording could not be read: {e}");
            std::process::exit(2);
        }
    };
    println!("{} bytes of audio", pcm.len());
    let backend = ChatGptBackend::new("fa", 90.0);
    let start = std::time::Instant::now();
    match backend.transcribe(&pcm, None) {
        Ok(result) => {
            println!("transcript: {}", result.text);
            println!("took {:?}", start.elapsed());
        }
        Err(e) => {
            eprintln!("the transcription failed: {e}");
            eprintln!("detail: {}", e.detail());
            std::process::exit(1);
        }
    }
    let _ = Duration::from_secs(1);
}
