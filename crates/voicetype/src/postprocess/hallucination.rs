//! Drop typical ASR junk outputs (pattern from hyprwhspr hallucination.py).

use crate::unicode::{is_space, is_word};

/// The strings an ASR engine produces when it hears nothing.
const JUNK: [&str; 14] = [
    // Whisper on silence / music
    "thanks for watching",
    "thank you for watching",
    "thank you",
    "thanks",
    "you",
    "bye",
    "subtitles by the amara.org community",
    "[music]",
    "[blank_audio]",
    "(music)",
    // Persian equivalents
    "ممنون که تماشا کردید",
    "از تماشای شما متشکرم",
    "زیرنویس از جامعه amara.org",
    "موسیقی",
];

/// `^[\W_]*$` — the text holds nothing but punctuation.
fn only_punctuation(text: &str) -> bool {
    text.chars()
        .all(|c| !is_word(c) || c == '_')
}

/// `^(.{1,12}?)(?:\s*\1){5,}$` — the same short phrase, over and over.
fn is_repetition(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    for len in 1..=12usize {
        if len > chars.len() {
            break;
        }
        let unit = &chars[0..len];
        // `.` does not match a newline.
        if unit.contains(&'\n') {
            continue;
        }
        let mut pos = len;
        let mut iterations = 0usize;
        loop {
            // `\s*` is greedy but may give characters back.
            let mut ws = pos;
            while ws < chars.len() && is_space(chars[ws]) {
                ws += 1;
            }
            let mut found = None;
            let mut k = ws;
            loop {
                if k + unit.len() <= chars.len() && chars[k..k + unit.len()] == *unit {
                    found = Some(k);
                    break;
                }
                if k == pos {
                    break;
                }
                k -= 1;
            }
            let Some(k) = found else { break };
            pos = k + unit.len();
            iterations += 1;
            if iterations >= 5 && at_end(&chars, pos) {
                return true;
            }
            if pos >= chars.len() {
                break;
            }
        }
        if iterations >= 5 && at_end(&chars, pos) {
            return true;
        }
    }
    false
}

/// Python's `$`: the end of the string or just before a final newline.
fn at_end(chars: &[char], pos: usize) -> bool {
    pos == chars.len() || (pos + 1 == chars.len() && chars[pos] == '\n')
}

/// True when the text is one of the known junk outputs.
pub fn is_hallucination(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() || only_punctuation(t) {
        return true;
    }
    let lowered = t.to_lowercase();
    let low = lowered.trim_matches(|c| {
        matches!(c, ' ' | '.' | '!' | '،' | '؟' | '?' | '…')
    });
    if JUNK.contains(&low) {
        return true;
    }
    is_repetition(low)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_punctuation_are_junk() {
        assert!(is_hallucination(""));
        assert!(is_hallucination("   "));
        assert!(is_hallucination("..."));
        assert!(is_hallucination("___"));
    }

    #[test]
    fn known_junk_strings_are_dropped() {
        assert!(is_hallucination("Thanks for watching"));
        assert!(is_hallucination("[Music]"));
        assert!(is_hallucination("ممنون که تماشا کردید"));
    }

    #[test]
    fn a_repeated_phrase_is_junk() {
        assert!(is_hallucination("abcabcabcabcabcabc"));
        assert!(!is_hallucination("abcabcabcabcabc"));
    }

    #[test]
    fn a_real_sentence_is_kept() {
        assert!(!is_hallucination("سلام دنیا"));
    }
}
