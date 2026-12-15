//! Google Web Speech (free, undocumented) — see docs/adr/0005.

use std::io::Read;
use std::time::Duration;

use super::base::{CancelToken, STTError, STTResult, SttBackend};
use super::chunking::transcribe_chunked;
use crate::audio::{SAMPLE_RATE, SAMPLE_WIDTH};
use crate::log::get_logger;

/// The retries after a network error or a 5xx answer.
pub const RETRY_DELAYS: [f64; 2] = [0.5, 1.5];

/// The endpoint of the free Web Speech API.
pub const ENDPOINT: &str = "https://www.google.com/speech-api/v2/recognize";

/// The key the Chromium client uses.
pub const API_KEY: &str = "AIzaSyBOti4mM-6x9WDnZIjIeyEU21OpBXqWBgw";

/// The kind of exception the classifier sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The service answered but did not understand the audio.
    UnknownValue,
    /// An HTTP answer with a status code.
    Http(u16),
    /// A URL error (the connection failed).
    UrlError,
    /// A timeout.
    Timeout,
    /// A refused or reset connection.
    Connection,
    /// Any other operating system error.
    OsError,
    /// The request error of the `requests` library.
    Request,
    /// Anything else.
    Unknown(String),
}

/// Map a failure onto the error taxonomy (the port of `classify_exception`).
pub fn classify_failure(failure: Failure, message: &str) -> STTError {
    match failure {
        Failure::UnknownValue => STTError::Unintelligible(String::new()),
        Failure::Http(code) => {
            if code == 429 {
                STTError::RateLimit(message.to_string())
            } else {
                STTError::Network(format!("HTTP {code}"))
            }
        }
        Failure::UrlError | Failure::Timeout | Failure::Connection | Failure::OsError => {
            STTError::Network(message.to_string())
        }
        Failure::Request => {
            let text = message.to_lowercase();
            if message.contains("429") || text.contains("quota") || text.contains("rate") {
                STTError::RateLimit(message.to_string())
            } else {
                STTError::Network(message.to_string())
            }
        }
        Failure::Unknown(name) => STTError::Other(format!("{name}: {message}")),
    }
}

/// How a failure of the request is mapped onto the error taxonomy.
pub fn classify(status: Option<u16>, message: &str) -> STTError {
    if let Some(code) = status {
        if code == 429 {
            return STTError::RateLimit(message.to_string());
        }
        return STTError::Network(format!("HTTP {code}"));
    }
    let text = message.to_lowercase();
    if text.contains("429") || text.contains("quota") || text.contains("rate") {
        return STTError::RateLimit(message.to_string());
    }
    STTError::Network(message.to_string())
}

/// The Google Web Speech backend.
pub struct GoogleFreeBackend {
    pub language: String,
    pub timeout: f64,
    client: Option<reqwest::blocking::Client>,
}

impl GoogleFreeBackend {
    pub fn new(language: &str, timeout: f64) -> GoogleFreeBackend {
        GoogleFreeBackend {
            language: language.to_string(),
            timeout,
            client: None,
        }
    }

    /// The backend with an injected HTTP client (used by the tests).
    pub fn with_client(
        language: &str,
        timeout: f64,
        client: reqwest::blocking::Client,
    ) -> GoogleFreeBackend {
        GoogleFreeBackend {
            language: language.to_string(),
            timeout,
            client: Some(client),
        }
    }

    /// One request to the Web Speech endpoint.
    pub fn recognize(&self, pcm: &[u8], language: &str) -> Result<String, STTError> {
        let client = match &self.client {
            Some(client) => client.clone(),
            None => reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs_f64(self.timeout))
                .build()
                .map_err(|e| STTError::Network(e.to_string()))?,
        };
        let url = format!("{ENDPOINT}?client=chromium&lang={language}&key={API_KEY}");
        let response = client
            .post(&url)
            .header("Content-Type", format!("audio/l16; rate={SAMPLE_RATE}"))
            .body(pcm.to_vec())
            .send();
        let mut response = match response {
            Ok(response) => response,
            Err(e) => return Err(classify(None, &e.to_string())),
        };
        let status = response.status();
        let mut body = String::new();
        if let Err(e) = response.read_to_string(&mut body) {
            return Err(classify(None, &e.to_string()));
        }
        if !status.is_success() {
            return Err(classify(Some(status.as_u16()), &body));
        }
        Ok(parse_transcript(&body))
    }

    /// The request with the retry logic of the original.
    pub fn transcribe_one(
        &self,
        pcm: &[u8],
        cancel: Option<&CancelToken>,
    ) -> Result<STTResult, STTError> {
        let mut attempt = 0usize;
        loop {
            if let Some(token) = cancel {
                token.raise_if_cancelled()?;
            }
            match self.recognize(pcm, &self.language) {
                Ok(text) => return Ok(STTResult::final_text(text.trim())),
                Err(STTError::Network(detail)) => {
                    if attempt >= RETRY_DELAYS.len() {
                        return Err(STTError::Network(detail));
                    }
                    get_logger("stt.google").warning(&format!(
                        "google_free network error ({detail}); retry {}",
                        attempt + 1
                    ));
                    std::thread::sleep(Duration::from_secs_f64(RETRY_DELAYS[attempt]));
                    attempt += 1;
                }
                Err(e) => return Err(e),
            }
        }
    }
}

/// The transcripts of the Web Speech answer: one JSON object per line.
pub fn parse_transcript(body: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    for line in body.lines() {
        let line = line.trim();
        if line.is_empty() || !line.starts_with('{') {
            continue;
        }
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if let Some(text) = value.get("transcript").and_then(|t| t.as_str()) {
            if !text.is_empty() {
                parts.push(text.to_string());
            }
            continue;
        }
        // The Web Speech API wraps the transcript in result[].alternative[].
        if let Some(results) = value.get("result").and_then(|r| r.as_array()) {
            for result in results {
                if let Some(alternatives) = result.get("alternative").and_then(|a| a.as_array()) {
                    if let Some(text) = alternatives
                        .first()
                        .and_then(|a| a.get("transcript"))
                        .and_then(|t| t.as_str())
                    {
                        if !text.is_empty() {
                            parts.push(text.to_string());
                        }
                    }
                }
            }
        }
    }
    parts.join(" ")
}

impl SttBackend for GoogleFreeBackend {
    fn name(&self) -> &str {
        "google_free"
    }

    fn transcribe(&self, pcm: &[u8], cancel: Option<&CancelToken>) -> Result<STTResult, STTError> {
        // The chunking happens above the retry, so each piece retries on its own.
        transcribe_chunked(&Single(self), pcm, cancel)
    }
}

/// The adapter that exposes the retrying single request to [`transcribe_chunked`].
struct Single<'a>(&'a GoogleFreeBackend);

impl SttBackend for Single<'_> {
    fn name(&self) -> &str {
        "google_free"
    }

    fn transcribe(&self, pcm: &[u8], cancel: Option<&CancelToken>) -> Result<STTResult, STTError> {
        self.0.transcribe_one(pcm, cancel)
    }
}

/// The width of the PCM the endpoint expects.
pub const fn pcm_width() -> usize {
    SAMPLE_WIDTH
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_transcript_is_read_from_the_answer() {
        let body = "{\"result\":[],\"alternative\":[]}\n{\"transcript\":\"سلام دنیا\"}\n";
        assert_eq!(parse_transcript(body), "سلام دنیا");
    }

    #[test]
    fn the_nested_web_speech_answer_is_read() {
        let body = "{\"result\":[]}\n{\"result\":[{\"alternative\":[{\"transcript\":\"hello world\",\"confidence\":0.9}],\"final\":true}],\"result_index\":0}\n";
        assert_eq!(parse_transcript(body), "hello world");
    }

    #[test]
    fn the_errors_are_classified() {
        assert!(matches!(classify(Some(429), "x"), STTError::RateLimit(_)));
        assert!(matches!(classify(Some(500), "x"), STTError::Network(_)));
        assert!(matches!(
            classify(None, "quota exceeded"),
            STTError::RateLimit(_)
        ));
    }
}
