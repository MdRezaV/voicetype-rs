//! Text direction helpers.
//!
//! The overlay draws the live transcript one word at a time, so it has to know
//! which way the words run: a Persian or Arabic sentence is laid out from the
//! right, an English one from the left.
//!
//! The rule is the one the Unicode bidirectional algorithm uses for a paragraph
//! (UAX #9, rules P2 and P3): the direction of the first *strongly* directional
//! character wins.  Weak and neutral characters — digits, punctuation, spaces —
//! are skipped, so "123" stays left-to-right and "سلام" goes right-to-left.

use crate::unicode::{is_bidi_ltr, is_bidi_rtl};

/// The two horizontal writing directions.
pub const LTR: &str = "ltr";
pub const RTL: &str = "rtl";

/// The direction of the first strongly directional character in `text`.
///
/// `None` when the text holds no strong character at all — only digits,
/// punctuation or spaces, whose direction depends on their surroundings.
pub fn first_strong_direction(text: &str) -> Option<&'static str> {
    for c in text.chars() {
        if is_bidi_rtl(c) {
            return Some(RTL);
        }
        if is_bidi_ltr(c) {
            return Some(LTR);
        }
    }
    None
}

/// The paragraph direction of `text`.
///
/// `ltr` when the text has no strong character: that is the fallback the
/// bidirectional algorithm uses as well.
pub fn base_direction(text: &str) -> &'static str {
    first_strong_direction(text).unwrap_or(LTR)
}

/// True when `text` runs from right to left.
pub fn is_rtl(text: &str) -> bool {
    base_direction(text) == RTL
}

/// The direction of a single word.
///
/// A word without a strong character — a number, a punctuation mark —
/// inherits `fallback`, which is the direction of the paragraph it sits in.
pub fn word_direction(word: &str, fallback: &'static str) -> &'static str {
    first_strong_direction(word).unwrap_or(fallback)
}

/// The direction of every word of a list (see [`word_direction`]).
pub fn word_directions<'a>(words: &[&'a str], fallback: &'static str) -> Vec<&'static str> {
    words.iter().map(|w| word_direction(w, fallback)).collect()
}
