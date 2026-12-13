//! ChatGPT transcription — the ChatGPT sign-in, no API key.
//!
//! The audio goes to the same endpoint the ChatGPT desktop app uses
//! (`https://chatgpt.com/backend-api/transcribe`) and the session comes from
//! the user's own sign-in (see [`super::session`]).  The endpoint is private
//! and may change; it is not an API of the platform.

use std::io::Read;
use std::time::Duration;

use super::base::{CancelToken, STTError, STTResult, SttBackend};
use super::chunking::transcribe_chunked;
use super::session::{self, Credentials};
use crate::audio::{SAMPLE_RATE, SAMPLE_WIDTH};
use crate::log::get_logger;

/// The endpoint of the transcription.
pub const ENDPOINT: &str = "https://chatgpt.com/backend-api/transcribe";

/// The user agent the endpoint expects.
pub const USER_AGENT: &str = "GPTVoice";

/// The client the endpoint expects.
pub const ORIGINATOR: &str = "codex_dictation";

/// The biggest audio the endpoint takes.
pub const MAX_BYTES: usize = 20_000_000;

/// The ChatGPT backend.
pub struct ChatGptBackend {
    /// The language of the speech, as a plain language code ("fa").
    pub language: String,
    /// How long a request may take.
    pub timeout: f64,
    client: Option<reqwest::blocking::Client>,
}

impl ChatGptBackend {
    pub fn new(language: &str, timeout: f64) -> ChatGptBackend {
        ChatGptBackend {
            language: language_code(language),
            timeout,
            client: None,
        }
    }

    /// The backend with an injected HTTP client (used by the tests).
    pub fn with_client(
        language: &str,
        timeout: f64,
        client: reqwest::blocking::Client,
    ) -> ChatGptBackend {
        ChatGptBackend {
            language: language_code(language),
            timeout,
            client: Some(client),
        }
    }

    fn client(&self) -> Result<reqwest::blocking::Client, STTError> {
        match &self.client {
            Some(client) => Ok(client.clone()),
            None => reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs_f64(self.timeout))
                .build()
                .map_err(|e| STTError::Network(e.to_string())),
        }
    }

    /// The transcript of one recording.
    pub fn transcribe_pcm(&self, pcm: &[u8]) -> Result<String, STTError> {
        match self.request(pcm) {
            Err(STTError::Network(detail)) if detail.starts_with("HTTP 401") => {
                // The session has expired: renew it and try once more.
                get_logger("stt.chatgpt").info("the ChatGPT session is renewed");
                let current = session::load_session().map_err(STTError::Unavailable)?;
                super::login::refresh(&current).map_err(|e| {
                    STTError::Unavailable(format!(
                        "the ChatGPT session has expired — run `voicetype login` again ({e})"
                    ))
                })?;
                self.request(pcm)
            }
            other => other,
        }
    }

    /// One request to the endpoint.
    fn request(&self, pcm: &[u8]) -> Result<String, STTError> {
        let audio = wav_from_pcm(pcm);
        if audio.len() > MAX_BYTES {
            return Err(STTError::Other(format!(
                "the recording is too long for ChatGPT ({} bytes, the limit is {MAX_BYTES})",
                audio.len()
            )));
        }
        let credentials = session()?;
        let body = multipart(&audio, &self.language);
        let mut request = self
            .client()?
            .post(ENDPOINT)
            .header(
                "Authorization",
                format!("Bearer {}", credentials.access_token),
            )
            .header("ChatGPT-Account-Id", &credentials.account_id)
            .header("Content-Type", content_type(BOUNDARY))
            .header("User-Agent", USER_AGENT)
            .header("originator", ORIGINATOR);
        if !credentials.cookies.is_empty() {
            // A session of the browser carries its cookies — and the device
            // the backend ties the session to.
            request = request
                .header("Cookie", &credentials.cookies)
                .header("origin", "https://chatgpt.com")
                .header("referer", "https://chatgpt.com/");
            if !credentials.device_id.is_empty() {
                request = request.header("oai-device-id", &credentials.device_id);
            }
        }
        let response = request.body(body).send();
        let mut response = match response {
            Ok(response) => response,
            Err(e) => return Err(STTError::Network(e.to_string())),
        };
        let status = response.status().as_u16();
        let mut text = String::new();
        if let Err(e) = response.read_to_string(&mut text) {
            return Err(STTError::Network(e.to_string()));
        }
        if status == 401 {
            return Err(STTError::Network("HTTP 401".to_string()));
        }
        if !text.is_empty() && (200..300).contains(&status) {
            return match parse_transcript(&text) {
                Ok(transcript) => Ok(transcript),
                Err(e) => Err(e),
            };
        }
        if status == 429 {
            return Err(STTError::RateLimit(text));
        }
        Err(STTError::Network(format!("HTTP {status}: {text}")))
    }
}

impl SttBackend for ChatGptBackend {
    fn name(&self) -> &str {
        "chatgpt"
    }

    fn transcribe(&self, pcm: &[u8], cancel: Option<&CancelToken>) -> Result<STTResult, STTError> {
        // The chunking happens above the request, so every piece is sent on
        // its own — the endpoint takes a whole file, but a long recording is
        // better split at a pause.
        transcribe_chunked(&Single(self), pcm, cancel)
    }
}

/// The adapter that gives the chunker one request at a time.
struct Single<'a>(&'a ChatGptBackend);

impl SttBackend for Single<'_> {
    fn name(&self) -> &str {
        "chatgpt"
    }

    fn transcribe(&self, pcm: &[u8], _cancel: Option<&CancelToken>) -> Result<STTResult, STTError> {
        let text = self.0.transcribe_pcm(pcm)?;
        if text.trim().is_empty() {
            return Err(super::chunking::unintelligible("no words"));
        }
        Ok(STTResult::final_text(text.trim()))
    }
}

/// The session of the user, renewed when it is about to expire.
fn session() -> Result<Credentials, STTError> {
    let credentials = session::load_session().map_err(STTError::Unavailable)?;
    if !credentials.needs_refresh() {
        return Ok(credentials);
    }
    get_logger("stt.chatgpt").info("the ChatGPT session is renewed");
    super::login::refresh(&credentials).map_err(|e| {
        STTError::Unavailable(format!(
            "the ChatGPT session has expired — run `voicetype login` again ({e})"
        ))
    })
}

/// The plain language code of a language ("fa-IR" → "fa").
///
/// The endpoint only knows the plain codes: a regional one is answered with
/// an error.
pub fn language_code(language: &str) -> String {
    let value = language.trim();
    if value.is_empty() {
        return String::new();
    }
    value
        .split(['-', '_'])
        .next()
        .unwrap_or(value)
        .to_lowercase()
}

/// The boundary of the multipart body.
const BOUNDARY: &str = "----voicetype-dictation";

/// The content type of the multipart body.
pub fn content_type(boundary: &str) -> String {
    format!("multipart/form-data; boundary={boundary}")
}

/// The body of the request: the audio and the language.
pub fn multipart(audio: &[u8], language: &str) -> Vec<u8> {
    let mut body: Vec<u8> = Vec::with_capacity(audio.len() + 512);
    body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
    body.extend_from_slice(
        b"Content-Disposition: form-data; name=\"file\"; filename=\"dictation.wav\"\r\n",
    );
    body.extend_from_slice(b"Content-Type: audio/wav\r\n\r\n");
    body.extend_from_slice(audio);
    body.extend_from_slice(b"\r\n");
    if !language.is_empty() {
        body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
        body.extend_from_slice(b"Content-Disposition: form-data; name=\"language\"\r\n\r\n");
        body.extend_from_slice(language.as_bytes());
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    body
}

/// The transcript of the answer.
pub fn parse_transcript(body: &str) -> Result<String, STTError> {
    let value: serde_json::Value = serde_json::from_str(body)
        .map_err(|e| STTError::Network(format!("the answer could not be read: {e}")))?;
    value
        .get("text")
        .and_then(|v| v.as_str())
        .map(|text| text.to_string())
        .ok_or_else(|| STTError::Network("the answer carried no transcript".to_string()))
}

/// The WAV file of a recording.
///
/// The endpoint takes a file, not a stream of samples: the raw audio of the
/// microphone is wrapped in a WAV header.
pub fn wav_from_pcm(pcm: &[u8]) -> Vec<u8> {
    let data_len = pcm.len() as u32;
    let byte_rate = SAMPLE_RATE * SAMPLE_WIDTH as u32;
    let mut out: Vec<u8> = Vec::with_capacity(pcm.len() + 44);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_WIDTH as u16).to_le_bytes()); // the block align
    out.extend_from_slice(&(SAMPLE_WIDTH as u16 * 8).to_le_bytes()); // the bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.extend_from_slice(pcm);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_loses_its_region() {
        assert_eq!(language_code("fa-IR"), "fa");
        assert_eq!(language_code("en_US"), "en");
        assert_eq!(language_code("DE"), "de");
        assert_eq!(language_code(""), "");
    }

    #[test]
    fn the_audio_is_wrapped_in_a_wav_header() {
        let pcm = vec![0u8; 320];
        let wav = wav_from_pcm(&pcm);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(wav.len(), 44 + 320);
        // 16 kHz, mono, 16 bits
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16000);
        assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(wav[34..36].try_into().unwrap()), 16);
    }

    #[test]
    fn the_body_carries_the_audio_and_the_language() {
        let body = multipart(b"sound", "fa");
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("name=\"file\""));
        assert!(text.contains("filename=\"dictation.wav\""));
        assert!(text.contains("name=\"language\""));
        assert!(text.ends_with("--\r\n"));
        assert!(body.windows(5).any(|w| w == b"sound"));
    }

    #[test]
    fn the_body_leaves_the_language_out_when_there_is_none() {
        let body = multipart(b"sound", "");
        let text = String::from_utf8_lossy(&body);
        assert!(!text.contains("name=\"language\""));
    }

    #[test]
    fn the_answer_is_read() {
        assert_eq!(parse_transcript(r#"{"text":"سلام"}"#).unwrap(), "سلام");
        assert!(parse_transcript(r#"{"detail":"nope"}"#).is_err());
    }
}
