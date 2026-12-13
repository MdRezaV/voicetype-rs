//! Desktop notifications for errors and status messages (`notify-send`).

use std::process::Command;

use crate::log::get_logger;

/// How long each kind of notification stays on screen (milliseconds).
pub const TIMEOUTS_MS: [(&str, u32); 3] = [("critical", 4000), ("normal", 3000), ("low", 2000)];

/// Sends desktop notifications through `notify-send`.
///
/// The urgency vocabulary mirrors the overlay's: a failure is `critical`,
/// a recoverable problem is `normal` and everything else is a quiet
/// `low` hint that does not steal focus.
#[derive(Debug, Clone)]
pub struct Notifier {
    available: bool,
}

impl Default for Notifier {
    fn default() -> Self {
        Notifier::new()
    }
}

impl Notifier {
    pub fn new() -> Notifier {
        Notifier {
            available: crate::injector::which("notify-send").is_some(),
        }
    }

    /// A notifier that never sends anything (used by the tests).
    pub fn disabled() -> Notifier {
        Notifier { available: false }
    }

    pub fn error(&self, message: &str) {
        self.send("critical", message);
    }

    pub fn warning(&self, message: &str) {
        self.send("normal", message);
    }

    pub fn info(&self, message: &str) {
        self.send("low", message);
    }

    pub fn success(&self, message: &str) {
        self.send("low", message);
    }

    fn send(&self, urgency: &str, message: &str) {
        if !self.available {
            return;
        }
        let timeout = TIMEOUTS_MS
            .iter()
            .find(|(name, _)| *name == urgency)
            .map(|(_, ms)| *ms)
            .unwrap_or(3000);
        let cmd = [
            "notify-send",
            "-a",
            "VoiceType",
            "-i",
            "audio-input-microphone",
            "-u",
            urgency,
            "-t",
            &timeout.to_string(),
            "--",
            "VoiceType",
            &message.chars().take(300).collect::<String>(),
        ];
        let result = Command::new(cmd[0])
            .args(&cmd[1..])
            .output();
        if let Err(e) = result {
            get_logger("notify").debug(&format!("notify-send failed: {e}"));
        }
    }
}
