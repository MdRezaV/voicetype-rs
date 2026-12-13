//! Pause playing media while recording (pattern from hyprwhspr media_pauser) via `playerctl`.

use std::process::Command;
use std::sync::Mutex;

use crate::log::get_logger;

/// Pauses the players that were playing and resumes exactly those later.
#[derive(Debug, Default)]
pub struct MediaPauser {
    paused: Mutex<Vec<String>>,
}

impl MediaPauser {
    pub fn new() -> MediaPauser {
        MediaPauser {
            paused: Mutex::new(Vec::new()),
        }
    }

    fn run(cmd: &[&str]) -> Option<String> {
        let output = Command::new(cmd[0]).args(&cmd[1..]).output().ok()?;
        Some(String::from_utf8_lossy(&output.stdout).to_string())
    }

    /// Stop the players that are *playing*.
    pub fn pause(&self) {
        if crate::injector::which("playerctl").is_none() {
            return;
        }
        let mut paused = self.paused.lock().unwrap_or_else(|e| e.into_inner());
        if !paused.is_empty() {
            return;
        }
        let Some(players) = Self::run(&["playerctl", "-l"]) else {
            return;
        };
        for player in players.split_whitespace() {
            let Some(status) = Self::run(&["playerctl", "-p", player, "status"]) else {
                continue;
            };
            if status.trim() == "Playing" {
                let _ = Self::run(&["playerctl", "-p", player, "pause"]);
                paused.push(player.to_string());
            }
        }
    }

    /// Restart exactly the players that were paused.
    pub fn resume(&self) {
        let paused = {
            let mut guard = self.paused.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut *guard)
        };
        for player in paused {
            if Self::run(&["playerctl", "-p", &player, "play"]).is_none() {
                get_logger("media").debug(&format!("playerctl resume failed for {player}"));
            }
        }
    }
}
