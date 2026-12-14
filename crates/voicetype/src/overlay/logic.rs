//! The pure logic of the overlay.
//!
//! Everything here is a plain function of its arguments — the placement of
//! the card, the label it shows, the cue it plays.  Keeping them apart from
//! the GTK code makes them testable without a display server.

use std::collections::BTreeMap;

use crate::ui::easing::clamp;
use crate::ui::hud::{hud_label, HudState};

/// How much of a new level value is taken over at once.
pub const LEVEL_SMOOTHING: f64 = 0.35;

/// The overlay's modes and the HUD state each of them shows.
pub fn mode_to_state(mode: &str) -> Option<HudState> {
    match mode {
        "listening" => Some(HudState::Listening),
        "processing" => Some(HudState::Transcribing),
        "translating" => Some(HudState::Translating),
        "success" => Some(HudState::Translated),
        "error" => Some(HudState::Error),
        "warning" => Some(HudState::Notice),
        "hidden" => Some(HudState::Ready),
        _ => None,
    }
}

/// The layer-shell placement of the overlay window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anchors {
    /// The edges the surface is anchored to.
    pub edges: Vec<String>,
    /// The margin (in pixels) for each anchored edge.
    pub margins: BTreeMap<String, i64>,
}

/// Exponential smoothing for the level meter.
pub fn smooth(current: f64, target: f64, factor: f64) -> f64 {
    current + (target - current) * factor
}

/// Work out the layer-shell edges and margins for a placement.
///
/// `position` selects the vertical edge.  `"center"` used to be ignored
/// completely — it matched neither "top" nor "bottom", so the surface got no
/// vertical anchor at all and ended up wherever the compositor felt like
/// putting it.  It now anchors to the top edge with the configured offset,
/// like every other position.
///
/// `anchor_horizontal` selects the horizontal edge; `"center"` anchors to
/// neither side, which is how layer-shell centres a surface.
pub fn resolve_anchors(
    position: &str,
    anchor_horizontal: &str,
    offset_x: i64,
    offset_y: i64,
) -> Anchors {
    let mut edges: Vec<String> = Vec::new();
    let mut margins: BTreeMap<String, i64> = BTreeMap::new();

    let vertical = match position.trim().to_lowercase().as_str() {
        "top" | "center" => Some("top"),
        "bottom" => Some("bottom"),
        _ => None,
    };
    if let Some(edge) = vertical {
        edges.push(edge.to_string());
        margins.insert(edge.to_string(), offset_y.abs());
    }

    let horizontal = match anchor_horizontal.trim().to_lowercase().as_str() {
        "left" => Some("left"),
        "right" => Some("right"),
        _ => None,
    };
    if let Some(edge) = horizontal {
        edges.push(edge.to_string());
        margins.insert(edge.to_string(), offset_x.abs());
    }

    Anchors { edges, margins }
}

/// The status label the card shows for `mode`.
///
/// The labels are upper case: they are a whisper, not a headline.  The text
/// the card carries — the speech, the translation, a message — keeps the
/// case it was written in.
pub fn status_text_for(mode: &str) -> String {
    match mode_to_state(mode) {
        Some(state) => hud_label(state).to_string(),
        None => String::new(),
    }
}

/// The cue that belongs to a mode change (`None` when nothing happened).
///
/// * entering `listening` — the recording started
/// * leaving `listening` — the recording stopped
/// * entering `error` — something failed
///
/// The error cue wins over the stop cue: the recording did stop with the
/// error, but the failure is the more important information.
pub fn mode_sound(previous: &str, mode: &str) -> Option<String> {
    if mode == "error" {
        return Some("error".to_string());
    }
    if previous == "listening" && mode != "listening" {
        return Some("down".to_string());
    }
    if mode == "listening" && previous != "listening" {
        return Some("up".to_string());
    }
    None
}

/// The audio a frame feeds into the visualization.
///
/// With `overlay.show_audio_meter` off the microphone is ignored altogether:
/// the level is silence and no samples are handed over, so the bars stay
/// flat on the floor.
pub fn meter_audio(enabled: bool, level: f64, samples: &[f64]) -> (f64, Vec<f64>) {
    if !enabled {
        return (0.0, Vec::new());
    }
    (level, samples.to_vec())
}

/// Clamp a value the way the easing helpers do.
pub fn clamp_unit(value: f64) -> f64 {
    clamp(value, 0.0, 1.0)
}

/// A screen of the desktop, with the rectangle it covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screen {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Screen {
    /// Does the point fall on this screen?
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x as f64
            && x < (self.x + self.width) as f64
            && y >= self.y as f64
            && y < (self.y + self.height) as f64
    }
}

/// The screen a point of the desktop is on.
pub fn screen_at(screens: &[Screen], x: f64, y: f64) -> Option<&str> {
    screens
        .iter()
        .find(|s| s.contains(x, y))
        .map(|s| s.name.as_str())
}

/// How the card follows the mouse from screen to screen.
///
/// The card comes up on the screen the mouse is on.  After that it only moves
/// when the mouse stays on another screen for a while — a look over to the
/// other monitor and back does not make the card jump.
#[derive(Debug, Clone, Default)]
pub struct Follow {
    /// The screen the card is on.
    current: String,
    /// The screen the mouse is on.
    candidate: String,
    /// How many polls in a row the mouse has been on the candidate screen.
    count: u32,
    /// Whether the card has been placed since it came up.
    placed: bool,
}

impl Follow {
    pub fn new() -> Follow {
        Follow::default()
    }

    /// The card went off the screen: it is placed again the next time it shows.
    pub fn hidden(&mut self) {
        self.placed = false;
        self.count = 0;
    }

    /// The screen the card should be on now, or `None` when it stays.
    ///
    /// `mouse_screen` is the screen the mouse is on and `polls_to_wait` is how
    /// many polls the mouse has to stay there before the card follows it.
    pub fn update(&mut self, mouse_screen: &str, polls_to_wait: u32) -> Option<String> {
        if self.candidate == mouse_screen {
            self.count += 1;
        } else {
            self.candidate = mouse_screen.to_string();
            self.count = 1;
        }
        if !self.placed {
            // The card comes up on the screen of the mouse at once.
            self.placed = true;
        } else if self.count < polls_to_wait {
            // The mouse has to stay on the other screen for a while.
            return None;
        }
        if self.current == self.candidate {
            return None; // it is already there
        }
        self.current = self.candidate.clone();
        Some(self.current.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_vertical_edge_is_always_anchored() {
        assert_eq!(resolve_anchors("top", "center", 0, 12).edges, ["top"]);
        assert_eq!(resolve_anchors("bottom", "center", 0, 12).edges, ["bottom"]);
        // "center" used to be ignored entirely.
        assert_eq!(resolve_anchors("center", "center", 0, 12).edges, ["top"]);
        assert!(resolve_anchors("nonsense", "center", 0, 12)
            .edges
            .is_empty());
    }

    #[test]
    fn the_horizontal_edge_is_only_set_when_it_is_asked_for() {
        assert_eq!(resolve_anchors("top", "left", 5, 12).edges, ["top", "left"]);
        assert_eq!(
            resolve_anchors("top", "right", 5, 12).edges,
            ["top", "right"]
        );
        assert_eq!(resolve_anchors("top", "center", 5, 12).edges, ["top"]);
    }

    #[test]
    fn the_margins_are_absolute() {
        let anchors = resolve_anchors("bottom", "left", -5, -12);
        assert_eq!(anchors.margins.get("bottom"), Some(&12));
        assert_eq!(anchors.margins.get("left"), Some(&5));
    }

    #[test]
    fn the_labels_are_upper_case() {
        assert_eq!(status_text_for("listening"), "LISTENING");
        assert_eq!(status_text_for("hidden"), "READY");
        assert_eq!(status_text_for("nonsense"), "");
    }

    #[test]
    fn the_error_cue_wins_over_the_stop_cue() {
        assert_eq!(mode_sound("listening", "error"), Some("error".to_string()));
        assert_eq!(mode_sound("listening", "hidden"), Some("down".to_string()));
        assert_eq!(mode_sound("hidden", "listening"), Some("up".to_string()));
        assert_eq!(mode_sound("hidden", "hidden"), None);
    }

    #[test]
    fn the_meter_is_silent_when_it_is_switched_off() {
        assert_eq!(meter_audio(false, 0.5, &[0.1, 0.2]), (0.0, Vec::new()));
        assert_eq!(meter_audio(true, 0.5, &[0.1, 0.2]), (0.5, vec![0.1, 0.2]));
    }

    // ------------------------------------------------------ following the mouse

    #[test]
    fn the_card_comes_up_on_the_screen_of_the_mouse() {
        let mut follow = Follow::new();
        assert_eq!(follow.update("HDMI-A-2", 3), Some("HDMI-A-2".to_string()));
        // It stays there.
        assert_eq!(follow.update("HDMI-A-2", 3), None);
    }

    #[test]
    fn the_card_only_moves_when_the_mouse_stays() {
        let mut follow = Follow::new();
        follow.update("HDMI-A-2", 3);
        // The mouse looks over to the other screen and comes back: no move.
        assert_eq!(follow.update("HDMI-A-1", 3), None);
        assert_eq!(follow.update("HDMI-A-2", 3), None);
        // The mouse stays: the card follows.
        assert_eq!(follow.update("HDMI-A-1", 3), None);
        assert_eq!(follow.update("HDMI-A-1", 3), None);
        assert_eq!(follow.update("HDMI-A-1", 3), Some("HDMI-A-1".to_string()));
        // And it does not move again and again.
        assert_eq!(follow.update("HDMI-A-1", 3), None);
        assert_eq!(follow.update("HDMI-A-1", 3), None);
    }

    #[test]
    fn the_card_is_placed_again_when_it_comes_back() {
        let mut follow = Follow::new();
        follow.update("HDMI-A-2", 3);
        follow.hidden();
        // The mouse is on the other screen now: the card goes there at once.
        assert_eq!(follow.update("HDMI-A-1", 3), Some("HDMI-A-1".to_string()));
    }

    #[test]
    fn the_screen_of_a_point_is_found() {
        let screens = vec![
            Screen {
                name: "HDMI-A-2".into(),
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
            Screen {
                name: "HDMI-A-1".into(),
                x: 1920,
                y: 0,
                width: 2133,
                height: 1200,
            },
        ];
        assert_eq!(screen_at(&screens, 0.0, 0.0), Some("HDMI-A-2"));
        assert_eq!(screen_at(&screens, 1919.0, 100.0), Some("HDMI-A-2"));
        assert_eq!(screen_at(&screens, 1920.0, 100.0), Some("HDMI-A-1"));
        assert_eq!(screen_at(&screens, 4052.0, 1199.0), Some("HDMI-A-1"));
        // Below both screens there is nothing.
        assert_eq!(screen_at(&screens, 100.0, 1200.0), None);
    }
}
