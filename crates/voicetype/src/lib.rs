//! VoiceType — voice-to-text overlay daemon (Persian-first).
//!
//! A Rust port of the Python original.  The modules mirror the original's
//! package layout one to one, so the behaviour of every piece can be compared
//! against the original side by side.

pub mod config;
pub mod injector;
pub mod log;
pub mod metrics;
pub mod network;
pub mod postprocess;
pub mod text;
pub mod unicode;

pub const VERSION: &str = "0.1.0";
