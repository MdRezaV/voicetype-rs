//! Google Cloud Speech-to-Text (paid, optional).

use std::time::Duration;

use super::base::{CancelToken, SttBackend, STTError, STTResult};
use super::chunking::transcribe_chunked;
use crate::audio::{SAMPLE_RATE, SAMPLE_WIDTH};

/// How to install the optional dependency.
pub const INSTALL_HINT: &str =
    "the google-cloud-speech client is not available: enable the 'google-cloud' feature";

/// The endpoint of the Cloud Speech-to-Text API.
pub const ENDPOINT: &str = "https://speech.googleapis.com/v1/speech:recognize";

/// The Google Cloud Speech-to-Text backend.
pub struct GoogleCloudBackend {
    pub keyfile: String,
    pub language: String,
    pub timeout: f64,
}

impl GoogleCloudBackend {
    pub fn new(keyfile: &str, language: &str) -> GoogleCloudBackend {
        GoogleCloudBackend {
            keyfile: keyfile.to_string(),
            language: language.to_string(),
            timeout: 60.0,
        }
    }

    /// The backend with an explicit timeout.
    pub fn with_timeout(keyfile: &str, language: &str, timeout: f64) -> GoogleCloudBackend {
        GoogleCloudBackend {
            keyfile: keyfile.to_string(),
            language: language.to_string(),
            timeout,
        }
    }

    /// One request to the Cloud Speech API.
    pub fn recognize(&self, pcm: &[u8]) -> Result<String, STTError> {
        if self.keyfile.is_empty() {
            return Err(STTError::Unavailable(
                "a keyfile is required when provider = \"google_cloud\"".into(),
            ));
        }
        let _credentials = match std::fs::read_to_string(&self.keyfile) {
            Ok(text) => text,
            Err(e) => {
                return Err(STTError::Unavailable(format!(
                    "cannot read keyfile {}: {e}",
                    self.keyfile
                )))
            }
        };
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs_f64(self.timeout))
            .build()
            .map_err(|e| STTError::Network(e.to_string()))?;
        let payload = serde_json::json!({
            "config": {
                "encoding": "LINEAR16",
                "sampleRateHertz": SAMPLE_RATE,
                "languageCode": self.language,
            },
            "audio": {
                "content": base64_encode(pcm),
            },
        });
        let response = client
            .post(ENDPOINT)
            .header("Content-Type", "application/json")
            .body(payload.to_string())
            .send();
        let response = match response {
            Ok(response) => response,
            Err(e) => return Err(STTError::Network(e.to_string())),
        };
        let status = response.status();
        let body = response.text().unwrap_or_default();
        if !status.is_success() {
            return Err(super::google_free::classify(
                Some(status.as_u16()),
                &body,
            ));
        }
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&body) else {
            return Err(STTError::Other("the answer is not valid JSON".into()));
        };
        let text = value
            .get("results")
            .and_then(|r| r.as_array())
            .and_then(|results| results.first())
            .and_then(|first| first.get("alternatives"))
            .and_then(|a| a.as_array())
            .and_then(|alternatives| alternatives.first())
            .and_then(|alt| alt.get("transcript"))
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_string();
        if text.is_empty() {
            return Err(STTError::Unintelligible(String::new()));
        }
        Ok(text)
    }
}

impl SttBackend for GoogleCloudBackend {
    fn name(&self) -> &str {
        "google_cloud"
    }

    fn transcribe(
        &self,
        pcm: &[u8],
        cancel: Option<&CancelToken>,
    ) -> Result<STTResult, STTError> {
        let _ = cancel;
        let adapter = OneShot { inner: self };
        transcribe_chunked(&adapter, pcm, cancel)
    }
}

/// The adapter that exposes one request to [`transcribe_chunked`].
struct OneShot<'a> {
    inner: &'a GoogleCloudBackend,
}

impl SttBackend for OneShot<'_> {
    fn name(&self) -> &str {
        "google_cloud"
    }

    fn transcribe(
        &self,
        pcm: &[u8],
        _cancel: Option<&CancelToken>,
    ) -> Result<STTResult, STTError> {
        Ok(STTResult::final_text(self.inner.recognize(pcm)?.trim()))
    }
}

/// The standard base64 encoding.
pub fn base64_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let triple = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(ALPHABET[(triple >> 18) as usize & 63] as char);
        out.push(ALPHABET[(triple >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(triple >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[triple as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// The width of the PCM the endpoint expects.
pub const fn pcm_width() -> usize {
    SAMPLE_WIDTH
}
