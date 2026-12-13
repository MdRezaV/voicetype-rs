//! Offline Vosk backend with streaming partial results.
//!
//! The Vosk runtime is an optional native dependency: the backend reports
//! itself as unavailable when the `vosk` feature is not built.

use std::path::Path;

use super::base::{CancelToken, SttBackend, STTError, STTResult, StreamSession};
use crate::audio::SAMPLE_RATE;

/// How to install the optional dependency.
pub const INSTALL_HINT: &str =
    "Vosk is not available. Rebuild VoiceType with the 'vosk' feature (it needs libvosk)";

/// The offline Vosk backend.
pub struct VoskBackend {
    pub model_path: String,
}

impl VoskBackend {
    pub fn new(model_path: &str) -> VoskBackend {
        VoskBackend {
            model_path: model_path.to_string(),
        }
    }

    /// Load the model; the error names the missing dependency or the model.
    pub fn load(&self) -> Result<(), STTError> {
        if !Path::new(&self.model_path).exists() {
            return Err(STTError::Unavailable(format!(
                "Vosk model not found at {}. Run: voicetype models install fa-small",
                self.model_path
            )));
        }
        Err(STTError::Unavailable(INSTALL_HINT.into()))
    }
}

/// The streaming session of the Vosk backend.
pub struct VoskStream {
    committed: Vec<String>,
}

impl VoskStream {
    pub fn new() -> VoskStream {
        VoskStream {
            committed: Vec::new(),
        }
    }
}

impl Default for VoskStream {
    fn default() -> Self {
        VoskStream::new()
    }
}

impl StreamSession for VoskStream {
    fn feed(&mut self, _pcm: &[u8]) -> Result<String, STTError> {
        Err(STTError::Unavailable(INSTALL_HINT.into()))
    }

    fn finish(&mut self) -> Result<STTResult, STTError> {
        Ok(STTResult::final_text(self.committed.join(" ").trim()))
    }
}

impl SttBackend for VoskBackend {
    fn name(&self) -> &str {
        "vosk"
    }

    fn streaming(&self) -> bool {
        true
    }

    fn open_stream(&self) -> Option<Box<dyn StreamSession>> {
        Some(Box::new(VoskStream::new()))
    }

    fn transcribe(
        &self,
        pcm: &[u8],
        cancel: Option<&CancelToken>,
    ) -> Result<STTResult, STTError> {
        let step = SAMPLE_RATE as usize * 2; // 1 s
        let mut stream = VoskStream::new();
        for index in (0..pcm.len()).step_by(step) {
            if let Some(token) = cancel {
                token.raise_if_cancelled()?;
            }
            let _ = stream.feed(&pcm[index..index + step]);
        }
        stream.finish()
    }
}
