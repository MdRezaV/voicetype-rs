//! The speech recognition backends.

pub mod base;
pub mod chatgpt;
pub mod chunking;
pub mod gapgpt;
pub mod gapgpt_session;
pub mod google_cloud;
pub mod google_free;
pub mod login;
pub mod registry;
pub mod segmenting;
pub mod session;
pub mod vosk_backend;
pub mod whisper_backend;

pub use base::{CancelToken, STTError, STTResult, StreamSession, SttBackend};

/// Register the built-in providers (the original does this on import).
pub fn init() {
    registry::register_builtins();
}
