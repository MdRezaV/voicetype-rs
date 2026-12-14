//! The ChatGPT session of VoiceType.
//!
//! The session is the user's own sign-in.  There are three ways in:
//!
//! * `voicetype login` — VoiceType opens the page of the sign-in in the
//!   browser itself, the user signs in with their ChatGPT account and the
//!   session comes back to VoiceType (see [`super::login`]).
//! * `voicetype login --curl <file>` — a request of `chatgpt.com` copied as
//!   a cURL out of the developer tools of the browser.  It carries the token,
//!   the account and the cookies of the browser.
//! * `voicetype codex login` — the Codex CLI signs in and VoiceType takes a
//!   copy of its session (`$CODEX_HOME/auth.json`, by default
//!   `~/.codex/auth.json`).
//!
//! VoiceType keeps its own copy of the session in its own configuration
//! directory, mode 0600, and renews it by itself.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// The credentials of a ChatGPT session.
#[derive(Debug, Clone, PartialEq)]
pub struct Credentials {
    /// The bearer token of the session.
    pub access_token: String,
    /// The ChatGPT account the token belongs to.
    pub account_id: String,
    /// When the token expires (seconds since the epoch); `None` when unknown.
    pub expires_at: Option<f64>,
    /// The cookies of a browser session; empty for the session of the CLI.
    pub cookies: String,
    /// The device id of a browser session; empty for the sign-in of VoiceType.
    pub device_id: String,
    /// The token that renews the session.
    pub refresh_token: String,
}

impl Credentials {
    /// A session with nothing but a token and an account.
    pub fn new(access_token: &str, account_id: &str) -> Credentials {
        Credentials {
            access_token: access_token.to_string(),
            account_id: account_id.to_string(),
            expires_at: jwt_claims(access_token)
                .and_then(|claims| claims.get("exp").and_then(|v| v.as_f64())),
            cookies: String::new(),
            device_id: String::new(),
            refresh_token: String::new(),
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

/// The file the Codex CLI keeps its session in.
pub fn codex_auth_file() -> PathBuf {
    let home = crate::config::expanduser(Path::new("~"));
    match std::env::var("CODEX_HOME") {
        Ok(value) if !value.trim().is_empty() => PathBuf::from(value.trim()).join("auth.json"),
        _ => home.join(".codex").join("auth.json"),
    }
}

/// The file VoiceType keeps its copy of the session in.
pub fn session_file() -> PathBuf {
    crate::config::config_dir().join("chatgpt.json")
}

/// Read the session: VoiceType's own copy first, the Codex CLI's second.
pub fn load_session() -> Result<Credentials, String> {
    let own = session_file();
    if own.exists() {
        match std::fs::read_to_string(&own) {
            Ok(data) => return decode_own(&data),
            Err(e) => {
                crate::log::get_logger("stt.chatgpt")
                    .warning(&format!("the session file could not be read: {e}"));
            }
        }
    }
    // The Codex CLI may be signed in already: its session is good enough to
    // use, so a copy of it is kept and the backend does not depend on the CLI
    // being installed.
    let codex = codex_auth_file();
    let data = std::fs::read_to_string(&codex).map_err(|_| {
        format!(
            "not signed in — run `voicetype login` (or `voicetype codex login`; the Codex CLI keeps its session in {})",
            codex.display()
        )
    })?;
    let credentials = decode_codex(&data)?;
    let _ = save_session(&credentials);
    Ok(credentials)
}

/// Decode the session of the Codex CLI.
pub fn decode_codex(data: &str) -> Result<Credentials, String> {
    let value: Value =
        serde_json::from_str(data).map_err(|e| format!("the session file is broken: {e}"))?;
    if value.get("auth_mode").and_then(|v| v.as_str()) != Some("chatgpt") {
        return Err("the Codex CLI is not signed in with ChatGPT".to_string());
    }
    let tokens = value
        .get("tokens")
        .ok_or_else(|| "the session file has no tokens".to_string())?;
    let token = tokens
        .get("access_token")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "the session file has no access token".to_string())?;
    let account = tokens
        .get("account_id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .or_else(|| account_id_in_token(token))
        .ok_or_else(|| "the session file has no account".to_string())?;
    let mut credentials = Credentials::new(token, &account);
    credentials.expires_at =
        jwt_claims(token).and_then(|claims| claims.get("exp").and_then(|v| v.as_f64()));
    credentials.refresh_token = tokens
        .get("refresh_token")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    Ok(credentials)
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
    let account = value
        .get("account_id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .or_else(|| account_id_in_token(token))
        .ok_or_else(|| "the session file has no account".to_string())?;
    Ok(Credentials {
        access_token: token.to_string(),
        account_id: account,
        expires_at: value.get("expires_at").and_then(|v| v.as_f64()),
        cookies: value
            .get("cookies")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        device_id: value
            .get("device_id")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        refresh_token: value
            .get("refresh_token")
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
        "account_id": credentials.account_id,
        "expires_at": credentials.expires_at,
        "cookies": credentials.cookies,
        "device_id": credentials.device_id,
        "refresh_token": credentials.refresh_token,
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
    let path = session_file();
    match std::fs::remove_file(&path) {
        Ok(()) => true,
        Err(_) => false,
    }
}

/// The claims of a JSON web token.
pub fn jwt_claims(token: &str) -> Option<Value> {
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    let payload = base64_url_decode(parts[1])?;
    serde_json::from_slice(&payload).ok()
}

/// The ChatGPT account inside a token.
pub fn account_id_in_token(token: &str) -> Option<String> {
    let claims = jwt_claims(token)?;
    let auth = claims.get("https://api.openai.com/auth");
    if let Some(id) = auth
        .and_then(|a| a.get("chatgpt_account_id"))
        .and_then(|v| v.as_str())
    {
        return Some(id.to_string());
    }
    claims
        .get("https://api.openai.com/auth/chatgpt_account_id")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

/// Decode a base64url string without padding.
///
/// The alphabet of the URL-safe variant is used: `-` stands for `+` and `_`
/// for `/`.
pub fn base64_url_decode(text: &str) -> Option<Vec<u8>> {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut lookup = [255u8; 256];
    for (index, byte) in TABLE.iter().enumerate() {
        lookup[*byte as usize] = index as u8;
    }
    let mut out: Vec<u8> = Vec::with_capacity(text.len() * 3 / 4);
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for byte in text.bytes() {
        if byte == b'=' {
            break;
        }
        let value = lookup[byte as usize];
        if value == 255 {
            return None;
        }
        buffer = (buffer << 6) | value as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    Some(out)
}

/// The credentials of a browser session, read from a cURL.
///
/// The cURL is the one the developer tools of the browser hand out: it
/// carries the `authorization` header, the `chatgpt-account-id` header and
/// the cookies of the browser.
pub fn decode_curl(curl: &str) -> Result<Credentials, String> {
    let args = curl_args(curl);
    let token = header(&args, "authorization")
        .as_deref()
        .and_then(bearer_token)
        .or_else(|| bearer_token_in_text(curl))
        .ok_or_else(|| "the cURL has no `authorization: Bearer …` header".to_string())?;
    let account = header(&args, "chatgpt-account-id")
        .filter(|value| !value.is_empty())
        .or_else(|| account_id_in_token(&token))
        .ok_or_else(|| {
            "the cURL has no `chatgpt-account-id` header and the token carries no account"
                .to_string()
        })?;
    let cookies = cookie_value(&args).unwrap_or_default();
    let device_id = cookie_value_of(&cookies, "oai-did").unwrap_or_default();
    let mut credentials = Credentials::new(&token, &account);
    credentials.cookies = cookies;
    credentials.device_id = device_id;
    Ok(credentials)
}

/// The bearer token of an `authorization` header.
pub fn bearer_token(header: &str) -> Option<String> {
    let value = header.trim();
    if value.len() < 7 || !value[..6].eq_ignore_ascii_case("bearer") {
        return None;
    }
    if !value.as_bytes()[6].is_ascii_whitespace() {
        return None;
    }
    Some(value[7..].trim().to_string())
}

/// The bearer token of a text that carries the header.
fn bearer_token_in_text(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    let mut position = 0usize;
    while let Some(found) = lower[position..].find("authorization") {
        let start = position + found + "authorization".len();
        let after = text[start..]
            .char_indices()
            .find(|(_, c)| !c.is_ascii_whitespace())
            .map(|(i, _)| start + i)
            .unwrap_or(text.len());
        if text[after..].starts_with(':') {
            let value = &text[after + 1..];
            if let Some(bearer) = value.to_lowercase().find("bearer") {
                let token: String = value[bearer + 6..]
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
                    .collect();
                if !token.is_empty() {
                    return Some(token);
                }
            }
        }
        position = start;
    }
    None
}

/// The value of a header of a cURL.
fn header(args: &[String], name: &str) -> Option<String> {
    let mut index = 0usize;
    while index < args.len() {
        let arg = &args[index];
        let value = match arg.as_str() {
            "-H" | "--header" => {
                index += 1;
                args.get(index).cloned()
            }
            other => other
                .strip_prefix("-H")
                .or_else(|| other.strip_prefix("--header="))
                .map(|v| v.to_string()),
        };
        index += 1;
        let Some(value) = value else { continue };
        if let Some((key, value)) = value.split_once(':') {
            if key.trim().eq_ignore_ascii_case(name) {
                return Some(
                    value
                        .trim()
                        .trim_matches('\'')
                        .trim_matches('"')
                        .to_string(),
                );
            }
        }
    }
    None
}

/// The cookies of a cURL.
fn cookie_value(args: &[String]) -> Option<String> {
    let mut index = 0usize;
    while index < args.len() {
        let arg = &args[index];
        let value = match arg.as_str() {
            "-b" | "--cookie" => {
                index += 1;
                args.get(index).cloned()
            }
            other => other
                .strip_prefix("-b")
                .filter(|v| !v.is_empty())
                .or_else(|| other.strip_prefix("--cookie="))
                .map(|v| v.to_string()),
        };
        index += 1;
        let Some(value) = value else { continue };
        let value = value.trim_matches('\'').trim_matches('"');
        if !value.is_empty() {
            return Some(value.to_string());
        }
    }
    header(args, "cookie")
}

/// One cookie of a cookie string.
pub fn cookie_value_of(cookies: &str, name: &str) -> Option<String> {
    cookies.split(';').find_map(|pair| {
        let (key, value) = pair.trim().split_once('=')?;
        (key == name).then(|| value.trim().to_string())
    })
}

/// The arguments of a cURL, with the quotes and the line breaks resolved.
pub fn curl_args(curl: &str) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut in_word = false;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for c in curl.chars() {
        if escaped {
            if c != '\n' {
                current.push(c);
                in_word = true;
            }
            escaped = false;
            continue;
        }
        if let Some(q) = quote {
            if q == '\'' {
                if c == '\'' {
                    quote = None;
                } else {
                    current.push(c);
                }
            } else if c == '"' {
                quote = None;
            } else if c == '\\' {
                escaped = true;
            } else {
                current.push(c);
            }
        } else {
            match c {
                '\\' => escaped = true,
                '\'' | '"' => {
                    quote = Some(c);
                    in_word = true;
                }
                c if c.is_whitespace() => {
                    if in_word {
                        args.push(std::mem::take(&mut current));
                        in_word = false;
                    }
                }
                c => {
                    current.push(c);
                    in_word = true;
                }
            }
        }
    }
    if in_word {
        args.push(current);
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_claims_of_a_token_are_read() {
        // {"exp": 1797440872, "https://api.openai.com/auth": {"chatgpt_account_id": "abc"}}
        let payload = "eyJleHAiOiAxNzk3NDQwODcyLCAiaHR0cHM6Ly9hcGkub3BlbmFpLmNvbS9hdXRoIjogeyJjaGF0Z3B0X2FjY291bnRfaWQiOiAiYWJjIn19";
        let token = format!("header.{payload}.signature");
        let claims = jwt_claims(&token).expect("the claims");
        assert_eq!(
            claims.get("exp").and_then(|v| v.as_f64()),
            Some(1797440872.0)
        );
        assert_eq!(account_id_in_token(&token).as_deref(), Some("abc"));
    }

    #[test]
    fn a_broken_token_has_no_claims() {
        assert!(jwt_claims("not-a-token").is_none());
        assert!(account_id_in_token("not-a-token").is_none());
    }

    #[test]
    fn our_own_copy_is_decoded() {
        let data = r#"{"access_token": "abc", "account_id": "acct", "expires_at": 42.0}"#;
        let credentials = decode_own(data).expect("the session");
        assert_eq!(credentials.account_id, "acct");
        assert_eq!(credentials.expires_at, Some(42.0));
    }

    #[test]
    fn the_session_of_the_codex_cli_is_decoded() {
        let data = r#"{"auth_mode": "chatgpt", "tokens": {
            "access_token": "abc.def.ghi", "account_id": "the-account",
            "refresh_token": "the-refresh"}}"#;
        let credentials = decode_codex(data).expect("the session");
        assert_eq!(credentials.access_token, "abc.def.ghi");
        assert_eq!(credentials.account_id, "the-account");
        assert_eq!(credentials.refresh_token, "the-refresh");
    }

    #[test]
    fn a_session_of_another_kind_is_not_ours() {
        let data = r#"{"auth_mode": "apikey", "tokens": {"access_token": "abc"}}"#;
        assert!(decode_codex(data).is_err());
    }

    #[test]
    fn a_copied_curl_gives_the_session() {
        let curl = r#"curl 'https://chatgpt.com/backend-api/transcribe' \
  -H 'authorization: Bearer abc.def.ghi' \
  -H 'chatgpt-account-id: the-account' \
  -b '__Secure-next-auth.session-token.0=x; oai-did=device-1; cf_clearance=y'"#;
        let credentials = decode_curl(curl).expect("the session");
        assert_eq!(credentials.access_token, "abc.def.ghi");
        assert_eq!(credentials.account_id, "the-account");
        assert_eq!(credentials.device_id, "device-1");
        assert!(credentials.cookies.contains("cf_clearance"));
    }

    #[test]
    fn a_curl_without_a_token_is_refused() {
        assert!(decode_curl("curl https://chatgpt.com").is_err());
    }

    #[test]
    fn the_arguments_of_a_curl_are_split() {
        let args = curl_args("curl -H 'a: b' --data 'x y' \"https://example.com\"");
        assert_eq!(args[0], "curl");
        assert!(args.contains(&"a: b".to_string()));
        assert!(args.contains(&"x y".to_string()));
        assert!(args.contains(&"https://example.com".to_string()));
    }
}
