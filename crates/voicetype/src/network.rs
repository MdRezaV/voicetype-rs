//! Outbound network settings: HTTP(S) and SOCKS proxy for every service VoiceType talks to
//! (Google speech, Google Cloud, model downloads).
//!
//! Priority: `[network] proxy` in config  >  `VOICETYPE_PROXY`  >  the standard `HTTP(S)_PROXY` /
//! `ALL_PROXY` environment variables.

use std::collections::BTreeMap;

use crate::log::get_logger;

pub const ENV_PROXY: &str = "VOICETYPE_PROXY";
pub const HTTP_SCHEMES: [&str; 2] = ["http", "https"];
pub const SOCKS_SCHEMES: [&str; 4] = ["socks4", "socks4a", "socks5", "socks5h"];
pub const CHECK_URL: &str = "https://www.google.com/generate_204";

const PROXY_ENV: [&str; 6] = [
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
];

/// Invalid or unusable proxy setting (the message is user-facing).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyError(pub String);

impl std::fmt::Display for ProxyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ProxyError {}

/// A parsed proxy setting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxySpec {
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
}

impl ProxySpec {
    pub fn is_socks(&self) -> bool {
        SOCKS_SCHEMES.contains(&self.scheme.as_str())
    }

    /// The proxy as a URL.
    pub fn url(&self) -> String {
        let mut auth = String::new();
        if let Some(username) = &self.username {
            auth.push_str(&quote(username, ""));
            if let Some(password) = &self.password {
                auth.push(':');
                auth.push_str(&quote(password, ""));
            }
            auth.push('@');
        }
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        format!("{}://{}{host}:{}", self.scheme, auth, self.port)
    }

    /// Safe to log: never includes the password.
    pub fn redacted(&self) -> String {
        let user = match &self.username {
            Some(username) => format!("{username}:***@"),
            None => String::new(),
        };
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        format!("{}://{}{host}:{}", self.scheme, user, self.port)
    }
}

// ------------------------------------------------------------------ URL parsing

/// The parts of a URL, as Python's `urllib.parse.urlsplit` reports them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UrlParts {
    pub scheme: String,
    pub netloc: String,
    pub path: String,
    pub query: String,
    pub fragment: String,
}

impl UrlParts {
    /// The host name (lower-cased, without the brackets of an IPv6 address).
    pub fn hostname(&self) -> Option<String> {
        let (host, _) = self.hostinfo();
        if host.is_empty() {
            return None;
        }
        // A scoped IPv6 address keeps its zone id as it is.
        let (host, percent, zone) = match host.split_once('%') {
            Some((h, z)) => (h, "%", z),
            None => (host.as_str(), "", ""),
        };
        Some(format!("{host}{percent}{zone}").to_lowercase())
    }

    /// The port, or the error Python raises for an invalid one.
    pub fn port(&self) -> Result<Option<u16>, ProxyError> {
        let (_, port) = self.hostinfo();
        match port {
            None => Ok(None),
            Some(text) => {
                if text.is_empty() {
                    return Ok(None);
                }
                if !text.chars().all(|c| c.is_ascii_digit()) {
                    return Err(ProxyError(format!(
                        "Port could not be cast to integer value as '{text}'"
                    )));
                }
                match text.parse::<u32>() {
                    Ok(p) if p <= 65535 => Ok(Some(p as u16)),
                    _ => Err(ProxyError("Port out of range 0-65535".into())),
                }
            }
        }
    }

    /// The raw (still percent-encoded) user name.
    pub fn username(&self) -> Option<String> {
        let (userinfo, _hostinfo) = self.userinfo();
        if userinfo.is_none() {
            return None;
        }
        let userinfo = userinfo.unwrap();
        match userinfo.split_once(':') {
            Some((u, _)) => Some(u.to_string()),
            None => Some(userinfo),
        }
    }

    /// The raw (still percent-encoded) password.
    pub fn password(&self) -> Option<String> {
        let (userinfo, _) = self.userinfo();
        let userinfo = userinfo?;
        userinfo.split_once(':').map(|(_, p)| p.to_string())
    }

    fn userinfo(&self) -> (Option<String>, String) {
        match self.netloc.rsplit_once('@') {
            Some((userinfo, hostinfo)) => (Some(userinfo.to_string()), hostinfo.to_string()),
            None => (None, self.netloc.clone()),
        }
    }

    /// The `(hostname, port)` pair, before the host name is lower-cased.
    fn hostinfo(&self) -> (String, Option<String>) {
        let (_, hostinfo) = self.userinfo();
        if let Some((_, bracketed)) = hostinfo.split_once('[') {
            let (hostname, rest) = bracketed.split_once(']').unwrap_or((bracketed, ""));
            let port = rest.strip_prefix(':').map(|p| p.to_string());
            (hostname.to_string(), port)
        } else {
            match hostinfo.split_once(':') {
                Some((h, p)) => (h.to_string(), Some(p.to_string())),
                None => (hostinfo, None),
            }
        }
    }
}

fn is_scheme_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.'
}

/// Split a URL the way Python's `urllib.parse.urlsplit` does.
pub fn urlsplit(url: &str) -> UrlParts {
    let mut rest = url;
    let mut scheme = String::new();
    if let Some(i) = rest.find(':') {
        if i > 0 {
            let candidate = &rest[..i];
            let first = candidate.chars().next().unwrap_or(' ');
            if first.is_ascii_alphabetic() && candidate.chars().all(is_scheme_char) {
                scheme = candidate.to_lowercase();
                rest = &rest[i + 1..];
            }
        }
    }
    let mut netloc = String::new();
    if rest.starts_with("//") {
        let tail = &rest[2..];
        let cut = tail
            .find('/')
            .into_iter()
            .chain(tail.find('?'))
            .into_iter()
            .chain(tail.find('#'))
            .into_iter()
            .min()
            .unwrap_or(tail.len());
        netloc = tail[..cut].to_string();
        rest = &tail[cut..];
    }
    // fragment, then query
    let (rest, fragment) = match rest.split_once('#') {
        Some((a, b)) => (a, b.to_string()),
        None => (rest, String::new()),
    };
    let (path, query) = match rest.split_once('?') {
        Some((a, b)) => (a.to_string(), b.to_string()),
        None => (rest.to_string(), String::new()),
    };
    UrlParts {
        scheme,
        netloc,
        path,
        query,
        fragment,
    }
}

/// Percent-encode `text` (Python's `urllib.parse.quote`).
pub fn quote(text: &str, safe: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.as_bytes() {
        let c = *byte as char;
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-' | '~') || safe.contains(c) {
            out.push(c);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Percent-decode `text` (Python's `urllib.parse.unquote`).
pub fn unquote(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                Some(byte) => {
                    out.push(byte);
                    i += 3;
                    continue;
                }
                None => {}
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `http://host:port`, `socks5://user:pass@host:1080` …  A bare `host:port` means HTTP.
pub fn parse_proxy(text: &str) -> Result<ProxySpec, ProxyError> {
    let raw = text.trim();
    if raw.is_empty() {
        return Err(ProxyError("proxy is empty".into()));
    }
    let raw = if raw.contains("://") {
        raw.to_string()
    } else {
        format!("http://{raw}")
    };
    let u = urlsplit(&raw);
    let scheme = u.scheme.to_lowercase();
    if !HTTP_SCHEMES.contains(&scheme.as_str()) && !SOCKS_SCHEMES.contains(&scheme.as_str()) {
        return Err(ProxyError(format!(
            "unsupported proxy scheme '{scheme}' (use http, https, socks4, socks4a, socks5 or socks5h)"
        )));
    }
    let hostname = match u.hostname() {
        Some(h) if !h.is_empty() => h,
        _ => return Err(ProxyError(format!("proxy '{text}' has no host"))),
    };
    let port = match u.port() {
        Ok(Some(p)) => p,
        Ok(None) => default_port(&scheme)?,
        Err(_) => return Err(ProxyError(format!("proxy '{text}' has an invalid port"))),
    };
    if !(u.path.is_empty() || u.path == "/") || !u.query.is_empty() || !u.fragment.is_empty() {
        return Err(ProxyError(format!(
            "proxy '{text}' must look like scheme://host:port"
        )));
    }
    Ok(ProxySpec {
        scheme,
        host: hostname,
        port,
        username: u.username().map(|s| unquote(&s)),
        password: u.password().map(|s| unquote(&s)),
    })
}

fn default_port(scheme: &str) -> Result<u16, ProxyError> {
    let port = match scheme {
        "http" => 8080,
        "https" => 443,
        _ => 1080,
    };
    Ok(port)
}

/// The `no_proxy` patterns, lower-cased and stripped.
pub fn split_no_proxy(text: &str) -> Vec<String> {
    text.split(',')
        .map(|p| p.trim().to_lowercase())
        .filter(|p| !p.is_empty())
        .collect()
}

/// `no_proxy` matching: exact host, `.example.com` / `example.com` suffix, or `*`.
pub fn bypass(host: &str, patterns: &[String]) -> bool {
    let lowered = host.to_lowercase();
    let h = lowered.trim_matches(|c| c == '[' || c == ']');
    for p in patterns {
        if p == "*" {
            return true;
        }
        let p = p.trim_start_matches('*');
        let dotted = p.trim_start_matches('.');
        if h == dotted || (p.starts_with('.') && h.ends_with(p)) || h.ends_with(&format!(".{dotted}")) {
            return true;
        }
    }
    false
}

/// Config value, else `VOICETYPE_PROXY`; `None` means "use the standard environment variables".
pub fn effective_proxy(config_proxy: &str) -> Result<Option<ProxySpec>, ProxyError> {
    let text = if !config_proxy.trim().is_empty() {
        config_proxy.trim().to_string()
    } else {
        std::env::var(ENV_PROXY).unwrap_or_default().trim().to_string()
    };
    if text.is_empty() {
        Ok(None)
    } else {
        Ok(Some(parse_proxy(&text)?))
    }
}

/// The proxy as a URL httpx understands (`socks5h` → `socks5`).
pub fn httpx_proxy_url(spec: &Option<ProxySpec>) -> String {
    let Some(spec) = spec else {
        return String::new();
    };
    let mut spec = spec.clone();
    if spec.scheme == "socks5h" {
        spec.scheme = "socks5".into();
    }
    spec.url()
}

/// The active proxy as a URL (`""` when none is configured).
pub fn proxy_url(config_proxy: &str) -> Result<String, ProxyError> {
    Ok(match effective_proxy(config_proxy)? {
        Some(spec) => spec.url(),
        None => String::new(),
    })
}

/// Install the process-wide proxy settings.
/// Returns the active explicit proxy, or `None` when only the environment applies.
pub fn configure(config_proxy: &str, no_proxy: &str) -> Result<Option<ProxySpec>, ProxyError> {
    let spec = effective_proxy(config_proxy)?;
    let patterns = split_no_proxy(no_proxy);
    match &spec {
        None => {
            // The default: honour the environment variables.
        }
        Some(spec) => {
            let value = spec.url();
            for key in PROXY_ENV {
                std::env::set_var(key, &value);
            }
            if !patterns.is_empty() {
                let joined = patterns.join(",");
                std::env::set_var("NO_PROXY", &joined);
                std::env::set_var("no_proxy", &joined);
            }
        }
    }
    if let Some(spec) = &spec {
        get_logger("network").info(&format!("outbound proxy: {}", spec.redacted()));
    }
    Ok(spec)
}

/// Fetch `url` through the configured opener.  Returns `(ok, human-readable detail)`.
pub fn check_connectivity(url: &str, timeout: f64) -> (bool, String) {
    let client = match reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs_f64(timeout))
        .build()
    {
        Ok(c) => c,
        Err(e) => return (false, format!("Error: {e}")),
    };
    match client.get(url).send() {
        Ok(resp) => {
            let status = resp.status().as_u16();
            (
                status == 200 || status == 204,
                format!("HTTP {status} from {url}"),
            )
        }
        Err(e) => {
            let reason = std::error::Error::source(&e)
                .map(|s| s.to_string())
                .unwrap_or_else(|| e.to_string());
            let kind = e
                .status()
                .map(|s| s.as_str().to_string())
                .unwrap_or_else(|| "error".to_string());
            (false, format!("{kind}: {reason}"))
        }
    }
}

/// The proxy environment variables that are currently set.
pub fn proxy_env_snapshot() -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for key in PROXY_ENV {
        if let Ok(value) = std::env::var(key) {
            out.insert(key.to_string(), value);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_host_port_means_http() {
        let spec = parse_proxy("proxy.example:3128").unwrap();
        assert_eq!(spec.scheme, "http");
        assert_eq!(spec.host, "proxy.example");
        assert_eq!(spec.port, 3128);
    }

    #[test]
    fn default_ports_apply() {
        assert_eq!(parse_proxy("http://h").unwrap().port, 8080);
        assert_eq!(parse_proxy("https://h").unwrap().port, 443);
        assert_eq!(parse_proxy("socks5://h").unwrap().port, 1080);
    }

    #[test]
    fn empty_proxy_is_an_error() {
        assert_eq!(parse_proxy("  ").unwrap_err().0, "proxy is empty");
    }

    #[test]
    fn unsupported_scheme_is_an_error() {
        let err = parse_proxy("ftp://h").unwrap_err();
        assert!(err.0.starts_with("unsupported proxy scheme 'ftp'"));
    }

    #[test]
    fn credentials_are_unquoted() {
        let spec = parse_proxy("socks5://user:p%40ss@host:1080").unwrap();
        assert_eq!(spec.username.as_deref(), Some("user"));
        assert_eq!(spec.password.as_deref(), Some("p@ss"));
        assert_eq!(
            spec.url(),
            "socks5://user:p%40ss@host:1080"
                .replace("p%40ss", "p%40ss")
                .as_str()
        );
    }

    #[test]
    fn redacted_never_shows_the_password() {
        let spec = parse_proxy("socks5://user:secret@host:1080").unwrap();
        assert_eq!(spec.redacted(), "socks5://user:***@host:1080");
    }

    #[test]
    fn path_makes_the_proxy_invalid() {
        let err = parse_proxy("http://host/path").unwrap_err();
        assert_eq!(err.0, "proxy 'http://host/path' must look like scheme://host:port");
    }

    #[test]
    fn bypass_matches_suffixes() {
        let patterns = split_no_proxy("localhost,.example.com");
        assert!(bypass("example.com", &patterns));
        assert!(bypass("a.example.com", &patterns));
        assert!(bypass("localhost", &patterns));
        assert!(!bypass("example.org", &patterns));
    }

    #[test]
    fn ipv6_host_keeps_its_brackets_in_the_url() {
        let spec = parse_proxy("http://[::1]:8080").unwrap();
        assert_eq!(spec.host, "::1");
        assert_eq!(spec.url(), "http://[::1]:8080");
    }
}
