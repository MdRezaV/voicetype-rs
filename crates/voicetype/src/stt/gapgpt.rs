//! gapGPT transcription — the user's own gapGPT sign-in.
//!
//! The audio goes to the web application's dictation endpoint
//! (`https://gapgpt.ir/api/v1/transcribe_audio`).  The endpoint is private
//! and may change; it is not a documented API of the platform.
//!
//! The request is the one the gapGPT web application sends: a multipart form
//! with the audio as `file`, a fresh `request_id` and the recording's
//! `duration`, authenticated by the bearer token of the session and bound to
//! the `__Host-gap_dk` device cookie, with a CSRF token from
//! `/api/v1/auth/session`.

use std::io::Read;
use std::sync::Mutex;
use std::time::Duration;

use super::base::{CancelToken, STTError, STTResult, SttBackend};
use super::chatgpt::wav_from_pcm;
use super::chunking::transcribe_chunked;
use super::gapgpt_session::{self, Credentials, Csrf};
use crate::audio::{SAMPLE_RATE, SAMPLE_WIDTH};
use crate::log::get_logger;

/// The endpoint of the transcription.
pub const ENDPOINT: &str = "https://gapgpt.ir/api/v1/transcribe_audio";

/// The origin the requests come from.
pub const ORIGIN: &str = gapgpt_session::ORIGIN;

/// The referer the endpoint expects.
pub const REFERER: &str = gapgpt_session::REFERER;

/// The user agent the endpoint expects.
pub const USER_AGENT: &str = gapgpt_session::USER_AGENT;

/// The biggest audio the endpoint takes (10 MB).
pub const MAX_BYTES: usize = 10_000_000;

/// The boundary of the multipart body.
pub const BOUNDARY: &str = "----voicetype-gapgpt-dictation";

/// The gapGPT backend.
pub struct GapGptBackend {
    /// How long a request may take.
    pub timeout: f64,
    client: Option<reqwest::blocking::Client>,
    csrf: Mutex<Option<Csrf>>,
}

impl GapGptBackend {
    pub fn new(timeout: f64) -> GapGptBackend {
        GapGptBackend {
            timeout,
            client: None,
            csrf: Mutex::new(None),
        }
    }

    /// The backend with an injected HTTP client (used by the tests).
    pub fn with_client(timeout: f64, client: reqwest::blocking::Client) -> GapGptBackend {
        GapGptBackend {
            timeout,
            client: Some(client),
            csrf: Mutex::new(None),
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

    /// The CSRF token of the session, fetched once and reused.
    fn csrf(&self, credentials: &Credentials) -> Result<Csrf, STTError> {
        {
            let cached = self.csrf.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(csrf) = cached.as_ref() {
                return Ok(csrf.clone());
            }
        }
        let client = self.client()?;
        let csrf = gapgpt_session::fetch_csrf(&client, &credentials.device_key)
            .map_err(STTError::Network)?;
        *self.csrf.lock().unwrap_or_else(|e| e.into_inner()) = Some(csrf.clone());
        Ok(csrf)
    }

    fn clear_csrf(&self) {
        *self.csrf.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// The transcript of one recording.
    pub fn transcribe_pcm(&self, pcm: &[u8]) -> Result<String, STTError> {
        match self.request(pcm, false) {
            Err(STTError::Network(detail)) if detail.starts_with("HTTP 401") => {
                // The session has expired: renew it and try once more.
                get_logger("stt.gapgpt").info("the gapGPT session is renewed");
                let current = gapgpt_session::load_session().map_err(STTError::Unavailable)?;
                gapgpt_session::refresh(&current).map_err(|e| {
                    STTError::Unavailable(format!(
                        "the gapGPT session has expired — run `voicetype login --gapgpt` again ({e})"
                    ))
                })?;
                self.request(pcm, false)
            }
            other => other,
        }
    }

    /// One request to the endpoint.
    fn request(&self, pcm: &[u8], csrf_retried: bool) -> Result<String, STTError> {
        let audio = wav_from_pcm(pcm);
        if audio.len() > MAX_BYTES {
            return Err(STTError::Other(format!(
                "the recording is too long for gapGPT ({} bytes, the limit is {MAX_BYTES})",
                audio.len()
            )));
        }
        let credentials = session()?;
        let csrf = self.csrf(&credentials)?;
        let request_id = uuid_v4();
        let duration = duration_string(pcm);
        let body = multipart(&audio, &request_id, &duration);
        let response = self
            .client()?
            .post(ENDPOINT)
            .header(
                "Authorization",
                format!("Bearer {}", credentials.access_token),
            )
            .header("Content-Type", content_type(BOUNDARY))
            .header("Accept", "application/json, text/plain, */*")
            .header("Accept-Language", "en-US,en;q=0.9")
            .header("User-Agent", USER_AGENT)
            .header("Origin", ORIGIN)
            .header("Referer", REFERER)
            .header("X-Auth-Cookie", "1")
            .header("X-CSRFToken", &csrf.token)
            .header("Cookie", gapgpt_session::cookie_header(&credentials, &csrf))
            .body(body)
            .send();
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
        if status == 403 && !csrf_retried {
            // The CSRF token has gone stale: fetch a fresh one and try once.
            self.clear_csrf();
            return self.request(pcm, true);
        }
        if !text.is_empty() && (200..300).contains(&status) {
            return parse_transcript(&text);
        }
        if status == 429 {
            return Err(STTError::RateLimit(text));
        }
        Err(STTError::Network(format!("HTTP {status}: {text}")))
    }
}

impl SttBackend for GapGptBackend {
    fn name(&self) -> &str {
        "gapgpt"
    }

    fn transcribe(&self, pcm: &[u8], cancel: Option<&CancelToken>) -> Result<STTResult, STTError> {
        // Split long recordings at a pause, so every piece is one request.
        transcribe_chunked(&Single(self), pcm, cancel)
    }
}

/// The adapter that gives the chunker one request at a time.
struct Single<'a>(&'a GapGptBackend);

impl SttBackend for Single<'_> {
    fn name(&self) -> &str {
        "gapgpt"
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
    let credentials = gapgpt_session::load_session().map_err(STTError::Unavailable)?;
    if !credentials.needs_refresh() {
        return Ok(credentials);
    }
    get_logger("stt.gapgpt").info("the gapGPT session is renewed");
    gapgpt_session::refresh(&credentials).map_err(|e| {
        STTError::Unavailable(format!(
            "the gapGPT session has expired — run `voicetype login --gapgpt` again ({e})"
        ))
    })
}

/// The content type of the multipart body.
pub fn content_type(boundary: &str) -> String {
    format!("multipart/form-data; boundary={boundary}")
}

/// The duration of a recording as the web application sends it: seconds,
/// with three decimals.
pub fn duration_string(pcm: &[u8]) -> String {
    let seconds = pcm.len() as f64 / (SAMPLE_RATE as f64 * SAMPLE_WIDTH as f64);
    format!("{seconds:.3}")
}

/// The body of the request: the audio, the request id and the duration.
pub fn multipart(audio: &[u8], request_id: &str, duration: &str) -> Vec<u8> {
    let mut body: Vec<u8> = Vec::with_capacity(audio.len() + 512);
    body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
    body.extend_from_slice(
        b"Content-Disposition: form-data; name=\"file\"; filename=\"dictation.wav\"\r\n",
    );
    body.extend_from_slice(b"Content-Type: audio/wav\r\n\r\n");
    body.extend_from_slice(audio);
    body.extend_from_slice(b"\r\n");
    body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
    body.extend_from_slice(b"Content-Disposition: form-data; name=\"request_id\"\r\n\r\n");
    body.extend_from_slice(request_id.as_bytes());
    body.extend_from_slice(b"\r\n");
    body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
    body.extend_from_slice(b"Content-Disposition: form-data; name=\"duration\"\r\n\r\n");
    body.extend_from_slice(duration.as_bytes());
    body.extend_from_slice(b"\r\n");
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    body
}

/// The transcript of the answer.
pub fn parse_transcript(body: &str) -> Result<String, STTError> {
    let value: serde_json::Value = serde_json::from_str(body)
        .map_err(|e| STTError::Network(format!("the answer could not be read: {e}")))?;
    let status = value.get("status").and_then(|v| v.as_str());
    if status == Some("ok") {
        return value
            .get("text")
            .and_then(|v| v.as_str())
            .map(|text| text.to_string())
            .ok_or_else(|| STTError::Network("the answer carried no transcript".to_string()));
    }
    if let Some(message) = value.get("message").and_then(|v| v.as_str()) {
        if status.unwrap_or_default().contains("limit")
            || message.to_lowercase().contains("limit")
            || message.contains("سهمیه")
        {
            return Err(STTError::RateLimit(message.to_string()));
        }
        return Err(STTError::Other(format!("gapGPT: {message}")));
    }
    match status {
        Some(status) => Err(STTError::Network(format!("gapGPT answered '{status}'"))),
        None => Err(STTError::Network(
            "the answer carried no transcript".to_string(),
        )),
    }
}

/// A fresh UUID v4 for `request_id`.
pub fn uuid_v4() -> String {
    let bytes = random_bytes16();
    let mut bytes = bytes;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15]
    )
}

/// Sixteen random bytes, from the kernel when it is there.
fn random_bytes16() -> [u8; 16] {
    let mut bytes = [0u8; 16];
    if let Ok(mut handle) = std::fs::File::open("/dev/urandom") {
        if handle.read_exact(&mut bytes).is_ok() {
            return bytes;
        }
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let mut state = nanos ^ ((std::process::id() as u64) << 32) ^ 0x9e37_79b9_7f4a_7c15;
    for chunk in bytes.chunks_mut(8) {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        for (index, byte) in chunk.iter_mut().enumerate() {
            *byte = ((state >> (index * 8)) & 0xff) as u8;
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_body_carries_the_audio_request_id_and_duration() {
        let body = multipart(b"sound", "the-request", "3.009");
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("name=\"file\""));
        assert!(text.contains("filename=\"dictation.wav\""));
        assert!(text.contains("name=\"request_id\""));
        assert!(text.contains("name=\"duration\""));
        assert!(text.contains("the-request"));
        assert!(text.contains("3.009"));
        assert!(text.ends_with("--\r\n"));
        assert!(body.windows(5).any(|w| w == b"sound"));
    }

    #[test]
    fn the_duration_is_in_seconds() {
        // 16000 samples/s * 2 bytes, three seconds.
        assert_eq!(duration_string(&vec![0u8; 16000 * 2 * 3]), "3.000");
    }

    #[test]
    fn the_answer_is_read() {
        assert_eq!(
            parse_transcript(r#"{"status":"ok","text":"سلام"}"#).unwrap(),
            "سلام"
        );
        assert!(parse_transcript(r#"{"status":"failed","message":"nope"}"#).is_err());
    }

    #[test]
    fn the_quota_message_is_a_rate_limit() {
        let error = parse_transcript(
            r#"{"status":"audio_limit_free","message":"سهمیه پیام صوتی شما تمام شده است"}"#,
        )
        .expect_err("a limit");
        assert!(matches!(error, STTError::RateLimit(_)));
    }

    #[test]
    fn the_request_id_is_a_uuid_v4() {
        let first = uuid_v4();
        let second = uuid_v4();
        assert_eq!(first.len(), 36);
        assert_eq!(&first[14..15], "4");
        assert!(first.contains('-'));
        assert_ne!(first, second);
    }
}
