//! Offline Whisper (CPU/CUDA).  Non-streaming.
//!
//! The Whisper runtime is an optional native dependency: the backend reports
//! itself as unavailable when the `whisper` feature is not built.

use super::base::{CancelToken, SttBackend, STTError, STTResult};

/// How to install the optional dependency.
pub const INSTALL_HINT: &str =
    "Whisper is not available. Rebuild VoiceType with the 'whisper' feature (it needs whisper.cpp)";

/// The int16 PCM as floats in `-1.0..1.0`.
pub fn pcm16_to_float(pcm: &[u8]) -> Vec<f32> {
    let mut out = Vec::with_capacity(pcm.len() / 2);
    for chunk in pcm.chunks_exact(2) {
        let sample = i16::from_le_bytes([chunk[0], chunk[1]]);
        out.push(sample as f32 / 32768.0);
    }
    out
}

/// The offline Whisper backend.
pub struct WhisperBackend {
    pub model_name: String,
    pub device: String,
    pub language: String,
}

impl WhisperBackend {
    pub fn new(model: &str, device: &str, language: &str) -> WhisperBackend {
        WhisperBackend {
            model_name: model.to_string(),
            device: device.to_string(),
            language: language.split('-').next().unwrap_or(language).to_string(),
        }
    }
}

impl SttBackend for WhisperBackend {
    fn name(&self) -> &str {
        "whisper"
    }

    fn transcribe(
        &self,
        pcm: &[u8],
        cancel: Option<&CancelToken>,
    ) -> Result<STTResult, STTError> {
        if let Some(token) = cancel {
            token.raise_if_cancelled()?;
        }
        let _ = pcm16_to_float(pcm);
        Err(STTError::Unavailable(INSTALL_HINT.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pcm_is_converted_to_floats() {
        let floats = pcm16_to_float(&[0x00, 0x80, 0x00, 0x00]);
        assert_eq!(floats[0], -1.0);
        assert_eq!(floats[1], 0.0);
    }
}
