//! The gapGPT session of VoiceType.
//!
//! gapGPT's web application signs in with a username and a password (or a
//! phone SMS code).  Its API authenticates a browser session with a bearer
//! token bound to the random `__Host-gap_dk` device cookie, and protects
//! writes with a CSRF token from `/api/v1/auth/session`.
//!
//! There are three ways in:
//!
//! * `voicetype login --gapgpt` asks for the username and password and
//!   stores the tokens it gets back.
//! * `voicetype login --gapgpt --curl <file>` reads a request copied as a
//!   cURL out of the developer tools of the browser — it carries the
//!   `accessToken` and `__Host-gap_dk` cookies.
//! * `voicetype login --gapgpt --har <file>` reads an exported HAR archive
//!   of the browser instead of a cURL.
//!
//! Like the ChatGPT session, VoiceType keeps its own copy of the session in
//! its own configuration directory, mode 0600.

use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{json, Value};

use super::session::{self, cookie_value_of};

/// The origin of the service.
pub const ORIGIN: &str = "https://gapgpt.ir";

/// The base of the API.
pub const API_BASE: &str = "https://gapgpt.ir/api/v1";

/// The endpoint that hands out a CSRF token and its cookie.
pub const SESSION_ENDPOINT: &str = "https://gapgpt.ir/api/v1/auth/session";

/// The endpoint of the password sign-in.
pub const LOGIN_ENDPOINT: &str = "https://gapgpt.ir/api/v1/login_password";

/// The endpoint that renews an access token.
pub const REFRESH_ENDPOINT: &str = "https://gapgpt.ir/api/v1/token/refresh";

/// The cookie of the device key the token is bound to.
pub const DEVICE_COOKIE: &str = "__Host-gap_dk";

/// The origin the requests come from.
pub const REFERER: &str = "https://gapgpt.ir/chat";

/// The user agent the service expects.
pub const USER_AGENT: &str =
    "Mozilla/5.0 (X11; Linux x86_64; rv:161.0) Gecko/20100101 Firefox/161.0";

/// The credentials of a gapGPT session.
#[derive(Debug, Clone, PartialEq)]
pub struct Credentials {
    /// The bearer token of the session.
    pub access_token: String,
    /// The token that renews the session.
    pub refresh_token: String,
    /// When the access token expires (seconds since the epoch).
    pub expires_at: Option<f64>,
    /// The value of the `__Host-gap_dk` device cookie.
    pub device_key: String,
    /// The account the token belongs to (its `user_id` claim).
    pub account: String,
}

impl Credentials {
    /// The session of a token, its refresh token and its device key.
    pub fn from_parts(access_token: &str, refresh_token: &str, device_key: &str) -> Credentials {
        let claims = session::jwt_claims(access_token);
        let expires_at = claims
            .as_ref()
            .and_then(|claims| claims.get("exp").and_then(|v| v.as_f64()));
        let account = claims
            .as_ref()
            .and_then(|claims| claims.get("user_id").and_then(|v| v.as_str()))
            .unwrap_or_default()
            .to_string();
        Credentials {
            access_token: access_token.to_string(),
            refresh_token: refresh_token.to_string(),
            expires_at,
            device_key: device_key.to_string(),
            account,
        }
    }

    /// Whether the token is about to expire and has to be renewed.
    pub fn needs_refresh(&self) -> bool {
        match self.expires_at {
            Some(expiry) => expiry - now() < 60.0,
            None => false,
        }
    }

    /// Whether the token is already expired.
    pub fn expired(&self) -> bool {
        match self.expires_at {
            Some(expiry) => expiry <= now(),
            None => false,
        }
    }
}

/// The seconds since the epoch.
fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// The file VoiceType keeps its copy of the session in.
pub fn session_file() -> PathBuf {
    crate::config::config_dir().join("gapgpt.json")
}

/// Read the session of VoiceType.
pub fn load_session() -> Result<Credentials, String> {
    let own = session_file();
    let data = std::fs::read_to_string(&own).map_err(|_| {
        format!(
            "not signed in to gapGPT — run `voicetype login --gapgpt` (the session is kept in {})",
            own.display()
        )
    })?;
    decode_own(&data)
}

/// Decode VoiceType's own copy of a session.
pub fn decode_own(data: &str) -> Result<Credentials, String> {
    let value: Value =
        serde_json::from_str(data).map_err(|e| format!("the session file is broken: {e}"))?;
    let token = value
        .get("access_token")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "the session file has no access token".to_string())?;
    Ok(Credentials {
        access_token: token.to_string(),
        refresh_token: value
            .get("refresh_token")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        expires_at: value
            .get("expires_at")
            .and_then(|v| v.as_f64())
            .or_else(|| {
                session::jwt_claims(token)
                    .and_then(|claims| claims.get("exp").and_then(|v| v.as_f64()))
            }),
        device_key: value
            .get("device_key")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        account: value
            .get("account")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
    })
}

/// Write VoiceType's own copy of the session.
pub fn save_session(credentials: &Credentials) -> Result<(), String> {
    let path = session_file();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("the configuration directory could not be created: {e}"))?;
    }
    let value = json!({
        "access_token": credentials.access_token,
        "refresh_token": credentials.refresh_token,
        "expires_at": credentials.expires_at,
        "device_key": credentials.device_key,
        "account": credentials.account,
    });
    let data = serde_json::to_string_pretty(&value)
        .map_err(|e| format!("the session could not be written: {e}"))?;
    std::fs::write(&path, data).map_err(|e| format!("the session could not be written: {e}"))?;
    // The session is a secret: only the user may read it.
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    Ok(())
}

/// Remove the session of VoiceType.
pub fn clear_session() -> bool {
    std::fs::remove_file(session_file()).is_ok()
}

/// A CSRF token and the cookie secret it was derived from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Csrf {
    pub token: String,
    pub cookie: String,
}

/// Fetch a fresh CSRF token from the session endpoint.
pub fn fetch_csrf(client: &reqwest::blocking::Client, device_key: &str) -> Result<Csrf, String> {
    let mut request = client
        .get(SESSION_ENDPOINT)
        .header("Accept", "application/json, text/plain, */*")
        .header("Accept-Language", "en-US,en;q=0.9")
        .header("User-Agent", USER_AGENT)
        .header("Origin", ORIGIN)
        .header("Referer", REFERER);
    if !device_key.is_empty() {
        request = request.header("Cookie", format!("{DEVICE_COOKIE}={device_key}"));
    }
    let mut response = request
        .send()
        .map_err(|e| format!("the gapGPT session could not be reached: {e}"))?;
    let status = response.status().as_u16();
    let set_cookies: Vec<String> = response
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|value| value.to_str().ok().map(|s| s.to_string()))
        .collect();
    let mut text = String::new();
    if let Err(e) = response.read_to_string(&mut text) {
        return Err(format!("the gapGPT session answer could not be read: {e}"));
    }
    if !(200..300).contains(&status) {
        return Err(format!(
            "the gapGPT CSRF request was refused (HTTP {status}): {text}"
        ));
    }
    let value: Value = serde_json::from_str(&text)
        .map_err(|e| format!("the gapGPT session answer could not be read: {e}"))?;
    let token = value
        .get("csrf_token")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "the gapGPT session answer carried no CSRF token".to_string())?
        .to_string();
    let cookie = set_cookies
        .iter()
        .find_map(|header| csrf_cookie_of(header))
        .ok_or_else(|| "the gapGPT session answer carried no CSRF cookie".to_string())?;
    Ok(Csrf { token, cookie })
}

/// The `csrftoken` value of a `Set-Cookie` header.
pub fn csrf_cookie_of(header: &str) -> Option<String> {
    for pair in header.split(';') {
        let pair = pair.trim();
        if let Some(value) = pair.strip_prefix("csrftoken=") {
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

/// The cookie header of a request.
pub fn cookie_header(credentials: &Credentials, csrf: &Csrf) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !credentials.device_key.is_empty() {
        parts.push(format!("{DEVICE_COOKIE}={}", credentials.device_key));
    }
    parts.push(format!("csrftoken={}", csrf.cookie));
    parts.join("; ")
}

/// A new random value for the `__Host-gap_dk` cookie (32 bytes, base64url).
pub fn generate_device_key() -> String {
    let mut bytes = [0u8; 32];
    if let Ok(mut handle) = std::fs::File::open("/dev/urandom") {
        let _ = handle.read_exact(&mut bytes);
    }
    base64_url(&bytes)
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

/// Sign in with a username and a password.
pub fn login_password(username: &str, password: &str) -> Result<Credentials, String> {
    let device_key = generate_device_key();
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("the request could not be built: {e}"))?;
    let csrf = fetch_csrf(&client, &device_key)?;
    let credentials = Credentials {
        access_token: String::new(),
        refresh_token: String::new(),
        expires_at: None,
        device_key: device_key.clone(),
        account: String::new(),
    };
    let body = json!({
        "username": username.trim().to_lowercase(),
        "password": password,
    });
    let response = client
        .post(LOGIN_ENDPOINT)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/plain, */*")
        .header("Accept-Language", "en-US,en;q=0.9")
        .header("User-Agent", USER_AGENT)
        .header("Origin", ORIGIN)
        .header("Referer", REFERER)
        .header("X-Auth-Cookie", "1")
        .header("X-CSRFToken", &csrf.token)
        .header("Cookie", cookie_header(&credentials, &csrf))
        .body(body.to_string())
        .send();
    let mut response = match response {
        Ok(response) => response,
        Err(e) => return Err(format!("the gapGPT sign-in could not be reached: {e}")),
    };
    let status = response.status().as_u16();
    let mut text = String::new();
    if let Err(e) = response.read_to_string(&mut text) {
        return Err(format!("the gapGPT sign-in answer could not be read: {e}"));
    }
    if !(200..300).contains(&status) {
        return Err(signin_error(status, &text));
    }
    let value: Value = serde_json::from_str(&text)
        .map_err(|e| format!("the gapGPT sign-in answer could not be read: {e}"))?;
    if value.get("status").and_then(|v| v.as_str()) != Some("ok") {
        let message = value
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("the sign-in was refused");
        return Err(format!("the gapGPT sign-in failed: {message}"));
    }
    let access = value
        .get("access_token")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "the gapGPT sign-in carried no access token".to_string())?;
    let refresh = value
        .get("refresh_token")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    Ok(Credentials::from_parts(access, refresh, &device_key))
}

/// A readable error for a refused sign-in answer.
fn signin_error(status: u16, text: &str) -> String {
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        if let Some(message) = value.get("message").and_then(|v| v.as_str()) {
            return format!("the gapGPT sign-in failed: {message}");
        }
    }
    format!("the gapGPT sign-in was refused (HTTP {status}): {text}")
}

/// Renew the session with the refresh token.
pub fn refresh(credentials: &Credentials) -> Result<Credentials, String> {
    if credentials.refresh_token.is_empty() {
        return Err("the session cannot be renewed — sign in again".to_string());
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("the request could not be built: {e}"))?;
    let csrf = fetch_csrf(&client, &credentials.device_key)?;
    let body = json!({ "refresh": credentials.refresh_token });
    let response = client
        .post(REFRESH_ENDPOINT)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/plain, */*")
        .header("Accept-Language", "en-US,en;q=0.9")
        .header("User-Agent", USER_AGENT)
        .header("Origin", ORIGIN)
        .header("Referer", REFERER)
        .header("X-Auth-Cookie", "1")
        .header("X-CSRFToken", &csrf.token)
        .header("Cookie", cookie_header(credentials, &csrf))
        .body(body.to_string())
        .send();
    let mut response = match response {
        Ok(response) => response,
        Err(e) => return Err(format!("the gapGPT refresh could not be reached: {e}")),
    };
    let status = response.status().as_u16();
    let mut text = String::new();
    if let Err(e) = response.read_to_string(&mut text) {
        return Err(format!("the gapGPT refresh answer could not be read: {e}"));
    }
    if !(200..300).contains(&status) {
        return Err(format!(
            "the gapGPT refresh was refused (HTTP {status}): {text}"
        ));
    }
    let value: Value = serde_json::from_str(&text)
        .map_err(|e| format!("the gapGPT refresh answer could not be read: {e}"))?;
    let access = value
        .get("access")
        .or_else(|| value.get("access_token"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "the gapGPT refresh carried no access token".to_string())?;
    let refresh_token = value
        .get("refresh")
        .or_else(|| value.get("refresh_token"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(&credentials.refresh_token);
    let mut renewed = Credentials::from_parts(access, refresh_token, &credentials.device_key);
    if renewed.account.is_empty() {
        renewed.account = credentials.account.clone();
    }
    save_session(&renewed)?;
    Ok(renewed)
}

/// The credentials of a cURL copied from the browser.
pub fn decode_curl(curl: &str) -> Result<Credentials, String> {
    let args = session::curl_args(curl);
    let cookies = session::cookie_value(&args).unwrap_or_default();
    let token = cookie_value_of(&cookies, "accessToken")
        .or_else(|| cookie_value_of(&cookies, "access_token"))
        .or_else(|| {
            session::header(&args, "authorization").and_then(|value| session::bearer_token(&value))
        })
        .ok_or_else(|| "the cURL has no gapGPT `accessToken` cookie".to_string())?;
    let refresh_token = cookie_value_of(&cookies, "refreshToken").unwrap_or_default();
    let device_key = cookie_value_of(&cookies, DEVICE_COOKIE).unwrap_or_default();
    Ok(Credentials::from_parts(&token, &refresh_token, &device_key))
}

/// The credentials of a request inside a HAR archive.
pub fn decode_har(text: &str) -> Result<Credentials, String> {
    let value: Value =
        serde_json::from_str(text).map_err(|e| format!("the HAR file could not be read: {e}"))?;
    let entries = value
        .pointer("/log/entries")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "the HAR file has no log.entries".to_string())?;
    let mut fallback: Option<Credentials> = None;
    for entry in entries {
        let Some(request) = entry.get("request") else {
            continue;
        };
        let url = request
            .get("url")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let cookie = har_cookie_header(request);
        let token = cookie_value_of(&cookie, "accessToken")
            .or_else(|| cookie_value_of(&cookie, "access_token"))
            .or_else(|| {
                har_header(request, "authorization").and_then(|v| session::bearer_token(&v))
            });
        let Some(token) = token else { continue };
        let refresh_token = cookie_value_of(&cookie, "refreshToken").unwrap_or_default();
        let device_key = cookie_value_of(&cookie, DEVICE_COOKIE).unwrap_or_default();
        let credentials = Credentials::from_parts(&token, &refresh_token, &device_key);
        if url.contains("/transcribe_audio") {
            return Ok(credentials);
        }
        if fallback.is_none() {
            fallback = Some(credentials);
        }
    }
    fallback.ok_or_else(|| {
        "the HAR file has no gapGPT session (no request carries an accessToken cookie)".to_string()
    })
}

/// The cookies of a HAR request, as one header value.
fn har_cookie_header(request: &Value) -> String {
    if let Some(cookie) = har_header(request, "cookie") {
        if !cookie.trim().is_empty() {
            return cookie;
        }
    }
    let mut pairs: Vec<String> = Vec::new();
    if let Some(cookies) = request.get("cookies").and_then(|v| v.as_array()) {
        for cookie in cookies {
            let name = cookie.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let value = cookie.get("value").and_then(|v| v.as_str()).unwrap_or("");
            if !name.is_empty() {
                pairs.push(format!("{name}={value}"));
            }
        }
    }
    pairs.join("; ")
}

/// One header of a HAR request.
fn har_header(request: &Value, name: &str) -> Option<String> {
    let headers = request.get("headers").and_then(|v| v.as_array())?;
    for header in headers {
        let key = header.get("name").and_then(|v| v.as_str()).unwrap_or("");
        if key.eq_ignore_ascii_case(name) {
            return header
                .get("value")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_har_gives_the_session() {
        let har = r#"{"log":{"entries":[{"request":{
            "url":"https://gapgpt.ir/api/v1/transcribe_audio",
            "headers":[
                {"name":"Cookie","value":"__Host-gap_dk=the-device; csrftoken=x; accessToken=the-token"}
            ]
        }}]}}"#;
        let credentials = decode_har(har).expect("the session");
        assert_eq!(credentials.access_token, "the-token");
        assert_eq!(credentials.device_key, "the-device");
    }

    #[test]
    fn a_har_without_a_session_is_refused() {
        let har = r#"{"log":{"entries":[{"request":{"url":"https://gapgpt.ir/","headers":[]}}]}}"#;
        assert!(decode_har(har).is_err());
        assert!(decode_har("{}").is_err());
    }

    #[test]
    fn a_copied_curl_gives_the_session() {
        let curl = r#"curl 'https://gapgpt.ir/api/v1/transcribe_audio' \
  -b '__Host-gap_dk=device-1; accessToken=token-1; refreshToken=refresh-1'"#;
        let credentials = decode_curl(curl).expect("the session");
        assert_eq!(credentials.access_token, "token-1");
        assert_eq!(credentials.refresh_token, "refresh-1");
        assert_eq!(credentials.device_key, "device-1");
    }

    #[test]
    fn a_curl_without_a_token_is_refused() {
        assert!(decode_curl("curl https://gapgpt.ir").is_err());
    }

    #[test]
    fn our_own_copy_is_decoded() {
        let data = r#"{"access_token":"abc","refresh_token":"r","expires_at":42.0,"device_key":"dk","account":"user"}"#;
        let credentials = decode_own(data).expect("the session");
        assert_eq!(credentials.access_token, "abc");
        assert_eq!(credentials.refresh_token, "r");
        assert_eq!(credentials.expires_at, Some(42.0));
        assert_eq!(credentials.device_key, "dk");
        assert_eq!(credentials.account, "user");
    }

    #[test]
    fn the_session_file_is_voicetypes_own() {
        assert!(session_file().to_string_lossy().contains("voicetype"));
        assert!(session_file().to_string_lossy().ends_with("gapgpt.json"));
    }

    #[test]
    fn the_csrf_cookie_is_read() {
        assert_eq!(
            csrf_cookie_of("csrftoken=abc; expires=Mon; Path=/; Secure"),
            Some("abc".to_string())
        );
        assert_eq!(csrf_cookie_of("did=1; Path=/"), None);
    }

    #[test]
    fn the_device_key_is_a_fresh_43_character_value() {
        let first = generate_device_key();
        let second = generate_device_key();
        assert_eq!(first.len(), 43);
        assert_ne!(first, second);
        assert!(first
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
    }
}
