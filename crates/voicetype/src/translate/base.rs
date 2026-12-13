//! The translation interface: a `text -> text` callable that may fail.

/// A translation could not be produced (the message is user-facing).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslateError(pub String);

impl std::fmt::Display for TranslateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for TranslateError {}

impl TranslateError {
    /// The message that is safe to show in the overlay.
    pub fn user_message(&self) -> &'static str {
        "Translation failed"
    }
}

/// Rewrites a transcript in the configured target language.
///
/// A translator may also carry a `label` — the name of the target language
/// ("GERMAN") — which the overlay shows next to the result.
pub trait Translator: Send + Sync {
    fn translate(&self, text: &str) -> String;

    /// The name of the target language, as the overlay shows it.
    fn label(&self) -> String {
        String::new()
    }

    /// Release the resources of the translator.
    fn close(&self) {}
}
