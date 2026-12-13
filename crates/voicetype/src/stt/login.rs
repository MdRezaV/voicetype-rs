//! The sign-in with ChatGPT.
//!
//! VoiceType has its own login: it opens the page of the sign-in in the
//! browser, the user signs in with their ChatGPT account, and the callback
//! of the browser brings the session back to VoiceType.  The session is
//! kept in VoiceType's own configuration directory and is renewed by
//! itself — no other program is involved and no session of another program
//! is read.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::session::{self, Credentials};

/// The endpoint of the sign-in.
pub const AUTHORIZE_URL: &str = "https://auth.openai.com/oauth/authorize";

/// The endpoint of the tokens.
pub const TOKEN_URL: &str = "https://auth.openai.com/oauth/token";

/// The client the sign-in belongs to.
pub const CLIENT_ID: &str = "app_EMoamEEZ73f0CkXaXp7hrann";

/// What the sign-in asks for.
pub const SCOPE: &str = "openid profile email offline_access";

/// How long the sign-in waits for the browser.
pub const TIMEOUT: Duration = Duration::from_secs(300);

/// The name of the client the endpoint is told about.
pub const ORIGINATOR: &str = "voicetype";

/// The pair of a proof key: the verifier is kept, the challenge is sent.
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

impl Default for Pkce {
    fn default() -> Pkce {
        Pkce::new()
    }
}

impl Pkce {
    /// A new pair.
    pub fn new() -> Pkce {
        let verifier = random_string(48);
        let challenge = base64_url(&sha256(verifier.as_bytes()));
        Pkce {
            verifier,
            challenge,
        }
    }
}

/// A random string of the given length.
///
/// The kernel has the randomness; the sign-in needs a proof that only this
/// process knows, and a guessable one would be no proof at all.
fn random_string(length: usize) -> String {
    let mut bytes = vec![0u8; length];
    if let Ok(mut handle) = std::fs::File::open("/dev/urandom") {
        let _ = handle.read_exact(&mut bytes);
    }
    base64_url(&bytes)
}

/// The SHA-256 of some bytes.
///
/// The digest is only used for the challenge of the sign-in; the crate of
/// the workspace has one, and a hand-rolled one would be worse.
fn sha256(bytes: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).into()
}

/// The base64url form of some bytes, without padding.
fn base64_url(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for byte in bytes {
        buffer = (buffer << 8) | *byte as u32;
        bits += 8;
        while bits >= 6 {
            bits -= 6;
            out.push(TABLE[((buffer >> bits) & 0x3f) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(TABLE[((buffer << (6 - bits)) & 0x3f) as usize] as char);
    }
    out
}

/// The address of the sign-in.
pub fn authorize_url(redirect_uri: &str, challenge: &str, state: &str) -> String {
    format!(
        "{AUTHORIZE_URL}?response_type=code\
         &client_id={CLIENT_ID}\
         &redirect_uri={redirect_uri}\
         &code_challenge={challenge}\
         &code_challenge_method=S256\
         &state={state}\
         &scope={scope}\
         &id_token_add_organizations=true\
         &originator={ORIGINATOR}",
        redirect_uri = url_encode(redirect_uri),
        scope = url_encode(SCOPE),
    )
}

/// The percent-encoding of a value.
pub fn url_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// The code of the callback, and the state that came with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Callback {
    pub code: String,
    pub state: String,
    pub error: String,
}

/// Read the query of a request line.
pub fn parse_callback(request: &str) -> Option<Callback> {
    // The request line is "GET /path?query HTTP/1.1" — the path is the
    // second word of it.
    let mut words = request.split_whitespace();
    words.next()?;
    let path = words.next()?;
    let query = path.split_once('?')?.1;
    let mut code = String::new();
    let mut state = String::new();
    let mut error = String::new();
    for pair in query.split('&') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        let value = percent_decode(value);
        match key {
            "code" => code = value,
            "state" => state = value,
            "error" => error = value,
            _ => {}
        }
    }
    if code.is_empty() && error.is_empty() {
        return None;
    }
    Some(Callback { code, state, error })
}

/// The percent-decoding of a value.
pub fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(byte) => {
                        out.push(byte);
                        index += 3;
                    }
                    Err(_) => {
                        out.push(bytes[index]);
                        index += 1;
                    }
                }
            }
            other => {
                out.push(other);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

/// The page the browser shows when the sign-in is through.
const DONE_PAGE: &str = "<!doctype html><html><head><meta charset=\"utf-8\">\
<title>VoiceType</title></head><body style=\"font-family: sans-serif; padding: 3rem\">\
<h1>VoiceType is signed in</h1><p>The transcription can use your ChatGPT account now. \
You can close this tab.</p></body></html>";

/// The page the browser shows when the sign-in failed.
const FAILED_PAGE: &str = "<!doctype html><html><head><meta charset=\"utf-8\">\
<title>VoiceType</title></head><body style=\"font-family: sans-serif; padding: 3rem\">\
<h1>The sign-in failed</h1><p>VoiceType could not sign in. You can close this tab.</p>\
</body></html>";

/// Sign in with ChatGPT.
///
/// The browser is opened at the page of the sign-in — `on_url` is called
/// with its address — and the function returns when the user is signed in.
pub fn login(on_url: impl Fn(&str)) -> Result<Credentials, String> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("the local port could not be opened: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("the local port could not be read: {e}"))?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}/auth/callback");

    let pkce = Pkce::new();
    let state = random_string(24);
    let url = authorize_url(&redirect_uri, &pkce.challenge, &state);
    on_url(&url);

    let code = wait_for_callback(listener, &state, TIMEOUT)?;
    let tokens = exchange_code(&code, &redirect_uri, &pkce.verifier)?;
    let credentials = credentials_of(&tokens)?;
    session::save_session(&credentials)?;
    Ok(credentials)
}

/// Wait for the callback of the browser.
fn wait_for_callback(
    listener: TcpListener,
    state: &str,
    timeout: Duration,
) -> Result<String, String> {
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("the local port could not be prepared: {e}"))?;
    let start = Instant::now();
    loop {
        if start.elapsed() > timeout {
            return Err("the sign-in was not finished in time".to_string());
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                stream.set_nonblocking(false).ok();
                let mut buffer = [0u8; 4096];
                let read = stream.read(&mut buffer).unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).to_string();
                let Some(callback) = parse_callback(&request) else {
                    // Something else (a favicon, say) knocked on the door.
                    continue;
                };
                if !callback.error.is_empty() {
                    let page = FAILED_PAGE;
                    respond(&mut stream, page);
                    return Err(format!("the sign-in failed: {}", callback.error));
                }
                if callback.state != state {
                    respond(&mut stream, FAILED_PAGE);
                    return Err("the sign-in carried the wrong state".to_string());
                }
                respond(&mut stream, DONE_PAGE);
                return Ok(callback.code);
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(format!("the local port stopped listening: {e}")),
        }
    }
}

/// The answer of the local port.
fn respond(stream: &mut std::net::TcpStream, page: &str) {
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
        page.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

/// The tokens of a sign-in.
#[derive(Debug, Clone, PartialEq)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: Option<f64>,
}

impl Tokens {
    /// The tokens of an answer of the endpoint.
    pub fn from_json(body: &str) -> Result<Tokens, String> {
        let value: Value = serde_json::from_str(body)
            .map_err(|e| format!("the answer of the sign-in could not be read: {e}"))?;
        if let Some(error) = value.get("error") {
            let message = error
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown")
                .to_string();
            return Err(format!("the sign-in failed: {message}"));
        }
        let access_token = value
            .get("access_token")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "the answer of the sign-in carried no token".to_string())?
            .to_string();
        let refresh_token = value
            .get("refresh_token")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let expires_at = value
            .get("expires_in")
            .and_then(|v| v.as_f64())
            .map(|seconds| now() + seconds);
        Ok(Tokens {
            access_token,
            refresh_token,
            expires_at,
        })
    }
}

/// The seconds since the epoch.
fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// The credentials of a set of tokens.
fn credentials_of(tokens: &Tokens) -> Result<Credentials, String> {
    let account = session::account_id_in_token(&tokens.access_token)
        .ok_or_else(|| "the sign-in carried no ChatGPT account".to_string())?;
    let mut credentials = Credentials::new(&tokens.access_token, &account);
    credentials.refresh_token = tokens.refresh_token.clone();
    credentials.expires_at = tokens.expires_at.or_else(|| {
        session::jwt_claims(&tokens.access_token)
            .and_then(|claims| claims.get("exp").and_then(|v| v.as_f64()))
    });
    Ok(credentials)
}

/// Trade the code of the callback for the tokens.
pub fn exchange_code(code: &str, redirect_uri: &str, verifier: &str) -> Result<Tokens, String> {
    let body = json!({
        "client_id": CLIENT_ID,
        "grant_type": "authorization_code",
        "code": code,
        "redirect_uri": redirect_uri,
        "code_verifier": verifier,
        "originator": ORIGINATOR,
    });
    let response = post_token(&body)?;
    Tokens::from_json(&response)
}

/// Renew the session with the refresh token.
pub fn refresh(credentials: &Credentials) -> Result<Credentials, String> {
    if credentials.refresh_token.is_empty() {
        return Err("the session cannot be renewed — sign in again".to_string());
    }
    let body = json!({
        "client_id": CLIENT_ID,
        "grant_type": "refresh_token",
        "refresh_token": credentials.refresh_token,
        "scope": SCOPE,
        "originator": ORIGINATOR,
    });
    let response = post_token(&body)?;
    let tokens = Tokens::from_json(&response)?;
    let mut renewed = credentials_of(&tokens)?;
    // The endpoint does not always send a new refresh token: the old one
    // stays good.
    if tokens.refresh_token.is_empty() {
        renewed.refresh_token = credentials.refresh_token.clone();
    }
    session::save_session(&renewed)?;
    Ok(renewed)
}

/// One request to the endpoint of the tokens.
fn post_token(body: &Value) -> Result<String, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("the request could not be built: {e}"))?;
    let response = client
        .post(TOKEN_URL)
        .header("Content-Type", "application/json")
        .header("originator", ORIGINATOR)
        .body(serde_json::to_string(body).unwrap_or_default())
        .send();
    let mut response = match response {
        Ok(response) => response,
        Err(e) => return Err(format!("the sign-in could not be reached: {e}")),
    };
    let status = response.status().as_u16();
    let mut text = String::new();
    if let Err(e) = response.read_to_string(&mut text) {
        return Err(format!("the answer of the sign-in could not be read: {e}"));
    }
    if !(200..300).contains(&status) {
        return Err(format!("the sign-in was refused (HTTP {status}): {text}"));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_of_the_sign_in_carries_the_proof() {
        let url = authorize_url(
            "http://127.0.0.1:1234/auth/callback",
            "the-challenge",
            "the-state",
        );
        assert!(url.starts_with(AUTHORIZE_URL));
        assert!(url.contains("client_id=app_EMoamEEZ73f0CkXaXp7hrann"));
        assert!(url.contains("code_challenge=the-challenge"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("state=the-state"));
        assert!(url.contains("originator=voicetype"));
        assert!(url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A1234%2Fauth%2Fcallback"));
    }

    #[test]
    fn the_callback_is_read() {
        let callback = parse_callback(
            "GET /auth/callback?code=the-code&state=the-state HTTP/1.1\r\nHost: localhost\r\n\r\n",
        )
        .expect("the callback");
        assert_eq!(callback.code, "the-code");
        assert_eq!(callback.state, "the-state");
        assert!(callback.error.is_empty());
    }

    #[test]
    fn a_callback_with_an_error_is_read() {
        let callback =
            parse_callback("GET /auth/callback?error=access_denied HTTP/1.1").expect("it");
        assert_eq!(callback.error, "access_denied");
        assert!(callback.code.is_empty());
    }

    #[test]
    fn a_request_that_is_not_a_callback_is_ignored() {
        assert!(parse_callback("GET /favicon.ico HTTP/1.1").is_none());
    }

    #[test]
    fn the_tokens_are_read() {
        let tokens =
            Tokens::from_json(r#"{"access_token":"a.b.c","refresh_token":"r","expires_in":3600}"#)
                .expect("the tokens");
        assert_eq!(tokens.access_token, "a.b.c");
        assert_eq!(tokens.refresh_token, "r");
        assert!(tokens.expires_at.is_some());
    }

    #[test]
    fn an_answer_with_an_error_is_an_error() {
        assert!(Tokens::from_json(r#"{"error":{"message":"nope"}}"#).is_err());
        assert!(Tokens::from_json("{}").is_err());
    }

    #[test]
    fn the_values_are_encoded() {
        assert_eq!(
            url_encode("http://127.0.0.1:1/x"),
            "http%3A%2F%2F127.0.0.1%3A1%2Fx"
        );
        assert_eq!(percent_decode("a%20b+c"), "a b c");
    }
}
