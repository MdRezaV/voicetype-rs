//! The Google Translate backend (the free endpoint, no API key).

use std::time::Duration;

use super::base::{TranslateError, Translator};
use crate::config::ConfigError;

#[path = "language_tables.rs"]
mod language_tables;

/// The names and the codes of the languages the service knows.
pub type LanguageTables = (
    &'static [(&'static str, &'static str)],
    &'static [(&'static str, &'static str)],
);

/// The direct API endpoint — unlike the web app it needs no token.
pub const SERVICE_URLS: [&str; 1] = ["translate.googleapis.com"];

/// How to install the optional dependency.
pub const INSTALL_HINT: &str = "pip install googletrans   (or: pip install 'voicetype[translate]')";

/// The language tables of the original.
pub fn language_tables() -> LanguageTables {
    (language_tables::LANGUAGES, language_tables::LANGCODES)
}

/// Map a configured language to a language code.
///
/// Accepts a code (`en`, `zh-CN`), a name (`English`, `persian`) and a
/// regional code (`en-US` → `en`).  `auto` is only allowed for the source
/// language — Google then detects it.
pub fn resolve_language(value: &str, path: &str, allow_auto: bool) -> Result<String, ConfigError> {
    let raw = value.trim().to_lowercase();
    if allow_auto && (raw == "auto" || raw.is_empty()) {
        return Ok("auto".into());
    }
    if raw.is_empty() {
        return Err(ConfigError(format!("config: '{path}' must not be empty")));
    }
    let (codes, names) = language_tables();
    if let Some((code, _)) = codes.iter().find(|(code, _)| *code == raw) {
        return Ok(code.to_string());
    }
    if let Some((_, code)) = names.iter().find(|(name, _)| *name == raw) {
        return Ok(code.to_string());
    }
    let normalised = raw.replace('_', "-");
    let base = normalised.split('-').next().unwrap_or("");
    if let Some((code, _)) = codes.iter().find(|(code, _)| *code == base) {
        return Ok(code.to_string());
    }
    Err(ConfigError(format!(
        "config: '{path}' is not a known language: '{}' (use a code like 'en' or a name like 'English')",
        value
    )))
}

/// The English name of a language code, upper-cased (`de` → `GERMAN`).
pub fn language_label(code: &str) -> String {
    let key = code.trim().to_lowercase();
    if key.is_empty() {
        return String::new();
    }
    let (codes, _) = language_tables();
    let name = codes
        .iter()
        .find(|(code, _)| *code == key)
        .map(|(_, name)| *name)
        .or_else(|| {
            let normalised = key.replace('_', "-");
            let base = normalised.split('-').next().unwrap_or("");
            codes
                .iter()
                .find(|(code, _)| *code == base)
                .map(|(_, name)| *name)
        });
    match name {
        Some(name) => name.to_uppercase(),
        None => key.to_uppercase(),
    }
}

/// Translates text with the free Google Translate endpoint.
///
/// A failure never eats the transcript: the original text is returned and the
/// problem is reported through `on_warning` (the overlay).
pub struct GoogleTranslator {
    pub target: String,
    pub source: String,
    pub timeout: f64,
    pub proxy: String,
    on_warning: Option<crate::log::WarningCallback>,
    label: String,
}

impl GoogleTranslator {
    pub fn new(
        target: &str,
        source: &str,
        timeout: f64,
        proxy: &str,
        on_warning: Option<crate::log::WarningCallback>,
    ) -> GoogleTranslator {
        GoogleTranslator {
            target: target.to_string(),
            source: source.to_string(),
            timeout,
            proxy: proxy.to_string(),
            on_warning,
            label: language_label(target),
        }
    }

    /// One request to the free endpoint.
    pub fn request(&self, text: &str) -> Result<String, TranslateError> {
        let mut builder = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs_f64(self.timeout + 5.0));
        if !self.proxy.is_empty() {
            if let Ok(proxy) = reqwest::Proxy::all(&self.proxy) {
                builder = builder.proxy(proxy);
            }
        }
        let client = builder.build().map_err(|e| TranslateError(e.to_string()))?;
        let url = format!(
            "https://{}/translate_a/single?client=gtx&sl={}&tl={}&dt=t&q={}",
            SERVICE_URLS[0],
            self.source,
            self.target,
            super::services::urlencode(text)
        );
        let response = client
            .get(&url)
            .header("User-Agent", "Mozilla/5.0")
            .send()
            .map_err(|e| TranslateError(e.to_string()))?;
        let status = response.status();
        let body = response.text().map_err(|e| TranslateError(e.to_string()))?;
        if !status.is_success() {
            return Err(TranslateError(format!("HTTP {}", status.as_u16())));
        }
        super::services::parse_google_answer(&body)
            .ok_or_else(|| TranslateError("the answer is not valid JSON".into()))
    }

    fn warn(&self, message: &str) {
        crate::log::get_logger("translate.google").warning(message);
        if let Some(callback) = &self.on_warning {
            callback(message);
        }
    }
}

impl Translator for GoogleTranslator {
    fn translate(&self, text: &str) -> String {
        if text.trim().is_empty() {
            return text.to_string();
        }
        match self.request(text) {
            Ok(out) => {
                let out = out.trim().to_string();
                if out.is_empty() {
                    text.to_string()
                } else {
                    out
                }
            }
            Err(e) => {
                self.warn(&format!("translation failed: {e}"));
                text.to_string()
            }
        }
    }

    fn label(&self) -> String {
        self.label.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_language_is_resolved() {
        assert_eq!(
            resolve_language("English", "translate.language", false).unwrap(),
            "en"
        );
        assert_eq!(
            resolve_language("zh-CN", "translate.language", false).unwrap(),
            "zh-cn"
        );
        assert!(resolve_language("nope", "translate.language", false).is_err());
    }

    #[test]
    fn the_label_is_upper_cased() {
        assert_eq!(language_label("de"), "GERMAN");
    }
}
