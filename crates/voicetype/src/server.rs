//! An OpenAI-compatible HTTP speech-to-text service.
//!
//! This is the network face of the same engine as `voicetype transcribe`: it
//! accepts a multipart upload on `POST /v1/audio/transcriptions`, decodes it
//! with `ffmpeg`, sends the PCM to the configured STT provider and returns the
//! post-processed transcript.  It is deliberately small and dependency-free so
//! it can run on a headless server next to a gateway such as 9router.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use crate::config;
use crate::log::get_logger;
use crate::stt::STTError;

pub const DEFAULT_HOST: &str = "127.0.0.1";
pub const DEFAULT_PORT: u16 = 20129;

const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_BODY_BYTES: usize = 100 * 1024 * 1024;
const MAX_HEADER_LINES: usize = 128;

/// The runtime state shared by every connection.
struct ServerState {
    api_key: Option<String>,
    max_body: usize,
}

/// Start the HTTP service and run until the process is stopped.
pub fn serve(host: &str, port: u16) -> i32 {
    let cfg = match config::load_config(None, None) {
        Ok(cfg) => cfg,
        Err(e) => {
            eprintln!("voicetype: {e}");
            return 2;
        }
    };
    crate::log::setup_logging(&cfg.log_level, None);
    if let Err(e) = crate::network::configure(&cfg.network.proxy, &cfg.network.no_proxy) {
        get_logger("server").warning(&format!("the proxy was ignored: {e}"));
    }

    let api_key = std::env::var("VOICETYPE_HTTP_API_KEY")
        .ok()
        .filter(|value| !value.trim().is_empty());
    let max_body = std::env::var("VOICETYPE_HTTP_MAX_BODY")
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(MAX_BODY_BYTES);
    let state = Arc::new(ServerState { api_key, max_body });

    let listener = match TcpListener::bind((host, port)) {
        Ok(listener) => listener,
        Err(e) => {
            eprintln!("voicetype: could not listen on {host}:{port}: {e}");
            return 1;
        }
    };
    let local = listener
        .local_addr()
        .map(|addr| addr.to_string())
        .unwrap_or_else(|_| format!("{host}:{port}"));
    get_logger("server").info(&format!(
        "listening on http://{local} — provider '{}', api key {}",
        cfg.stt.provider,
        if state.api_key.is_some() {
            "required"
        } else {
            "not required"
        }
    ));

    for incoming in listener.incoming() {
        match incoming {
            Ok(stream) => {
                let state = Arc::clone(&state);
                let peer = stream
                    .peer_addr()
                    .unwrap_or_else(|_| SocketAddr::from(([0, 0, 0, 0], 0)));
                std::thread::spawn(move || handle_connection(stream, peer, state));
            }
            Err(e) => get_logger("server").warning(&format!("accept failed: {e}")),
        }
    }
    0
}

fn handle_connection(stream: TcpStream, peer: SocketAddr, state: Arc<ServerState>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(300)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(60)));
    let mut writer = match stream.try_clone() {
        Ok(writer) => writer,
        Err(e) => {
            get_logger("server").warning(&format!("{peer}: connection failed: {e}"));
            return;
        }
    };
    let request = match read_request(&stream, state.max_body) {
        Ok(Some(request)) => request,
        Ok(None) => return,
        Err(ParseError { status, message }) => {
            get_logger("server").warning(&format!("{peer}: {message}"));
            let _ = send_error(&mut writer, status, "invalid_request", &message);
            return;
        }
    };
    let started = std::time::Instant::now();
    let response = route(&request, &state);
    let status = response.status;
    if let Err(e) = write_response(&mut writer, &request.method, response) {
        get_logger("server").warning(&format!("{peer}: write failed: {e}"));
        return;
    }
    get_logger("server").info(&format!(
        "{peer} {} {} -> {} ({} ms)",
        request.method,
        request.path,
        status,
        started.elapsed().as_millis()
    ));
}

struct Request {
    method: String,
    path: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

struct ParseError {
    status: u16,
    message: String,
}

impl ParseError {
    fn new(status: u16, message: impl Into<String>) -> ParseError {
        ParseError {
            status,
            message: message.into(),
        }
    }
}

struct Response {
    status: u16,
    content_type: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Response {
    fn new(status: u16, content_type: &str, body: impl Into<Vec<u8>>) -> Response {
        Response {
            status,
            content_type: content_type.to_string(),
            headers: Vec::new(),
            body: body.into(),
        }
    }

    fn json(status: u16, value: &serde_json::Value) -> Response {
        let body = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
        Response::new(status, "application/json; charset=utf-8", body)
    }

    fn error(status: u16, kind: &str, message: &str) -> Response {
        Response::json(
            status,
            &json!({"error": {"message": message, "type": kind}}),
        )
    }
}

fn read_request(stream: &TcpStream, max_body: usize) -> Result<Option<Request>, ParseError> {
    let mut reader = BufReader::new(stream);
    let mut header_bytes = 0usize;
    let mut read_line = |reader: &mut BufReader<&TcpStream>| -> Result<Option<String>, ParseError> {
        let mut line = String::new();
        let bytes = reader
            .read_line(&mut line)
            .map_err(|e| ParseError::new(400, format!("could not read the request: {e}")))?;
        if bytes == 0 {
            return Ok(None);
        }
        header_bytes += bytes;
        if header_bytes > MAX_HEADER_BYTES {
            return Err(ParseError::new(431, "request headers are too large"));
        }
        Ok(Some(line))
    };

    let request_line = match read_line(&mut reader)? {
        Some(line) => line,
        None => return Ok(None),
    };
    let request_line = request_line.trim_end_matches(['\r', '\n']);
    let mut parts = request_line.split_whitespace();
    let method = parts
        .next()
        .ok_or_else(|| ParseError::new(400, "missing request method"))?
        .to_ascii_uppercase();
    let target = parts
        .next()
        .ok_or_else(|| ParseError::new(400, "missing request path"))?;
    let path = target
        .split(['?', '#'])
        .next()
        .unwrap_or(target)
        .to_string();

    let mut headers = BTreeMap::new();
    let mut header_count = 0usize;
    loop {
        let Some(line) = read_line(&mut reader)? else {
            return Err(ParseError::new(400, "unexpected end of request headers"));
        };
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            break;
        }
        header_count += 1;
        if header_count > MAX_HEADER_LINES {
            return Err(ParseError::new(431, "too many request headers"));
        }
        if let Some((name, value)) = line.split_once(':') {
            let name = name.trim().to_ascii_lowercase();
            let value = value.trim().to_string();
            headers
                .entry(name)
                .and_modify(|existing: &mut String| {
                    if !existing.is_empty() {
                        existing.push_str(", ");
                    }
                    existing.push_str(&value);
                })
                .or_insert(value);
        }
    }

    if headers
        .get("expect")
        .is_some_and(|value| value.eq_ignore_ascii_case("100-continue"))
    {
        let mut original = stream;
        let _ = original.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
        let _ = original.flush();
    }

    let chunked = headers
        .get("transfer-encoding")
        .is_some_and(|value| value.to_ascii_lowercase().contains("chunked"));
    let body = if chunked {
        read_chunked_body(&mut reader, max_body)?
    } else {
        let length = headers
            .get("content-length")
            .and_then(|value| value.trim().parse::<usize>().ok())
            .unwrap_or(0);
        if length > max_body {
            return Err(ParseError::new(413, "request body is too large"));
        }
        let mut body = vec![0u8; length];
        if length > 0 {
            reader
                .read_exact(&mut body)
                .map_err(|e| ParseError::new(400, format!("could not read the body: {e}")))?;
        }
        body
    };

    Ok(Some(Request {
        method,
        path,
        headers,
        body,
    }))
}

fn read_chunked_body(
    reader: &mut BufReader<&TcpStream>,
    max_body: usize,
) -> Result<Vec<u8>, ParseError> {
    let mut body = Vec::new();
    loop {
        let mut line = String::new();
        let bytes = reader
            .read_line(&mut line)
            .map_err(|e| ParseError::new(400, format!("could not read the chunk size: {e}")))?;
        if bytes == 0 {
            return Err(ParseError::new(400, "unexpected end of chunked body"));
        }
        let size_text = line
            .trim_end_matches(['\r', '\n'])
            .split(';')
            .next()
            .unwrap_or("")
            .trim();
        let size = usize::from_str_radix(size_text, 16)
            .map_err(|_| ParseError::new(400, "invalid chunk size"))?;
        if size == 0 {
            // Consume the trailer (an empty line finishes it).
            loop {
                let mut trailer = String::new();
                let bytes = reader.read_line(&mut trailer).map_err(|e| {
                    ParseError::new(400, format!("could not read the chunk trailer: {e}"))
                })?;
                if bytes == 0 || trailer.trim_end_matches(['\r', '\n']).is_empty() {
                    break;
                }
            }
            return Ok(body);
        }
        if body.len().saturating_add(size) > max_body {
            return Err(ParseError::new(413, "request body is too large"));
        }
        let start = body.len();
        body.resize(start + size, 0);
        reader
            .read_exact(&mut body[start..])
            .map_err(|e| ParseError::new(400, format!("could not read the chunk: {e}")))?;
        let mut crlf = [0u8; 2];
        reader
            .read_exact(&mut crlf)
            .map_err(|e| ParseError::new(400, format!("could not read the chunk end: {e}")))?;
        if &crlf != b"\r\n" {
            return Err(ParseError::new(400, "invalid chunk terminator"));
        }
    }
}

fn write_response(stream: &mut TcpStream, method: &str, response: Response) -> std::io::Result<()> {
    let reason = match response.status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        422 => "Unprocessable Entity",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "OK",
    };
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Headers: Authorization, Content-Type, X-API-Key\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\n",
        response.status,
        reason,
        response.content_type,
        response.body.len()
    );
    for (name, value) in &response.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    if method != "HEAD" && !response.body.is_empty() {
        stream.write_all(&response.body)?;
    }
    stream.flush()
}

fn send_error(
    stream: &mut TcpStream,
    status: u16,
    kind: &str,
    message: &str,
) -> std::io::Result<()> {
    write_response(stream, "GET", Response::error(status, kind, message))
}

fn route(request: &Request, state: &ServerState) -> Response {
    match request.method.as_str() {
        "OPTIONS" => Response::new(204, "text/plain; charset=utf-8", Vec::new()),
        "GET" | "HEAD" => route_get(&request.path),
        "POST" => route_post(request, state),
        _ => Response::error(405, "method_not_allowed", "method not allowed"),
    }
}

fn route_get(path: &str) -> Response {
    match path {
        "/health" | "/healthz" => Response::json(
            200,
            &json!({
                "status": "ok",
                "service": "voicetype",
                "version": crate::VERSION,
            }),
        ),
        "/" | "/v1" => Response::json(
            200,
            &json!({
                "service": "voicetype",
                "version": crate::VERSION,
                "endpoints": {
                    "transcriptions": "/v1/audio/transcriptions",
                    "models": "/v1/models",
                    "health": "/health"
                }
            }),
        ),
        "/v1/models" => Response::json(
            200,
            &json!({
                "object": "list",
                "data": [
                    {"id": "voicetype", "object": "model", "created": 0, "owned_by": "voicetype"},
                    {"id": "whisper-1", "object": "model", "created": 0, "owned_by": "voicetype"}
                ]
            }),
        ),
        _ => Response::error(404, "not_found", "not found"),
    }
}

fn route_post(request: &Request, state: &ServerState) -> Response {
    match request.path.as_str() {
        "/v1/audio/transcriptions" | "/transcriptions" | "/transcribe" => {
            if !authorized(request, state) {
                return Response::error(401, "unauthorized", "invalid or missing API key");
            }
            match transcribe_request(request, state) {
                Ok(response) => response,
                Err(error) => Response::error(error.status, error.kind, &error.message),
            }
        }
        _ => Response::error(404, "not_found", "not found"),
    }
}

fn authorized(request: &Request, state: &ServerState) -> bool {
    let Some(expected) = &state.api_key else {
        return true;
    };
    let token = request
        .headers
        .get("authorization")
        .and_then(|value| {
            let value = value.trim();
            value
                .strip_prefix("Bearer ")
                .or_else(|| value.strip_prefix("bearer "))
        })
        .or_else(|| request.headers.get("x-api-key").map(|value| value.trim()));
    match token {
        Some(token) => constant_time_eq(token.as_bytes(), expected.as_bytes()),
        None => false,
    }
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in left.iter().zip(right) {
        diff |= a ^ b;
    }
    diff == 0
}

struct ApiError {
    status: u16,
    kind: &'static str,
    message: String,
}

impl ApiError {
    fn new(status: u16, kind: &'static str, message: impl Into<String>) -> ApiError {
        ApiError {
            status,
            kind,
            message: message.into(),
        }
    }
}

struct UploadedFile {
    data: Vec<u8>,
    #[allow(dead_code)]
    filename: Option<String>,
}

struct UploadedForm {
    fields: BTreeMap<String, String>,
    file: UploadedFile,
}

fn transcribe_request(request: &Request, state: &ServerState) -> Result<Response, ApiError> {
    let content_type = request
        .headers
        .get("content-type")
        .map(|value| value.as_str())
        .unwrap_or("");
    let lower_type = content_type.to_ascii_lowercase();

    let (fields, file) = if lower_type.starts_with("multipart/form-data") {
        let form = parse_multipart(content_type, &request.body)
            .map_err(|message| ApiError::new(400, "invalid_request", message))?;
        (form.fields, form.file)
    } else if lower_type.starts_with("audio/")
        || lower_type.starts_with("application/octet-stream")
        || lower_type.is_empty()
    {
        (
            BTreeMap::new(),
            UploadedFile {
                data: request.body.clone(),
                filename: Some("audio".to_string()),
            },
        )
    } else {
        return Err(ApiError::new(
            415,
            "unsupported_media_type",
            "send multipart/form-data with a 'file' field, or raw audio bytes",
        ));
    };

    if file.data.is_empty() {
        return Err(ApiError::new(
            400,
            "invalid_request",
            "missing or empty audio file",
        ));
    }
    if file.data.len() > state.max_body {
        return Err(ApiError::new(
            413,
            "payload_too_large",
            "audio is too large",
        ));
    }

    let cfg = config::load_config(None, None)
        .map_err(|e| ApiError::new(500, "configuration_error", e.to_string()))?;

    let pcm = decode_upload(&file.data, file.filename.as_deref())
        .map_err(|message| ApiError::new(400, "invalid_audio", message))?;
    let duration = pcm.len() as f64 / 2.0 / crate::audio::SAMPLE_RATE as f64;

    let mut options = crate::stt::registry::Options::from_config(&cfg.stt);
    if let Some(language) = fields
        .get("language")
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
    {
        options.language = language.to_string();
    }
    let language = options.language.clone();
    let backend = crate::stt::registry::create(&cfg.stt.provider, &options).map_err(|e| {
        ApiError::new(
            503,
            "provider_unavailable",
            format!("the provider '{}' is not available: {e}", cfg.stt.provider),
        )
    })?;
    let result = backend.transcribe(&pcm, None).map_err(stt_error)?;
    let text = match crate::postprocess::Pipeline::new(cfg.postprocess.clone()) {
        Ok(pipeline) => pipeline
            .apply(&result.text)
            .unwrap_or_else(|_| result.text.clone()),
        Err(_) => result.text.clone(),
    };

    let format = fields
        .get("response_format")
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "json".to_string());
    let response = match format.as_str() {
        "json" => Response::json(200, &json!({"text": text})),
        "text" => Response::new(200, "text/plain; charset=utf-8", text.as_bytes().to_vec()),
        "verbose_json" => Response::json(
            200,
            &json!({
                "task": "transcribe",
                "language": language,
                "duration": duration,
                "text": text,
                "segments": [{
                    "id": 0,
                    "seek": 0,
                    "start": 0.0,
                    "end": duration,
                    "text": text
                }]
            }),
        ),
        "srt" => Response::new(
            200,
            "application/x-subrip; charset=utf-8",
            srt(&text, duration),
        ),
        "vtt" => Response::new(200, "text/vtt; charset=utf-8", vtt(&text, duration)),
        other => {
            return Err(ApiError::new(
                400,
                "invalid_request",
                format!(
                "unsupported response_format '{other}' (use json, text, verbose_json, srt or vtt)"
            ),
            ))
        }
    };
    Ok(response)
}

fn stt_error(error: STTError) -> ApiError {
    match error {
        STTError::Network(detail) => ApiError::new(502, "upstream_error", detail),
        STTError::RateLimit(detail) => ApiError::new(429, "rate_limited", detail),
        STTError::Unintelligible(detail) => ApiError::new(
            422,
            "unintelligible",
            if detail.is_empty() {
                "could not understand the audio".to_string()
            } else {
                detail
            },
        ),
        STTError::Unavailable(detail) => ApiError::new(503, "provider_unavailable", detail),
        STTError::Cancelled(detail) => ApiError::new(499, "cancelled", detail),
        STTError::Other(detail) => ApiError::new(500, "transcription_error", detail),
    }
}

fn decode_upload(bytes: &[u8], filename: Option<&str>) -> Result<Vec<u8>, String> {
    let extension = filename
        .and_then(|name| Path::new(name).extension())
        .and_then(|ext| ext.to_str())
        .filter(|ext| {
            !ext.is_empty() && ext.len() <= 8 && ext.chars().all(|c| c.is_ascii_alphanumeric())
        })
        .map(|ext| format!(".{ext}"))
        .unwrap_or_else(|| ".audio".to_string());
    let mut temp = tempfile::Builder::new()
        .prefix("voicetype-upload-")
        .suffix(&extension)
        .tempfile()
        .map_err(|e| format!("the upload could not be stored: {e}"))?;
    std::io::Write::write_all(&mut temp, bytes)
        .map_err(|e| format!("the upload could not be stored: {e}"))?;
    temp.flush()
        .map_err(|e| format!("the upload could not be stored: {e}"))?;
    crate::cli::decode_audio(temp.path())
}

fn srt(text: &str, duration: f64) -> Vec<u8> {
    format!(
        "1\n{} --> {}\n{}\n",
        timestamp(duration, ',', true),
        timestamp(duration, ',', false),
        text
    )
    .into_bytes()
}

fn vtt(text: &str, duration: f64) -> Vec<u8> {
    format!(
        "WEBVTT\n\n00:00:00.000 --> {}\n{}\n",
        timestamp(duration, '.', false),
        text
    )
    .into_bytes()
}

fn timestamp(seconds: f64, separator: char, start: bool) -> String {
    let total_ms = if start {
        0
    } else {
        (seconds.max(0.0) * 1000.0).round() as u64
    };
    let ms = total_ms % 1000;
    let total_seconds = total_ms / 1000;
    let s = total_seconds % 60;
    let m = (total_seconds / 60) % 60;
    let h = total_seconds / 3600;
    format!("{h:02}:{m:02}:{s:02}{separator}{ms:03}")
}

fn parse_multipart(content_type: &str, body: &[u8]) -> Result<UploadedForm, String> {
    let boundary = content_type
        .split(';')
        .skip(1)
        .filter_map(|part| part.trim().split_once('='))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("boundary"))
        .map(|(_, value)| value.trim().trim_matches('"').to_string())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "multipart/form-data has no boundary".to_string())?;
    let delimiter = format!("--{boundary}");
    let delimiter_bytes = delimiter.as_bytes();
    let first = find_bytes(body, delimiter_bytes)
        .ok_or_else(|| "multipart body has no boundary".to_string())?;
    let mut cursor = first + delimiter_bytes.len();
    let mut fields = BTreeMap::new();
    let mut file: Option<UploadedFile> = None;

    loop {
        if body[cursor..].starts_with(b"--") {
            break;
        }
        if body[cursor..].starts_with(b"\r\n") {
            cursor += 2;
        } else if body[cursor..].starts_with(b"\n") {
            cursor += 1;
        } else {
            return Err("multipart part has no header separator".to_string());
        }
        let next_marker = find_bytes(&body[cursor..], format!("\r\n--{boundary}").as_bytes())
            .map(|offset| cursor + offset)
            .ok_or_else(|| "multipart body ended before the final boundary".to_string())?;
        let part = &body[cursor..next_marker];
        let header_end = find_bytes(part, b"\r\n\r\n")
            .ok_or_else(|| "multipart part has no header terminator".to_string())?;
        let header_text = String::from_utf8_lossy(&part[..header_end]);
        let data = &part[header_end + 4..];

        let mut name = None;
        let mut filename = None;
        for line in header_text.lines() {
            let Some((header, value)) = line.split_once(':') else {
                continue;
            };
            if header.trim().eq_ignore_ascii_case("content-disposition") {
                for param in value.split(';').skip(1) {
                    let Some((key, raw_value)) = param.trim().split_once('=') else {
                        continue;
                    };
                    let key = key.trim().to_ascii_lowercase();
                    let raw_value = raw_value.trim().trim_matches('"').to_string();
                    match key.as_str() {
                        "name" => name = Some(raw_value),
                        "filename" => filename = Some(raw_value),
                        _ => {}
                    }
                }
            }
        }
        let Some(name) = name else {
            return Err("multipart part has no name".to_string());
        };
        if name == "file" || filename.is_some() {
            file = Some(UploadedFile {
                data: data.to_vec(),
                filename,
            });
        } else {
            fields.insert(
                name,
                String::from_utf8_lossy(data)
                    .trim_end_matches(['\r', '\n'])
                    .to_string(),
            );
        }
        cursor = next_marker + 2 + delimiter_bytes.len();
    }

    let file = file.ok_or_else(|| "multipart body has no file field".to_string())?;
    Ok(UploadedForm { fields, file })
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_multipart_body_is_read() {
        let body = b"--abc\r\nContent-Disposition: form-data; name=\"language\"\r\n\r\nfa\r\n--abc\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.wav\"\r\nContent-Type: audio/wav\r\n\r\nRIFFdata\r\n--abc--\r\n";
        let form = parse_multipart("multipart/form-data; boundary=abc", body).unwrap();
        assert_eq!(form.fields.get("language").map(String::as_str), Some("fa"));
        assert_eq!(form.file.data, b"RIFFdata");
        assert_eq!(form.file.filename.as_deref(), Some("a.wav"));
    }

    #[test]
    fn the_timestamps_are_formatted() {
        assert_eq!(timestamp(65.5, ',', false), "00:01:05,500");
        assert_eq!(timestamp(0.0, '.', true), "00:00:00.000");
    }
}
