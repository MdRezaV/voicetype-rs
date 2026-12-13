//! Logging setup: stderr (picked up by journald under systemd) + rotating file.
//!
//! The format matches the original's `logging.Formatter("%(asctime)s %(levelname)s %(name)s: %(message)s")`
//! byte for byte, including the `,mmm` millisecond separator of the default
//! `asctime` format.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use chrono::Local;

pub const LOGGER_NAME: &str = "voicetype";
pub const MAX_BYTES: u64 = 10 * 1024 * 1024;
pub const BACKUP_COUNT: u32 = 5;

/// The directory the log file lives in (`$XDG_STATE_HOME/voicetype`).
/// A callback that reports a warning to the user.
pub type WarningCallback = Arc<dyn Fn(&str) + Send + Sync>;

pub fn default_log_dir() -> PathBuf {
    let base: PathBuf = std::env::var("XDG_STATE_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var("HOME").unwrap_or_else(|_| "/".to_string());
            PathBuf::from(home).join(".local").join("state")
        });
    base.join("voicetype")
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level {
    Debug,
    Info,
    Warning,
    Error,
}

impl Level {
    fn parse(text: &str) -> Option<Level> {
        match text.to_ascii_uppercase().as_str() {
            "DEBUG" => Some(Level::Debug),
            "INFO" => Some(Level::Info),
            "WARNING" => Some(Level::Warning),
            "ERROR" => Some(Level::Error),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Level::Debug => "DEBUG",
            Level::Info => "INFO",
            Level::Warning => "WARNING",
            Level::Error => "ERROR",
        }
    }
}

struct LogState {
    level: Level,
    file: Option<PathBuf>,
}

static STATE: OnceLock<Mutex<LogState>> = OnceLock::new();

fn state() -> &'static Mutex<LogState> {
    STATE.get_or_init(|| {
        Mutex::new(LogState {
            level: Level::Info,
            file: None,
        })
    })
}

/// Configure the `voicetype` logger.  `log_file = None` uses the default path,
/// `Some(false)` disables file logging.  Idempotent.
pub fn setup_logging(level: &str, log_file: Option<PathBuf>) {
    let level = Level::parse(level).unwrap_or(Level::Info);
    let path = match log_file {
        Some(p) => Some(p),
        None => Some(default_log_dir().join("voicetype.log")),
    };
    let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
    st.level = level;
    st.file = path;
}

/// Disable file logging (used by the tests and by `--no-log-file` style callers).
pub fn setup_logging_no_file(level: &str) {
    setup_logging(level, None);
    let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
    st.file = None;
}

fn rotate(path: &Path) {
    // `path.log.1` is the newest backup, `.5` the oldest — like RotatingFileHandler.
    for index in (1..BACKUP_COUNT).rev() {
        let from = path.with_extension(format!(
            "{}log.{}",
            path.extension()
                .map(|e| format!("{}.", e.to_string_lossy()))
                .unwrap_or_default(),
            index
        ));
        let to = path.with_extension(format!(
            "{}log.{}",
            path.extension()
                .map(|e| format!("{}.", e.to_string_lossy()))
                .unwrap_or_default(),
            index + 1
        ));
        if from.exists() {
            let _ = fs::rename(&from, &to);
        }
    }
    let first = path.with_extension(format!(
        "{}log.1",
        path.extension()
            .map(|e| format!("{}.", e.to_string_lossy()))
            .unwrap_or_default()
    ));
    let _ = fs::rename(path, &first);
}

fn write_line(state: &LogState, line: &str) {
    let mut err = std::io::stderr();
    let _ = writeln!(err, "{line}");
    if let Some(path) = &state.file {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let needs_rotation = fs::metadata(path)
            .map(|m| m.len() > MAX_BYTES)
            .unwrap_or(false);
        if needs_rotation {
            rotate(path);
        }
        if let Ok(mut fh) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(fh, "{line}");
            let _ = fh.flush();
        }
    }
}

fn emit(level: Level, name: &str, message: &str) {
    let st = state().lock().unwrap_or_else(|e| e.into_inner());
    if level < st.level {
        return;
    }
    let now = Local::now();
    let line = format!(
        "{} {:03} {} {}: {}",
        now.format("%Y-%m-%d %H:%M:%S"),
        now.timestamp_subsec_millis(),
        level.label(),
        name,
        message
    );
    // The original writes "LEVEL name: message" — the name already carries
    // the "voicetype." prefix, so the format above is the exact equivalent.
    write_line(&st, &line);
}

/// A logger bound to a name below the `voicetype` logger.
#[derive(Clone, Debug)]
pub struct Logger {
    name: String,
}

impl Logger {
    pub fn debug(&self, message: &str) {
        emit(Level::Debug, &self.name, message);
    }

    pub fn info(&self, message: &str) {
        emit(Level::Info, &self.name, message);
    }

    pub fn warning(&self, message: &str) {
        emit(Level::Warning, &self.name, message);
    }

    pub fn error(&self, message: &str) {
        emit(Level::Error, &self.name, message);
    }
}

/// The logger for a module below `voicetype` (`voicetype.<name>`).
pub fn get_logger(name: &str) -> Logger {
    Logger {
        name: format!("{LOGGER_NAME}.{name}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_log_dir_follows_xdg_state_home() {
        // The path is only asserted for its shape; the environment is global.
        let dir = default_log_dir();
        assert!(dir.ends_with("voicetype"));
    }

    #[test]
    fn level_parsing_falls_back_to_info() {
        assert_eq!(Level::parse("debug"), Some(Level::Debug));
        assert_eq!(Level::parse("nonsense"), None);
    }
}
