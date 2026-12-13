//! The VoiceType UI layer: theme tokens, animation primitives and the floating HUD.
//!
//! Everything in this module is usable without GTK: the toolkit is loaded
//! lazily by [`crate::overlay`], and the HUD only ever *uses* a drawing
//! context handed to it by the caller.

pub mod animations;
pub mod easing;
pub mod hud;
pub mod sounds;
pub mod theme;
pub mod transcript;
