//! Split long PCM into chunks for endpoints with a per-request length limit.

use super::base::{CancelToken, STTError, STTResult, SttBackend};
use crate::audio::{rms_level, SAMPLE_RATE, SAMPLE_WIDTH};

pub const MAX_CHUNK_SECONDS: f64 = 50.0;
pub const SEARCH_WINDOW_SECONDS: f64 = 5.0; // look for a quiet point within the last N seconds
pub const FRAME_SECONDS: f64 = 0.1;

/// Split at the quietest 100 ms frame near each boundary so words aren't cut mid-way.
pub fn split_pcm(pcm: &[u8], max_seconds: f64) -> Vec<&[u8]> {
    let max_bytes = (max_seconds * SAMPLE_RATE as f64) as usize * SAMPLE_WIDTH;
    if pcm.len() <= max_bytes {
        return vec![pcm];
    }
    let frame = (FRAME_SECONDS * SAMPLE_RATE as f64) as usize * SAMPLE_WIDTH;
    let window = (SEARCH_WINDOW_SECONDS / FRAME_SECONDS) as usize;
    let mut chunks: Vec<&[u8]> = Vec::new();
    let mut pos = 0usize;
    while pcm.len() - pos > max_bytes {
        let end = pos + max_bytes;
        let mut best_cut = end;
        let mut best_level = 2.0f64;
        for i in 0..window {
            let cut = end - i * frame;
            if cut < pos + frame {
                break;
            }
            let level = rms_level(&pcm[cut - frame..cut]);
            if level < best_level {
                best_level = level;
                best_cut = cut;
            }
        }
        chunks.push(&pcm[pos..best_cut]);
        pos = best_cut;
    }
    if pos < pcm.len() {
        chunks.push(&pcm[pos..]);
    }
    chunks
}

/// Transcribe each chunk and join the texts.  Raises only if *no* chunk produced text.
pub fn transcribe_chunked(
    backend: &dyn SttBackend,
    pcm: &[u8],
    cancel: Option<&CancelToken>,
) -> Result<STTResult, STTError> {
    let mut texts: Vec<String> = Vec::new();
    let mut last_unintelligible: Option<STTError> = None;
    for chunk in split_pcm(pcm, MAX_CHUNK_SECONDS) {
        if let Some(token) = cancel {
            token.raise_if_cancelled()?;
        }
        match backend.transcribe(chunk, cancel) {
            Ok(result) => {
                if !result.text.trim().is_empty() {
                    texts.push(result.text.trim().to_string());
                }
            }
            Err(e) => {
                if let STTError::Unintelligible(_) = e {
                    last_unintelligible = Some(e);
                    continue;
                }
                return Err(e);
            }
        }
    }
    if texts.is_empty() {
        if let Some(e) = last_unintelligible {
            return Err(e);
        }
        return Ok(STTResult::final_text(""));
    }
    Ok(STTResult::final_text(texts.join(" ")))
}

/// A helper for the "the audio was not understood" error.
pub fn unintelligible(detail: &str) -> STTError {
    STTError::Unintelligible(detail.to_string())
}

/// The marker type used by the backends that cannot be constructed.
pub type STTUnavailable = STTError;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_recording_is_one_chunk() {
        let pcm = vec![0u8; 1000];
        assert_eq!(split_pcm(&pcm, 50.0).len(), 1);
    }

    #[test]
    fn a_long_recording_is_split() {
        let pcm = vec![0u8; 16_000 * 2 * 120];
        let chunks = split_pcm(&pcm, 50.0);
        assert_eq!(chunks.len(), 3);
    }
}
