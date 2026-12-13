//! Local control channel: a Unix socket in `$XDG_RUNTIME_DIR` (mode 0600).
//!
//! Protocol: the client sends one line (`toggle` | `start` | `stop` | `cancel` | `status` |
//! `reload` | `quit` | `profile`), the server replies with one line (`ok ...` or `error ...`).

use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::log::get_logger;

pub const COMMANDS: [&str; 8] = [
    "toggle", "start", "stop", "cancel", "status", "reload", "quit", "profile",
];
pub const MAX_LINE: usize = 256;
pub const CONN_TIMEOUT: f64 = 2.0;

/// The path of the control socket.
pub fn socket_path() -> PathBuf {
    let runtime = match std::env::var("XDG_RUNTIME_DIR") {
        Ok(value) if !value.is_empty() => value,
        _ => {
            let uid = unsafe { libc::getuid() };
            let path = PathBuf::from(format!("/tmp/voicetype-{uid}"));
            let _ = std::fs::create_dir_all(&path);
            let _ = std::fs::set_permissions(
                &path,
                std::fs::Permissions::from_mode(0o700),
            );
            path.to_string_lossy().to_string()
        }
    };
    PathBuf::from(runtime).join("voicetype.sock")
}

/// A profile name: letters, digits, `_` and `-`, at most 32 characters.
fn is_profile_arg(arg: &str) -> bool {
    !arg.is_empty()
        && arg.len() <= 32
        && arg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Parse one request line into a command.
pub fn parse_command(line: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(line);
    let text = text.trim();
    let (word, arg) = match text.split_once(' ') {
        Some((w, a)) => (w, a.trim()),
        None => (text, ""),
    };
    let word = word.to_lowercase();
    if word == "profile" {
        if arg.is_empty() {
            return Some("profile".to_string());
        }
        return if is_profile_arg(arg) {
            Some(format!("profile {arg}"))
        } else {
            None
        };
    }
    if COMMANDS.contains(&word.as_str()) && arg.is_empty() {
        Some(word)
    } else {
        None
    }
}

/// Serve exactly one request on `conn`.
pub fn handle_connection<F>(conn: UnixStream, handler: F) -> std::io::Result<String>
where
    F: Fn(&str) -> String,
{
    conn.set_read_timeout(Some(Duration::from_secs_f64(CONN_TIMEOUT)))?;
    let mut reader = conn.try_clone()?;
    let mut data = Vec::new();
    let mut buffer = [0u8; 1024];
    while !data.contains(&b'\n') && data.len() < MAX_LINE {
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => data.extend_from_slice(&buffer[..n]),
            Err(_) => break,
        }
    }
    let line: Vec<u8> = data
        .split(|b| *b == b'\n')
        .next()
        .unwrap_or(&[])
        .to_vec();
    let reply = match parse_command(&line) {
        None => format!(
            "error unknown command (expected: {})",
            COMMANDS.join(", ")
        ),
        Some(cmd) => handler(&cmd),
    };
    let mut writer = conn.try_clone()?;
    writer.write_all((reply.clone() + "\n").as_bytes())?;
    writer.flush()?;
    // Discard the unread request bytes so closing doesn't RST the connection.
    let _ = conn.set_read_timeout(Some(Duration::from_millis(50)));
    let mut sink = [0u8; 4096];
    let mut limit = 1 << 16;
    while limit > 0 {
        match reader.read(&mut sink) {
            Ok(0) => break,
            Ok(n) => limit -= n.min(limit),
            Err(_) => break,
        }
    }
    Ok(reply)
}

/// The server side of the control channel.
pub struct ControlServer {
    handler: Arc<dyn Fn(&str) -> String + Send + Sync>,
    pub path: PathBuf,
    stop: Arc<AtomicBool>,
}

impl ControlServer {
    pub fn new<F>(handler: F) -> ControlServer
    where
        F: Fn(&str) -> String + Send + Sync + 'static,
    {
        ControlServer {
            handler: Arc::new(handler),
            path: socket_path(),
            stop: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Bind the socket and start serving in the background.
    pub fn start(&self) -> std::io::Result<()> {
        self.claim_path()?;
        let listener = UnixListener::bind(&self.path)?;
        let _ = std::fs::set_permissions(
            &self.path,
            std::fs::Permissions::from_mode(0o600),
        );
        listener.set_nonblocking(true)?;
        let stop = Arc::clone(&self.stop);
        self.stop.store(false, Ordering::SeqCst);
        let handler = Arc::clone(&self.handler);
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((conn, _)) => {
                        let handler = Arc::clone(&handler);
                        std::thread::spawn(move || {
                            let _ = handle_connection(conn, move |cmd| handler(cmd));
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    Err(_) => break,
                }
            }
        });
        get_logger("control").info(&format!("control socket: {}", self.path.display()));
        Ok(())
    }

    /// Refuse to start when a live daemon owns the socket; remove a stale file.
    fn claim_path(&self) -> std::io::Result<()> {
        if !self.path.exists() {
            return Ok(());
        }
        match UnixStream::connect(&self.path) {
            Ok(_) => Err(std::io::Error::new(
                std::io::ErrorKind::AddrInUse,
                format!(
                    "another voicetype instance is already running ({})",
                    self.path.display()
                ),
            )),
            Err(_) => {
                let _ = std::fs::remove_file(&self.path);
                Ok(())
            }
        }
    }

    /// Stop serving and remove the socket.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = std::fs::remove_file(&self.path);
    }
}

/// The client side: send `cmd` and read the reply.
pub fn send_command(cmd: &str, path: Option<&std::path::Path>, timeout: f64) -> Result<String, String> {
    let path = path
        .map(|p| p.to_path_buf())
        .unwrap_or_else(socket_path);
    let mut stream = match UnixStream::connect(&path) {
        Ok(s) => s,
        Err(e) => {
            return Err(format!(
                "voicetype daemon is not running (start it with: voicetype run): {e}"
            ))
        }
    };
    stream
        .set_read_timeout(Some(Duration::from_secs_f64(timeout)))
        .map_err(|e| e.to_string())?;
    stream
        .write_all((cmd.to_string() + "\n").as_bytes())
        .map_err(|e| e.to_string())?;
    let mut data = Vec::new();
    let mut buffer = [0u8; 1024];
    while !data.ends_with(b"\n") {
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => data.extend_from_slice(&buffer[..n]),
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(String::from_utf8_lossy(&data).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_parsed() {
        assert_eq!(parse_command(b"toggle\n"), Some("toggle".into()));
        assert_eq!(parse_command(b"TOGGLE"), Some("toggle".into()));
        assert_eq!(parse_command(b"status\r\n"), Some("status".into()));
    }

    #[test]
    fn an_unknown_command_is_rejected() {
        assert_eq!(parse_command(b"nope"), None);
        assert_eq!(parse_command(b"toggle extra"), None);
        assert_eq!(parse_command(b""), None);
    }

    #[test]
    fn a_profile_argument_is_validated() {
        assert_eq!(parse_command(b"profile"), Some("profile".into()));
        assert_eq!(parse_command(b"profile work"), Some("profile work".into()));
        assert_eq!(parse_command(b"profile bad arg"), None);
        assert_eq!(parse_command(b"profile ../etc"), None);
    }
}
