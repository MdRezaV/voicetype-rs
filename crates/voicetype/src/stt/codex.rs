//! The sign-in of the Codex CLI.
//!
//! The Codex CLI knows how to sign in with ChatGPT: it opens a page in the
//! browser and keeps the session in a file.  VoiceType drives its
//! `app-server` protocol, so the user signs in with their own account and
//! no API key is needed anywhere.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{json, Value};

use super::session::{self, Credentials};

/// The name of the client the app-server is told about.
pub const CLIENT_NAME: &str = "voicetype";

/// The Codex CLI, if it is installed.
pub fn codex_executable() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = vec![
        PathBuf::from("/opt/homebrew/bin/codex"),
        PathBuf::from("/usr/local/bin/codex"),
        PathBuf::from("/usr/bin/codex"),
    ];
    if let Ok(home) = std::env::var("HOME") {
        let home = PathBuf::from(home);
        candidates.push(home.join(".local/bin/codex"));
        candidates.push(home.join(".npm-global/bin/codex"));
        candidates.push(home.join(".bun/bin/codex"));
    }
    if let Ok(path) = std::env::var("PATH") {
        for directory in path.split(':').filter(|d| d.starts_with('/')) {
            candidates.push(PathBuf::from(directory).join("codex"));
        }
    }
    candidates.into_iter().find(|path| path.is_file())
}

/// The error of a missing Codex CLI.
pub const MISSING_CODEX: &str =
    "the Codex CLI is not installed — it signs you in with ChatGPT (npm install -g @openai/codex)";

/// Sign in with ChatGPT.
///
/// The Codex CLI opens a page in the browser; `on_url` is called with its
/// address, so the user can follow it.  The function returns when the login
/// is complete.
pub fn sign_in(on_url: impl Fn(&str)) -> Result<Credentials, String> {
    let codex = codex_executable().ok_or_else(|| MISSING_CODEX.to_string())?;
    let mut server = AppServer::start(&codex)?;
    server.initialize()?;
    let url = server.login_url()?;
    on_url(&url);
    server.wait_for_login()?;
    drop(server);
    // The Codex CLI has written its session; read it back.
    let path = session::codex_auth_file();
    let data = std::fs::read_to_string(&path)
        .map_err(|e| format!("the Codex CLI did not write its session: {e}"))?;
    let credentials = session::decode_codex(&data)?;
    session::save_session(&credentials)?;
    Ok(credentials)
}

/// Renew the session with the Codex CLI.
pub fn refresh() -> Result<Credentials, String> {
    let codex = codex_executable().ok_or_else(|| MISSING_CODEX.to_string())?;
    let mut server = AppServer::start(&codex)?;
    server.initialize()?;
    let token = server.auth_token()?;
    drop(server);
    let account = session::account_id_in_token(&token)
        .ok_or_else(|| "the renewed token has no ChatGPT account".to_string())?;
    let credentials = Credentials::new(&token, &account);
    session::save_session(&credentials)?;
    Ok(credentials)
}

/// The `app-server` of the Codex CLI, spoken over its standard input.
struct AppServer {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    reader: BufReader<std::process::ChildStdout>,
}

impl AppServer {
    fn start(codex: &Path) -> Result<AppServer, String> {
        let mut child = Command::new(codex)
            .args(["app-server", "--stdio"])
            .current_dir(std::env::var("HOME").unwrap_or_else(|_| "/".to_string()))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("the Codex CLI could not be started: {e}"))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "the Codex CLI has no input".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "the Codex CLI has no output".to_string())?;
        Ok(AppServer {
            child,
            stdin,
            reader: BufReader::new(stdout),
        })
    }

    fn send(&mut self, message: &Value) -> Result<(), String> {
        let mut line = serde_json::to_string(message)
            .map_err(|e| format!("the request could not be built: {e}"))?;
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .map_err(|e| format!("the Codex CLI stopped listening: {e}"))?;
        self.stdin
            .flush()
            .map_err(|e| format!("the Codex CLI stopped listening: {e}"))
    }

    /// Read the next answer of the app-server.
    fn next_message(&mut self) -> Result<Value, String> {
        let mut line = String::new();
        let read = self
            .reader
            .read_line(&mut line)
            .map_err(|e| format!("the Codex CLI stopped talking: {e}"))?;
        if read == 0 {
            return Err("the Codex CLI closed the connection".to_string());
        }
        serde_json::from_str(line.trim())
            .map_err(|e| format!("the Codex CLI answered with nonsense: {e}"))
    }

    fn initialize(&mut self) -> Result<(), String> {
        self.send(&json!({
            "id": 1,
            "method": "initialize",
            "params": {
                "clientInfo": {"name": CLIENT_NAME, "version": crate::VERSION},
                "capabilities": {"experimentalApi": true},
            },
        }))?;
        loop {
            let message = self.next_message()?;
            if message.get("error").is_some() {
                return Err("the Codex CLI refused the connection".to_string());
            }
            if message.get("id").and_then(|v| v.as_i64()) == Some(1) {
                self.send(&json!({"method": "initialized"}))?;
                return Ok(());
            }
        }
    }

    /// Ask for the page of the login and return its address.
    fn login_url(&mut self) -> Result<String, String> {
        self.send(&json!({
            "id": 2,
            "method": "account/login/start",
            "params": {"type": "chatgpt"},
        }))?;
        loop {
            let message = self.next_message()?;
            if message.get("error").is_some() {
                return Err("the login could not be started".to_string());
            }
            if message.get("id").and_then(|v| v.as_i64()) == Some(2) {
                let url = message
                    .get("result")
                    .and_then(|r| r.get("authUrl"))
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "the Codex CLI gave no address to sign in at".to_string())?;
                if !url.starts_with("https://") {
                    return Err("the Codex CLI gave an address that is not https".to_string());
                }
                return Ok(url.to_string());
            }
        }
    }

    /// Wait for the login to be complete.
    fn wait_for_login(&mut self) -> Result<(), String> {
        loop {
            let message = self.next_message()?;
            if message.get("method").and_then(|v| v.as_str()) == Some("account/login/completed") {
                let success = message
                    .get("params")
                    .and_then(|p| p.get("success"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                return if success {
                    Ok(())
                } else {
                    Err("the login was not completed".to_string())
                };
            }
            if message.get("error").is_some() {
                return Err("the login failed".to_string());
            }
        }
    }

    /// Ask for a renewed token.
    fn auth_token(&mut self) -> Result<String, String> {
        self.send(&json!({
            "id": 2,
            "method": "getAuthStatus",
            "params": {"includeToken": true, "refreshToken": true},
        }))?;
        loop {
            let message = self.next_message()?;
            if message.get("error").is_some() {
                return Err("the session could not be renewed".to_string());
            }
            if message.get("id").and_then(|v| v.as_i64()) == Some(2) {
                let result = message
                    .get("result")
                    .ok_or_else(|| "the Codex CLI gave no session".to_string())?;
                let method = result
                    .get("authMethod")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if method != "chatgpt" {
                    return Err("the Codex CLI is not signed in with ChatGPT".to_string());
                }
                let token = result
                    .get("authToken")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "the Codex CLI gave no token".to_string())?;
                return Ok(token.to_string());
            }
        }
    }
}

impl Drop for AppServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
