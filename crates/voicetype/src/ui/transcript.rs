//! Word-by-word animation for the live transcript preview.
//!
//! The provider revises the partial transcript constantly: a word that was
//! `trans` becomes `transcript`.  Restarting the whole animation on every
//! keystroke makes the text unreadable at speech speed, so the animator diffs
//! the previous and the current word windows with a longest-common-subsequence
//! match: only genuinely new words animate in.

use crate::config::{
    resolve_font_family, resolve_font_size, OverlayConfig, DEFAULT_FONT, DEFAULT_FONT_SIZE,
};
use crate::text::{base_direction, LTR};
use crate::unicode::py_split;

use super::easing::{clamp, ease_in_out, ease_out_cubic, progress};

/// Validated settings for the live transcript shown above the overlay.
#[derive(Debug, Clone, PartialEq)]
pub struct TranscriptConfig {
    pub enabled: bool,
    pub word_limit: usize,
    pub idle_timeout_seconds: f64,
    /// The font the user configured: the family and the point size of the main text.
    pub font_family: String,
    pub font_size: f64,
    // Visual tuning is part of the overlay style, not user configuration.
    pub enter_seconds: f64,
    pub exit_seconds: f64,
    pub stagger_seconds: f64,
    pub offset_y: f64,
    pub rise_px: f64,
    pub max_width: f64,
}

impl Default for TranscriptConfig {
    fn default() -> Self {
        TranscriptConfig {
            enabled: true,
            word_limit: 4,
            idle_timeout_seconds: 1.40,
            font_family: DEFAULT_FONT.to_string(),
            font_size: DEFAULT_FONT_SIZE,
            enter_seconds: 0.20,
            exit_seconds: 0.20,
            stagger_seconds: 0.028,
            offset_y: 7.0,
            rise_px: 9.0,
            max_width: 320.0,
        }
    }
}

impl TranscriptConfig {
    /// Build from the overlay configuration.
    pub fn from_overlay_config(cfg: &OverlayConfig) -> TranscriptConfig {
        TranscriptConfig {
            enabled: cfg.show_transcript,
            word_limit: clamp(cfg.transcript_words as f64, 1.0, 12.0) as usize,
            font_family: resolve_font_family(Some(&cfg.font)),
            font_size: resolve_font_size(Some(cfg.font_size)),
            ..TranscriptConfig::default()
        }
    }
}

/// One word to paint for the current animation frame.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderWord {
    pub text: String,
    /// "previous" | "current"
    pub source: String,
    pub index: usize,
    pub alpha: f64,
    pub y_offset: f64,
    pub matched_from: Option<usize>,
    pub layout_progress: f64,
}

/// Everything the renderer needs for one frame.
#[derive(Debug, Clone, PartialEq)]
pub struct TranscriptFrame {
    pub previous_words: Vec<String>,
    pub current_words: Vec<String>,
    pub words: Vec<RenderWord>,
    /// The direction the words run in ("ltr" or "rtl").
    pub direction: String,
}

/// Duplicate-safe longest-common-subsequence matches for tiny word windows.
pub fn lcs_matches(previous: &[String], current: &[String]) -> Vec<(usize, usize)> {
    let rows = previous.len() + 1;
    let cols = current.len() + 1;
    let mut table = vec![vec![0usize; cols]; rows];
    for old_index in (0..previous.len()).rev() {
        for new_index in (0..current.len()).rev() {
            if previous[old_index] == current[new_index] {
                table[old_index][new_index] = table[old_index + 1][new_index + 1] + 1;
            } else {
                table[old_index][new_index] = std::cmp::max(
                    table[old_index + 1][new_index],
                    table[old_index][new_index + 1],
                );
            }
        }
    }
    let mut matches = Vec::new();
    let mut old_index = 0usize;
    let mut new_index = 0usize;
    while old_index < previous.len() && new_index < current.len() {
        if previous[old_index] == current[new_index] {
            matches.push((old_index, new_index));
            old_index += 1;
            new_index += 1;
        } else if table[old_index + 1][new_index] >= table[old_index][new_index + 1] {
            old_index += 1;
        } else {
            new_index += 1;
        }
    }
    matches
}

/// Latest-state transcript animation with no event queue.
pub struct TranscriptAnimator {
    pub config: TranscriptConfig,
    pub previous_words: Vec<String>,
    pub current_words: Vec<String>,
    pub matches: Vec<(usize, usize)>,
    pub direction: String,
    pub transition_started_at: f64,
    pub last_activity_at: f64,
    clock: Box<dyn Fn() -> f64>,
}

impl TranscriptAnimator {
    pub fn new(config: TranscriptConfig) -> TranscriptAnimator {
        TranscriptAnimator::with_clock(config, crate::clock::monotonic)
    }

    /// The animator with an injected clock.
    pub fn with_clock(
        config: TranscriptConfig,
        clock: impl Fn() -> f64 + 'static,
    ) -> TranscriptAnimator {
        let now = clock();
        TranscriptAnimator {
            config,
            previous_words: Vec::new(),
            current_words: Vec::new(),
            matches: Vec::new(),
            direction: LTR.to_string(),
            transition_started_at: now,
            last_activity_at: now,
            clock: Box::new(clock),
        }
    }

    fn extract_words(&self, text: &str) -> Vec<String> {
        let words: Vec<String> = py_split(text).into_iter().map(|s| s.to_string()).collect();
        let limit = self.config.word_limit;
        if words.len() > limit {
            words[words.len() - limit..].to_vec()
        } else {
            words
        }
    }

    /// Feed a new partial transcript.  Returns true when it changed.
    pub fn set_text(&mut self, text: &str) -> bool {
        let now = (self.clock)();
        self.set_text_at(text, now)
    }

    /// Feed a new partial transcript at the time `now`.
    pub fn set_text_at(&mut self, text: &str, now: f64) -> bool {
        let words = self.extract_words(text);
        // The direction belongs to the whole paragraph, not to the word window.
        if !text.is_empty() {
            self.direction = base_direction(text).to_string();
        }
        if !words.is_empty() {
            self.last_activity_at = now;
        }
        if words == self.current_words {
            return false;
        }
        // Realtime providers often revise only the unfinished final token
        // ("trans" -> "transcript"): preserve the transition and replace it.
        if !words.is_empty()
            && !self.current_words.is_empty()
            && words.len() == self.current_words.len()
            && words[..words.len() - 1] == self.current_words[..self.current_words.len() - 1]
        {
            self.current_words = words;
            return true;
        }
        self.begin_transition(words, now);
        true
    }

    /// Fade the transcript out.  Returns true when it changed.
    pub fn clear(&mut self) -> bool {
        let now = (self.clock)();
        self.clear_at(now)
    }

    /// Fade the transcript out at the time `now`.
    pub fn clear_at(&mut self, now: f64) -> bool {
        if self.current_words.is_empty() {
            return false;
        }
        self.begin_transition(Vec::new(), now);
        true
    }

    fn begin_transition(&mut self, words: Vec<String>, now: f64) {
        self.previous_words = std::mem::take(&mut self.current_words);
        self.current_words = words;
        self.matches = lcs_matches(&self.previous_words, &self.current_words);
        self.transition_started_at = now;
    }

    fn expire_if_idle(&mut self, now: f64) {
        let timeout = self.config.idle_timeout_seconds;
        if timeout > 0.0
            && !self.current_words.is_empty()
            && (now - self.last_activity_at) >= timeout
        {
            self.begin_transition(Vec::new(), now);
        }
    }

    /// Compute the words to paint for this frame.
    pub fn frame(&mut self) -> TranscriptFrame {
        let now = (self.clock)();
        self.frame_at(now)
    }

    /// Compute the words to paint for this frame at the time `now`.
    pub fn frame_at(&mut self, now: f64) -> TranscriptFrame {
        self.expire_if_idle(now);
        if !self.config.enabled {
            return TranscriptFrame {
                previous_words: Vec::new(),
                current_words: Vec::new(),
                words: Vec::new(),
                direction: self.direction.clone(),
            };
        }
        let elapsed = f64::max(0.0, now - self.transition_started_at);
        let mut stable_by_new: Vec<Option<usize>> = vec![None; self.current_words.len()];
        let mut stable_old: Vec<bool> = vec![false; self.previous_words.len()];
        for (old_index, new_index) in &self.matches {
            if *new_index < stable_by_new.len() {
                stable_by_new[*new_index] = Some(*old_index);
            }
            if *old_index < stable_old.len() {
                stable_old[*old_index] = true;
            }
        }
        let mut rendered: Vec<RenderWord> = Vec::new();

        // Removed words leave first, rising away from the overlay.
        for (old_index, word) in self.previous_words.iter().enumerate() {
            if stable_old[old_index] {
                continue;
            }
            let reverse_index = self.previous_words.len() - 1 - old_index;
            let delay = reverse_index as f64 * self.config.stagger_seconds * 0.55;
            let exit_progress = ease_in_out(progress(elapsed, self.config.exit_seconds, delay));
            rendered.push(RenderWord {
                text: word.clone(),
                source: "previous".into(),
                index: old_index,
                alpha: 1.0 - exit_progress,
                y_offset: -self.config.rise_px * exit_progress,
                matched_from: None,
                layout_progress: 1.0,
            });
        }

        for (new_index, word) in self.current_words.iter().enumerate() {
            if let Some(matched_from) = stable_by_new[new_index] {
                // A word that survived the diff slides to its new position.
                let layout_progress =
                    ease_out_cubic(progress(elapsed, self.config.enter_seconds, 0.0));
                rendered.push(RenderWord {
                    text: word.clone(),
                    source: "current".into(),
                    index: new_index,
                    alpha: 1.0,
                    y_offset: 0.0,
                    matched_from: Some(matched_from),
                    layout_progress,
                });
                continue;
            }
            let delay = new_index as f64 * self.config.stagger_seconds;
            let enter_progress =
                ease_out_cubic(progress(elapsed, self.config.enter_seconds, delay));
            rendered.push(RenderWord {
                text: word.clone(),
                source: "current".into(),
                index: new_index,
                alpha: enter_progress,
                y_offset: self.config.rise_px * (1.0 - enter_progress),
                matched_from: None,
                layout_progress: 1.0,
            });
        }

        TranscriptFrame {
            previous_words: self.previous_words.clone(),
            current_words: self.current_words.clone(),
            words: rendered,
            direction: self.direction.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lcs_finds_the_common_words() {
        let previous = vec!["a".to_string(), "b".to_string()];
        let current = vec!["b".to_string(), "c".to_string()];
        assert_eq!(lcs_matches(&previous, &current), vec![(1, 0)]);
    }

    #[test]
    fn a_revised_token_does_not_restart_the_animation() {
        let mut animator = TranscriptAnimator::with_clock(TranscriptConfig::default(), || 0.0);
        assert!(animator.set_text_at("hello trans", 0.0));
        assert!(animator.set_text_at("hello transcript", 0.1));
        assert_eq!(animator.previous_words, Vec::<String>::new());
    }

    #[test]
    fn a_new_sentence_starts_a_transition() {
        let mut animator = TranscriptAnimator::with_clock(TranscriptConfig::default(), || 0.0);
        animator.set_text_at("hello", 0.0);
        animator.set_text_at("hello world", 0.1);
        assert_eq!(animator.previous_words, vec!["hello".to_string()]);
    }
}
