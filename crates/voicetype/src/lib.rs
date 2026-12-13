//! VoiceType — voice-to-text overlay daemon (Persian-first).
//!
//! A Rust port of the Python original.  The modules mirror the original's
//! package layout one to one, so the behaviour of every piece can be compared
//! against the original side by side.

pub mod audio;
pub mod bench;
pub mod cli;
pub mod config;
pub mod doctor;
pub mod control;
pub mod daemon;
pub mod dispatcher;
pub mod hotkey;
pub mod injector;
pub mod log;
pub mod media;
pub mod metrics;
pub mod notify;
pub mod silence;
pub mod models;
pub mod network;
pub mod overlay;
pub mod postprocess;
pub mod stt;
pub mod text;
pub mod translate;
pub mod ui;
pub mod unicode;

pub const VERSION: &str = "0.1.0";
