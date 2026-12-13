//! Composable post-processing pipeline: strip → filter → replace → terms → ZWNJ → digits →
//! punctuation → capitalize → auto-punctuate.  Every stage is toggled by the configuration.

use crate::config::{ConfigError, PostprocessConfig};
use crate::unicode::{is_alpha, is_digit, py_rstrip, py_strip};

use super::commands::match_command;
use super::hallucination::is_hallucination;
use super::persian::{convert_digits, normalize_zwnj, persian_punctuation};
use super::replacements::{apply_replacements, compile_replacements, ReplacementRule};
use super::terms::apply_terms;

/// The characters a sentence may end with.
pub const SENTENCE_END: [char; 15] = [
    '.', '!', '?', '؟', '…', ':', '؛', ';', '،', ',', ')', '"', '\'', '»', '”',
];

/// Upper-case the first letter of the text (ASCII only).
pub fn capitalize_first(text: &str) -> String {
    for (i, ch) in text.char_indices() {
        if is_alpha(ch) {
            if ch.is_ascii() {
                let mut out = String::with_capacity(text.len());
                out.push_str(&text[..i]);
                out.push(ch.to_ascii_uppercase());
                out.push_str(&text[i + ch.len_utf8()..]);
                return out;
            }
            return text.to_string();
        }
        if is_digit(ch) {
            return text.to_string();
        }
    }
    text.to_string()
}

/// Put a full stop at the end of the text, unless it ends with one already.
pub fn auto_punctuate(text: &str) -> String {
    if text.ends_with('\n') {
        return text.to_string();
    }
    let t = py_rstrip(text);
    if t.is_empty() || t.chars().last().is_some_and(|c| SENTENCE_END.contains(&c)) {
        return text.to_string();
    }
    format!("{t}.")
}

/// The post-processing pipeline.
#[derive(Clone)]
pub struct Pipeline {
    cfg: PostprocessConfig,
    rules: Vec<ReplacementRule>,
    stage_names: Vec<&'static str>,
}

impl Pipeline {
    /// Build the pipeline described by `cfg`.
    pub fn new(cfg: PostprocessConfig) -> Result<Pipeline, ConfigError> {
        let rules = compile_replacements(&cfg.custom_replacements)?;
        let mut stage_names: Vec<&'static str> = vec!["strip"];
        if cfg.filter_hallucinations {
            stage_names.push("hallucination");
        }
        if !rules.is_empty() {
            stage_names.push("replacements");
        }
        if cfg.english_terms {
            stage_names.push("terms");
        }
        if cfg.normalize_zwnj {
            stage_names.push("zwnj");
        }
        if cfg.digits != "keep" {
            stage_names.push("digits");
        }
        if cfg.persian_punctuation {
            stage_names.push("fa_punct");
        }
        if cfg.capitalize_first {
            stage_names.push("capitalize");
        }
        if cfg.auto_punctuate {
            stage_names.push("auto_punct");
        }
        Ok(Pipeline {
            cfg,
            rules,
            stage_names,
        })
    }

    /// The configuration the pipeline was built from.
    pub fn config(&self) -> &PostprocessConfig {
        &self.cfg
    }

    /// The names of the stages, in order.
    pub fn stage_names(&self) -> &[&'static str] {
        &self.stage_names
    }

    /// Run the pipeline; an empty result means "inject nothing".
    pub fn apply(&self, text: &str) -> Result<String, String> {
        let mut text = py_strip(text).to_string();
        if self.cfg.voice_commands {
            if let Some(cmd) = match_command(&text) {
                return Ok(cmd.to_string());
            }
        }
        for name in &self.stage_names {
            if text.is_empty() {
                break;
            }
            text = match *name {
                "strip" => py_strip(&text).to_string(),
                "hallucination" => {
                    if is_hallucination(&text) {
                        String::new()
                    } else {
                        text
                    }
                }
                "replacements" => apply_replacements(&text, &self.rules)?,
                "terms" => apply_terms(&text),
                "zwnj" => normalize_zwnj(&text),
                "digits" => convert_digits(&text, &self.cfg.digits),
                "fa_punct" => persian_punctuation(&text),
                "capitalize" => capitalize_first(&text),
                "auto_punct" => {
                    if py_strip(&text).is_empty() {
                        text
                    } else {
                        auto_punctuate(&text)
                    }
                }
                _ => text,
            };
        }
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_pipeline_normalises_persian() {
        let pipeline = Pipeline::new(PostprocessConfig::default()).unwrap();
        assert_eq!(
            pipeline.apply("من با پایتون کار می کنم").unwrap(),
            "من با Python کار می‌کنم."
        );
    }

    #[test]
    fn a_hallucination_becomes_empty() {
        let pipeline = Pipeline::new(PostprocessConfig::default()).unwrap();
        assert_eq!(pipeline.apply("Thanks for watching").unwrap(), "");
    }

    #[test]
    fn capitalize_first_leaves_non_ascii_alone() {
        assert_eq!(capitalize_first("سلام"), "سلام");
        assert_eq!(capitalize_first("hello"), "Hello");
        assert_eq!(capitalize_first("123 abc"), "123 abc");
    }

    #[test]
    fn auto_punctuate_appends_a_full_stop() {
        assert_eq!(auto_punctuate("سلام"), "سلام.");
        assert_eq!(auto_punctuate("سلام!"), "سلام!");
        assert_eq!(auto_punctuate("سلام\n"), "سلام\n");
    }

    #[test]
    fn the_stage_names_follow_the_configuration() {
        let pipeline = Pipeline::new(PostprocessConfig {
            english_terms: false,
            digits: "latin".into(),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(
            pipeline.stage_names(),
            [
                "strip",
                "hallucination",
                "zwnj",
                "digits",
                "fa_punct",
                "capitalize",
                "auto_punct"
            ]
        );
    }
}
