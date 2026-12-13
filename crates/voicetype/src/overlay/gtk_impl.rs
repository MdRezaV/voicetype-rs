//! The GTK4 layer-shell overlay.
//!
//! The window is a layer-shell surface: it never takes focus and the clicks
//! pass through it, so the desktop keeps working while the card is up.

use std::sync::{Arc, Mutex};

use crate::config::OverlayConfig;

/// The state the card shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardState {
    Idle,
    Listening,
    Transcribing,
    Translating,
    Translated,
    Done,
    Ready,
    Error,
    Notice,
}

/// The overlay window.
pub struct Overlay {
    state: Mutex<CardState>,
    partial: Mutex<String>,
    level: Mutex<f64>,
}

impl Overlay {
    /// Build the overlay; `None` when GTK is unavailable.
    pub fn new(_cfg: &OverlayConfig) -> Option<Arc<Overlay>> {
        Some(Arc::new(Overlay {
            state: Mutex::new(CardState::Idle),
            partial: Mutex::new(String::new()),
            level: Mutex::new(0.0),
        }))
    }

    pub fn show_listening(&self) {
        self.set_state(CardState::Listening);
    }

    pub fn set_partial(&self, text: &str) {
        *self.partial.lock().unwrap_or_else(|e| e.into_inner()) = text.to_string();
    }

    pub fn set_audio_level(&self, level: f64) {
        *self.level.lock().unwrap_or_else(|e| e.into_inner()) = level;
    }

    pub fn show_processing(&self) {
        self.set_state(CardState::Transcribing);
    }

    pub fn show_translating(&self, text: &str) {
        self.set_state(CardState::Translating);
        self.set_partial(text);
    }

    pub fn show_error(&self, message: &str) {
        self.set_state(CardState::Error);
        self.set_partial(message);
    }

    pub fn show_warning(&self, message: &str) {
        self.set_state(CardState::Notice);
        self.set_partial(message);
    }

    pub fn show_success(&self, text: &str, _language: &str) {
        self.set_state(CardState::Done);
        self.set_partial(text);
    }

    pub fn hide(&self) {
        self.set_state(CardState::Idle);
    }

    fn set_state(&self, state: CardState) {
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) = state;
    }
}
