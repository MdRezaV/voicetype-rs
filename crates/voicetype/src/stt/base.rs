//! STT backend interface, result type and error taxonomy.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// The transcript of an utterance.
#[derive(Debug, Clone, PartialEq)]
pub struct STTResult {
    pub text: String,
    pub is_final: bool,
    pub confidence: Option<f64>,
}

impl STTResult {
    pub fn final_text(text: impl Into<String>) -> STTResult {
        STTResult {
            text: text.into(),
            is_final: true,
            confidence: None,
        }
    }
}

/// The failure taxonomy of the speech recognition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum STTError {
    /// A network problem (the message is user-facing).
    Network(String),
    /// The service is rate-limiting the requests.
    RateLimit(String),
    /// The audio was processed but no words were recognised.
    Unintelligible(String),
    /// The backend cannot run at all (package or model missing).
    Unavailable(String),
    /// The transcription was cancelled.
    Cancelled(String),
    /// Any other failure.
    Other(String),
}

impl STTError {
    /// The message that is safe to show in the overlay.
    pub fn user_message(&self) -> &'static str {
        match self {
            STTError::Network(_) => "Network error — check your connection",
            STTError::RateLimit(_) => "Speech service is rate-limiting requests",
            STTError::Unintelligible(_) => "Could not understand the audio",
            STTError::Unavailable(_) => "Speech backend is not available",
            STTError::Cancelled(_) => "Cancelled",
            STTError::Other(_) => "Speech recognition failed",
        }
    }

    /// Whether the failure deserves a desktop notification.
    ///
    /// Most errors do; "nothing was said" does not — the overlay already says it.
    pub fn notify(&self) -> bool {
        !matches!(self, STTError::Unintelligible(_))
    }

    /// The detailed message (the one that goes into the log).
    pub fn detail(&self) -> &str {
        match self {
            STTError::Network(d)
            | STTError::RateLimit(d)
            | STTError::Unintelligible(d)
            | STTError::Unavailable(d)
            | STTError::Cancelled(d)
            | STTError::Other(d) => d,
        }
    }
}

impl std::fmt::Display for STTError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let detail = self.detail();
        if detail.is_empty() {
            f.write_str(self.user_message())
        } else {
            f.write_str(detail)
        }
    }
}

impl std::error::Error for STTError {}

/// A cooperative cancellation flag shared between the dispatcher and a transcription.
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    cancelled: Arc<AtomicBool>,
}

impl CancelToken {
    pub fn new() -> CancelToken {
        CancelToken::default()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// Return the cancellation error when the token was cancelled.
    pub fn raise_if_cancelled(&self) -> Result<(), STTError> {
        if self.is_cancelled() {
            Err(STTError::Cancelled(String::new()))
        } else {
            Ok(())
        }
    }
}

/// Incremental recognition for streaming backends.
pub trait StreamSession: Send {
    /// Feed audio; returns the current partial transcript (`""` if none).
    fn feed(&mut self, pcm: &[u8]) -> Result<String, STTError>;

    /// Flush and return the final transcript.
    fn finish(&mut self) -> Result<STTResult, STTError>;

    /// Stop background work without producing a result (cancel).
    fn abort(&mut self) {}
}

/// A speech recognition backend.
pub trait SttBackend: Send + Sync {
    /// The name of the backend (`google_free`, `vosk`, …).
    fn name(&self) -> &str;

    /// Whether the backend can transcribe while the audio is still coming in.
    fn streaming(&self) -> bool {
        false
    }

    /// Transcribe a whole utterance of 16 kHz mono int16 PCM.
    fn transcribe(
        &self,
        pcm: &[u8],
        cancel: Option<&CancelToken>,
    ) -> Result<STTResult, STTError>;

    /// Streaming backends return a session; others return `None`.
    fn open_stream(&self) -> Option<Box<dyn StreamSession>> {
        None
    }

    /// Release the resources of the backend.
    fn close(&self) {}
}
