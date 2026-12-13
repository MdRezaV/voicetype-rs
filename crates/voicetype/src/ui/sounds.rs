//! Audible cues for the overlay: a short tone when recording starts, stops or fails.
//!
//! The cues are synthesised with the standard library only — a sine wave packed
//! into a WAV file — so VoiceType keeps its "no heavy dependencies" promise
//! (ADR-0001).  Playback is delegated to whichever command line player the
//! system happens to have; if none is installed, or the machine has no audio
//! device, the cue is silently dropped.

use std::io::Write;
use std::path::{Path, PathBuf};

/// Sample rate of the synthesised cues.
pub const SAMPLE_RATE: u32 = 44100;

/// The players we try, in order.  All of them read a WAV file.
pub const PLAYERS: [&str; 4] = ["pw-play", "paplay", "aplay", "ffplay"];

/// Peak amplitude of a cue.  It is a notification, not a soundtrack.
pub const AMPLITUDE: f64 = 0.45;

/// The fade applied to the start and the end of a tone, in milliseconds.
pub const FADE_MS: f64 = 4.0;

/// One cue: a frequency and the tones it is built from.
#[derive(Debug, Clone, PartialEq)]
pub struct ToneSpec {
    /// The frequency of every tone of the cue, in hertz.
    pub frequency: f64,
    /// The length of each tone, in milliseconds.
    pub durations_ms: Vec<u32>,
    /// The silence between two tones, in milliseconds.
    pub gap_ms: u32,
}

impl ToneSpec {
    /// The total length of the cue, the gaps included.
    pub fn duration_ms(&self) -> u32 {
        self.durations_ms.iter().sum::<u32>()
            + self.gap_ms * self.durations_ms.len().saturating_sub(1) as u32
    }
}

/// The three cues: recording started, recording stopped and something failed.
pub fn sounds() -> Vec<(&'static str, ToneSpec)> {
    vec![
        (
            "up",
            ToneSpec {
                frequency: 600.0,
                durations_ms: vec![150],
                gap_ms: 0,
            },
        ),
        (
            "down",
            ToneSpec {
                frequency: 400.0,
                durations_ms: vec![150],
                gap_ms: 0,
            },
        ),
        (
            "error",
            ToneSpec {
                frequency: 400.0,
                durations_ms: vec![145, 190],
                gap_ms: 5,
            },
        ),
    ]
}

/// One sine tone with a short fade at each end.
pub fn tone(frequency: f64, duration_ms: f64, sample_rate: u32) -> Vec<i16> {
    let count = std::cmp::max(1, (sample_rate as f64 * duration_ms / 1000.0) as usize);
    let fade = std::cmp::max(1, (sample_rate as f64 * FADE_MS / 1000.0) as usize);
    let mut samples = Vec::with_capacity(count);
    for index in 0..count {
        let mut envelope = 1.0;
        if index < fade {
            envelope = index as f64 / fade as f64;
        } else if index >= count - fade {
            envelope = f64::max(0.0, (count - index) as f64 / fade as f64);
        }
        let phase = 2.0 * std::f64::consts::PI * frequency * index as f64 / sample_rate as f64;
        let value = phase.sin() * envelope * AMPLITUDE;
        samples.push((value.clamp(-1.0, 1.0) * 32767.0) as i16);
    }
    samples
}

/// Render `spec` into the bytes of a mono 16-bit WAV file.
pub fn render_wav(spec: &ToneSpec, sample_rate: u32) -> Vec<u8> {
    let mut frames: Vec<i16> = Vec::new();
    for (index, duration_ms) in spec.durations_ms.iter().enumerate() {
        if index > 0 {
            let silence = (sample_rate as f64 * spec.gap_ms as f64 / 1000.0) as usize;
            frames.extend(std::iter::repeat_n(0i16, silence));
        }
        frames.extend(tone(spec.frequency, *duration_ms as f64, sample_rate));
    }
    wav_bytes(&frames, sample_rate)
}

/// The bytes of a mono 16-bit WAV file.
pub fn wav_bytes(frames: &[i16], sample_rate: u32) -> Vec<u8> {
    let data_len = (frames.len() * 2) as u32;
    let mut out: Vec<u8> = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes()); // byte rate
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for frame in frames {
        out.extend_from_slice(&frame.to_le_bytes());
    }
    out
}

/// Write `spec` to `path` as a WAV file and return the path.
pub fn write_wav(path: &Path, spec: &ToneSpec, sample_rate: u32) -> std::io::Result<PathBuf> {
    std::fs::write(path, render_wav(spec, sample_rate))?;
    Ok(path.to_path_buf())
}

/// Plays the overlay's cues with whichever command line player exists.
///
/// The player is deliberately dumb: it never raises.  A missing binary, a
/// missing audio device or a player that exits with an error only produces a
/// debug log line — a cue is a nicety, never a reason to disturb the daemon.
#[derive(Debug, Clone)]
pub struct SoundPlayer {
    pub enabled: bool,
    pub sample_rate: u32,
    pub directory: Option<PathBuf>,
}

impl Default for SoundPlayer {
    fn default() -> Self {
        SoundPlayer::new(false)
    }
}

impl SoundPlayer {
    pub fn new(enabled: bool) -> SoundPlayer {
        SoundPlayer {
            enabled,
            sample_rate: SAMPLE_RATE,
            directory: None,
        }
    }

    /// Play the cue called `name` ("up", "down" or "error").
    ///
    /// The cue is rendered and handed to the player on a background thread,
    /// so the caller — the GTK thread — is never blocked by it.
    pub fn play(&self, name: &str) {
        if !self.enabled {
            return;
        }
        let key = name.trim().to_lowercase();
        let Some((_, spec)) = sounds().into_iter().find(|(sound, _)| *sound == key) else {
            return;
        };
        let Some(player) = self.find_player() else {
            return;
        };
        let Some(path) = self.cue_file(&key, &spec) else {
            return;
        };
        let _ = std::thread::Builder::new()
            .name(format!("voicetype-sound-{key}"))
            .spawn(move || {
                let _ = std::process::Command::new(player)
                    .arg(&path)
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
            });
    }

    fn find_player(&self) -> Option<String> {
        PLAYERS.iter().find_map(|name| crate::injector::which(name))
    }

    fn cue_file(&self, name: &str, spec: &ToneSpec) -> Option<PathBuf> {
        let directory = match &self.directory {
            Some(dir) => {
                let _ = std::fs::create_dir_all(dir);
                dir.clone()
            }
            None => std::env::temp_dir().join(format!("voicetype-sounds-{name}")),
        };
        let path = directory.join(format!("{name}.wav"));
        if !path.exists() {
            let _ = write_wav(&path, spec, self.sample_rate);
        }
        Some(path)
    }
}

/// Write a WAV file (used by the tests).
pub fn write_wav_to(path: &Path, spec: &ToneSpec, sample_rate: u32) -> std::io::Result<()> {
    let mut file = std::fs::File::create(path)?;
    file.write_all(&render_wav(spec, sample_rate))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cue_length_is_the_sum_of_its_tones() {
        let spec = ToneSpec {
            frequency: 400.0,
            durations_ms: vec![145, 190],
            gap_ms: 5,
        };
        assert_eq!(spec.duration_ms(), 145 + 190 + 5);
    }

    #[test]
    fn the_wav_header_is_well_formed() {
        let spec = ToneSpec {
            frequency: 600.0,
            durations_ms: vec![10],
            gap_ms: 0,
        };
        let bytes = render_wav(&spec, SAMPLE_RATE);
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(&bytes[36..40], b"data");
    }
}
