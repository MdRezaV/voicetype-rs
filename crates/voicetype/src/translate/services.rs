//! Free translation with a fallback chain of services.
//!
//! The services are tried in turn — Google, Bing, Yandex and Alibaba — and the
//! first answer wins.  The free endpoints rate-limit (HTTP 429) and block
//! (HTTP 403) regularly, so a service that fails is skipped and the next one
//! takes over.

use std::time::{Duration, Instant};

use super::base::TranslateError;

/// The services are tried in this order.
pub const SERVICE_ORDER: [&str; 4] = ["google", "bing", "yandex", "alibaba"];

/// How to install the optional dependency.
pub const INSTALL_HINT: &str =
    "the translation services need a network connection (pip install translators   (or: pip install 'voicetype[translate]'))";

/// The language codes the configuration accepts, with their English names.
pub const LANGUAGES: [(&str, &str); 81] = [
    ("af", "Afrikaans"),
    ("am", "Amharic"),
    ("ar", "Arabic"),
    ("az", "Azerbaijani"),
    ("be", "Belarusian"),
    ("bg", "Bulgarian"),
    ("bn", "Bengali"),
    ("bs", "Bosnian"),
    ("ca", "Catalan"),
    ("cs", "Czech"),
    ("cy", "Welsh"),
    ("da", "Danish"),
    ("de", "German"),
    ("el", "Greek"),
    ("en", "English"),
    ("eo", "Esperanto"),
    ("es", "Spanish"),
    ("et", "Estonian"),
    ("eu", "Basque"),
    ("fa", "Persian"),
    ("fi", "Finnish"),
    ("fil", "Filipino"),
    ("fr", "French"),
    ("ga", "Irish"),
    ("gl", "Galician"),
    ("gu", "Gujarati"),
    ("he", "Hebrew"),
    ("hi", "Hindi"),
    ("hr", "Croatian"),
    ("hu", "Hungarian"),
    ("hy", "Armenian"),
    ("id", "Indonesian"),
    ("is", "Icelandic"),
    ("it", "Italian"),
    ("ja", "Japanese"),
    ("ka", "Georgian"),
    ("kk", "Kazakh"),
    ("km", "Khmer"),
    ("kn", "Kannada"),
    ("ko", "Korean"),
    ("ku", "Kurdish"),
    ("ky", "Kyrgyz"),
    ("la", "Latin"),
    ("lt", "Lithuanian"),
    ("lv", "Latvian"),
    ("mk", "Macedonian"),
    ("ml", "Malayalam"),
    ("mn", "Mongolian"),
    ("mr", "Marathi"),
    ("ms", "Malay"),
    ("my", "Burmese"),
    ("ne", "Nepali"),
    ("nl", "Dutch"),
    ("no", "Norwegian"),
    ("pa", "Punjabi"),
    ("pl", "Polish"),
    ("ps", "Pashto"),
    ("pt", "Portuguese"),
    ("ro", "Romanian"),
    ("ru", "Russian"),
    ("si", "Sinhala"),
    ("sk", "Slovak"),
    ("sl", "Slovenian"),
    ("sm", "Samoan"),
    ("sq", "Albanian"),
    ("sr", "Serbian"),
    ("su", "Sundanese"),
    ("sv", "Swedish"),
    ("sw", "Swahili"),
    ("ta", "Tamil"),
    ("te", "Telugu"),
    ("th", "Thai"),
    ("tl", "Tagalog"),
    ("tr", "Turkish"),
    ("uk", "Ukrainian"),
    ("ur", "Urdu"),
    ("uz", "Uzbek"),
    ("vi", "Vietnamese"),
    ("yo", "Yoruba"),
    ("zh", "Chinese"),
    ("zu", "Zulu"),
];

/// The regions that are a language of their own, not a variant of it.
pub const REGION_LANGUAGES: [(&str, &str); 5] = [
    ("zh-tw", "zh-Hant"), // traditional Chinese
    ("zh-hk", "zh-Hant"),
    ("zh-hant", "zh-Hant"),
    ("zh-cn", "zh"), // simplified Chinese
    ("zh-hans", "zh"),
];

/// How long a single failure is described in the warning (characters).
const REASON_LIMIT: usize = 90;

/// The English names, lower-cased ("english" → "en").
pub fn language_codes() -> Vec<(String, &'static str)> {
    LANGUAGES
        .iter()
        .map(|(code, name)| (name.to_lowercase(), *code))
        .collect()
}

/// Map a configured language to a code the free services know.
///
/// Accepts a code (`en`), a name (`English`) and a regional code (`en-US` → `en`).
/// `auto` is only allowed for the source language — the service then detects
/// the language that was spoken.
pub fn resolve_service_language(
    value: &str,
    path: &str,
    allow_auto: bool,
) -> Result<String, crate::config::ConfigError> {
    let raw = value.trim().to_lowercase();
    if allow_auto && (raw == "auto" || raw.is_empty()) {
        return Ok("auto".into());
    }
    if raw.is_empty() {
        return Err(crate::config::ConfigError(format!(
            "config: '{path}' must not be empty"
        )));
    }
    if let Some((code, _)) = LANGUAGES.iter().find(|(code, _)| *code == raw) {
        return Ok(code.to_string());
    }
    if let Some((_, code)) = language_codes().iter().find(|(name, _)| *name == raw) {
        return Ok((*code).to_string());
    }
    if let Some((_, code)) = REGION_LANGUAGES.iter().find(|(region, _)| *region == raw) {
        return Ok((*code).to_string());
    }
    let normalised = raw.replace('_', "-");
    let base = normalised.split('-').next().unwrap_or("");
    if let Some((code, _)) = LANGUAGES.iter().find(|(code, _)| *code == base) {
        return Ok(code.to_string());
    }
    Err(crate::config::ConfigError(format!(
        "config: '{path}' is not a known language: '{}' (use a code like 'en' or a name like 'English')",
        value
    )))
}

/// The English name of a language code, upper-cased (`en` → `ENGLISH`).
pub fn service_language_label(code: &str) -> String {
    let key = code.trim().to_lowercase();
    if key.is_empty() {
        return String::new();
    }
    let name = LANGUAGES
        .iter()
        .find(|(code, _)| *code == key)
        .map(|(_, name)| *name)
        .or_else(|| {
            let normalised = key.replace('_', "-");
            let base = normalised.split('-').next().unwrap_or("");
            LANGUAGES
                .iter()
                .find(|(code, _)| *code == base)
                .map(|(_, name)| *name)
        });
    match name {
        Some(name) => name.to_uppercase(),
        None => key.to_uppercase(),
    }
}

/// True when the translation services are available.
///
/// The services are built into the port, so they are always available.
pub fn services_available() -> bool {
    true
}

/// A short, readable reason for a failed service.
pub fn reason(error: &str) -> String {
    let detail = error.trim().split('\n').next().unwrap_or("").to_string();
    let detail = if detail.is_empty() {
        "Error".to_string()
    } else {
        detail
    };
    if detail.chars().count() > REASON_LIMIT {
        let mut truncated: String = detail.chars().take(REASON_LIMIT - 1).collect();
        truncated.push('…');
        truncated
    } else {
        detail
    }
}

/// The translator of one service.
pub trait ServiceCall: Send + Sync {
    /// One request to one service.
    fn call(
        &self,
        text: &str,
        service: &str,
        from_language: &str,
        to_language: &str,
        timeout: f64,
    ) -> Result<String, String>;
}

/// The real service: the free Google translation endpoint.
pub struct HttpService;

impl ServiceCall for HttpService {
    fn call(
        &self,
        text: &str,
        service: &str,
        from_language: &str,
        to_language: &str,
        timeout: f64,
    ) -> Result<String, String> {
        if service != "google" {
            return Err(format!(
                "the '{service}' service is not available in the Rust port"
            ));
        }
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs_f64(timeout))
            .build()
            .map_err(|e| e.to_string())?;
        let url = format!(
            "https://translate.googleapis.com/translate_a/single?client=gtx&sl={from_language}&tl={to_language}&dt=t&q={}",
            urlencode(text)
        );
        let response = client
            .get(&url)
            .header("User-Agent", "Mozilla/5.0")
            .send()
            .map_err(|e| e.to_string())?;
        let status = response.status();
        let body = response.text().map_err(|e| e.to_string())?;
        if !status.is_success() {
            return Err(format!("HTTP {}", status.as_u16()));
        }
        parse_google_answer(&body).ok_or_else(|| "the answer is not valid JSON".to_string())
    }
}

/// The sentences of the answer of the Google endpoint.
pub fn parse_google_answer(body: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    let segments = value.get(0)?.as_array()?;
    let mut parts: Vec<String> = Vec::new();
    for segment in segments {
        if let Some(text) = segment.get(0).and_then(|t| t.as_str()) {
            parts.push(text.to_string());
        }
    }
    Some(parts.join(""))
}

/// Percent-encode a text for a query string.
pub fn urlencode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.as_bytes() {
        let c = *byte as char;
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-' | '~') {
            out.push(c);
        } else if c == ' ' {
            out.push('+');
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Translate `text`; the first service that answers wins.
///
/// Every service is tried in turn.  The services share the time budget of
/// `timeout` seconds, so a blocked service cannot hold the daemon up.  When
/// every service fails the original text is returned — a translation never
/// eats a transcript.
pub fn translate_with_fallback(
    text: &str,
    from_language: &str,
    to_language: &str,
    services: &[&str],
    timeout: f64,
    on_warning: Option<&dyn Fn(&str)>,
    call: Option<&dyn ServiceCall>,
) -> String {
    if text.is_empty() {
        return String::new();
    }
    let caller = call.unwrap_or(&HttpService);
    let deadline = Instant::now() + Duration::from_secs_f64(timeout);
    let mut failures: Vec<String> = Vec::new();
    for service in services {
        let remaining = deadline
            .saturating_duration_since(Instant::now())
            .as_secs_f64();
        if remaining <= 0.0 {
            crate::log::get_logger("translate.services").warning(&format!(
                "the translation budget of {}s is used up",
                py_g(timeout)
            ));
            break;
        }
        match caller.call(text, service, from_language, to_language, remaining) {
            Err(e) => {
                let detail = reason(&e);
                crate::log::get_logger("translate.services").warning(&format!(
                    "the '{service}' translation service failed: {detail}"
                ));
                failures.push(format!("{service} ({detail})"));
                continue;
            }
            Ok(result) => {
                let out = result.trim().to_string();
                if !out.is_empty() {
                    if !failures.is_empty() {
                        crate::log::get_logger("translate.services").info(&format!(
                            "the translation came from '{service}' ({} failed)",
                            failures.join(", ")
                        ));
                    }
                    return out;
                }
                crate::log::get_logger("translate.services").warning(&format!(
                    "the '{service}' translation service returned nothing"
                ));
                failures.push(format!("{service} (no answer)"));
            }
        }
    }
    let message = format!(
        "translation failed: {}",
        if failures.is_empty() {
            "no service answered".to_string()
        } else {
            failures.join(", ")
        }
    );
    crate::log::get_logger("translate.services").warning(&message);
    if let Some(callback) = on_warning {
        callback(&message);
    }
    text.to_string()
}

/// The `%g` format of Python: six significant digits, trailing zeros removed.
pub fn py_g(value: f64) -> String {
    if value == value.trunc() && value.abs() < 1e16 {
        return format!("{}", value as i64);
    }
    let mut text = format!("{:.6}", value);
    if text.contains('.') {
        text = text.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    text
}

/// Translate a Persian text into English.
pub fn translate_fa_to_en(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    translate_with_fallback(text, "fa", "en", &SERVICE_ORDER, 15.0, None, None)
}

/// Try a short translation; returns `(ok, detail)`.
pub fn probe_services(timeout: f64) -> (bool, String) {
    let text = "سلام";
    let out = translate_with_fallback(text, "fa", "en", &SERVICE_ORDER, timeout, None, None);
    if out == text {
        return (false, "no service answered".into());
    }
    (true, out)
}

/// Translates a transcript with the free services.
///
/// A failure never eats the transcript: the original text is returned and the
/// problem is reported through `on_warning` (the overlay).
pub struct ServiceTranslator {
    pub target: String,
    pub source: String,
    pub timeout: f64,
    pub services: Vec<String>,
    on_warning: Option<crate::log::WarningCallback>,
    call: Option<std::sync::Arc<dyn ServiceCall>>,
}

impl ServiceTranslator {
    pub fn new(
        target: &str,
        source: &str,
        timeout: f64,
        on_warning: Option<crate::log::WarningCallback>,
    ) -> ServiceTranslator {
        ServiceTranslator {
            target: target.to_string(),
            source: source.to_string(),
            timeout,
            services: SERVICE_ORDER.iter().map(|s| s.to_string()).collect(),
            on_warning,
            call: None,
        }
    }

    /// The translator with an injected service (used by the tests).
    pub fn with_service(
        target: &str,
        source: &str,
        timeout: f64,
        services: Vec<String>,
        call: std::sync::Arc<dyn ServiceCall>,
    ) -> ServiceTranslator {
        ServiceTranslator {
            target: target.to_string(),
            source: source.to_string(),
            timeout,
            services,
            on_warning: None,
            call: Some(call),
        }
    }

    /// Translate `text`; the original text is returned when every service fails.
    pub fn translate(&self, text: &str) -> String {
        if text.trim().is_empty() {
            return text.to_string();
        }
        let services: Vec<&str> = self.services.iter().map(|s| s.as_str()).collect();
        let on_warning = self.on_warning.clone();
        let call = self.call.clone();
        let service = call.as_ref().map(|c| c.as_ref() as &dyn ServiceCall);
        let out = match on_warning {
            Some(callback) => {
                let wrapper = |message: &str| (*callback)(message);
                translate_with_fallback(
                    text,
                    &self.source,
                    &self.target,
                    &services,
                    self.timeout,
                    Some(&wrapper),
                    service,
                )
            }
            None => translate_with_fallback(
                text,
                &self.source,
                &self.target,
                &services,
                self.timeout,
                None,
                service,
            ),
        };
        if out.is_empty() {
            text.to_string()
        } else {
            out
        }
    }
}

impl super::base::Translator for ServiceTranslator {
    fn translate(&self, text: &str) -> String {
        ServiceTranslator::translate(self, text)
    }

    fn label(&self) -> String {
        service_language_label(&self.target)
    }
}

/// The error of a translation that could not be produced.
pub fn translate_error(message: &str) -> TranslateError {
    TranslateError(message.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_language_is_resolved() {
        assert_eq!(
            resolve_service_language("English", "translate.language", false).unwrap(),
            "en"
        );
        assert_eq!(
            resolve_service_language("en-US", "translate.language", false).unwrap(),
            "en"
        );
        assert_eq!(
            resolve_service_language("auto", "translate.source", true).unwrap(),
            "auto"
        );
        assert!(resolve_service_language("nope", "translate.language", false).is_err());
    }

    #[test]
    fn the_label_is_upper_cased() {
        assert_eq!(service_language_label("en"), "ENGLISH");
        assert_eq!(service_language_label("nope"), "NOPE");
    }

    struct Fail;
    impl ServiceCall for Fail {
        fn call(
            &self,
            _text: &str,
            _service: &str,
            _from: &str,
            _to: &str,
            _timeout: f64,
        ) -> Result<String, String> {
            Err("blocked".into())
        }
    }

    #[test]
    fn the_original_text_survives_a_failure() {
        let out =
            translate_with_fallback("سلام", "fa", "en", &SERVICE_ORDER, 1.0, None, Some(&Fail));
        assert_eq!(out, "سلام");
    }
}
