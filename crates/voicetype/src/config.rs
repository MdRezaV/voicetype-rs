//! ConfigManager: frozen structs, TOML loading, validation, hot reload.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::network::parse_proxy;

pub const ENV_CONFIG: &str = "VOICETYPE_CONFIG";

/// The font the overlay draws its text with.  Empty means "the system's own font".
pub const DEFAULT_FONT: &str = "";

/// The point size of the overlay's main text.  Zero means "the system's own size".
pub const DEFAULT_FONT_SIZE: f64 = 0.0;

/// Raised for invalid configuration (the message is user-facing).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError(pub String);

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

fn fail(path: &str, msg: &str) -> ConfigError {
    ConfigError(format!("config: '{path}' {msg}"))
}

/// The directory the configuration lives in (`$XDG_CONFIG_HOME/voicetype`).
pub fn config_dir() -> PathBuf {
    default_config_path()
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

/// The default configuration file (`$XDG_CONFIG_HOME/voicetype/config.toml`).
pub fn default_config_path() -> PathBuf {
    if let Ok(env) = std::env::var(ENV_CONFIG) {
        if !env.is_empty() {
            return expanduser(Path::new(&env));
        }
    }
    let base: PathBuf = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var("HOME").unwrap_or_else(|_| "/".to_string());
            PathBuf::from(home).join(".config")
        });
    base.join("voicetype").join("config.toml")
}

/// Normalise a path the way `pathlib.PurePath` does: `.` components and empty
/// components disappear, `..` is kept.
pub fn normalize_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    let absolute = text.starts_with('/');
    let parts: Vec<&str> = text
        .split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    let mut out = PathBuf::new();
    if absolute {
        out.push("/");
    }
    for part in parts {
        out.push(part);
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    out
}

/// Python's `Path.expanduser()` for a leading `~`.
pub fn expanduser(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if text == "~" {
        return PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "~".into()));
    }
    if let Some(rest) = text.strip_prefix("~/") {
        let home = std::env::var("HOME").unwrap_or_else(|_| "~".into());
        return PathBuf::from(home).join(rest);
    }
    path.to_path_buf()
}

/// The font family the user configured ("" = the system's own font).
pub fn resolve_font_family(value: Option<&str>) -> String {
    value.unwrap_or("").trim().to_string()
}

/// The point size the user configured (0 = the system's own size).
pub fn resolve_font_size(value: Option<f64>) -> f64 {
    match value {
        Some(v) => f64::max(0.0, v),
        None => DEFAULT_FONT_SIZE,
    }
}

// ---------------------------------------------------------------- dataclasses

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HotkeyConfig {
    pub combo: String,
    pub toggle_mode: String,
    pub escape_stops: bool,
    pub extra_stops: Vec<String>,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            combo: "super+alt+v".into(),
            toggle_mode: "press".into(),
            escape_stops: true,
            extra_stops: vec!["esc".into()],
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct VoskConfig {
    pub model_path: String,
}

impl Default for VoskConfig {
    fn default() -> Self {
        Self {
            model_path: "/usr/share/vosk/vosk-model-fa-0.42".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WhisperConfig {
    pub model: String,
    pub device: String,
}

impl Default for WhisperConfig {
    fn default() -> Self {
        Self {
            model: "small".into(),
            device: "cpu".into(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GoogleCloudConfig {
    pub keyfile: String,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SttConfig {
    pub provider: String,
    pub language: String,
    pub silence_threshold_seconds: f64,
    pub timeout_seconds: f64,
    pub fallback_provider: String,
    pub fallback_after: i64,
    pub streaming: bool,
    pub stream_interim_seconds: f64,
    pub stream_pause_seconds: f64,
    pub stream_max_segment_seconds: f64,
    pub vosk: VoskConfig,
    pub whisper: WhisperConfig,
    pub google_cloud: GoogleCloudConfig,
    pub chatgpt: ChatGptConfig,
}

impl Default for SttConfig {
    fn default() -> Self {
        Self {
            provider: "chatgpt".into(),
            language: "fa-IR".into(),
            silence_threshold_seconds: 3.0,
            timeout_seconds: 60.0,
            fallback_provider: "vosk".into(),
            fallback_after: 3,
            streaming: true,
            stream_interim_seconds: 1.5,
            stream_pause_seconds: 0.6,
            stream_max_segment_seconds: 12.0,
            vosk: VoskConfig::default(),
            whisper: WhisperConfig::default(),
            google_cloud: GoogleCloudConfig::default(),
            chatgpt: ChatGptConfig::default(),
        }
    }
}

/// The settings of the ChatGPT backend.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ChatGptConfig {
    /// The language of the speech; empty lets the service decide.
    pub language: String,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AudioConfig {
    pub device: String,
    pub backend: String,
    pub blocksize: i64,
    pub max_buffer_seconds: f64,
    pub debug_save_audio: bool,
    pub pause_media: bool,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            device: String::new(),
            backend: "auto".into(),
            blocksize: 1600,
            max_buffer_seconds: 120.0,
            debug_save_audio: false,
            pause_media: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct OverlayConfig {
    pub enabled: bool,
    pub position: String,
    pub anchor_horizontal: String,
    pub offset_x: i64,
    pub offset_y: i64,
    pub theme: String,
    pub opacity: f64,
    pub width: i64,
    pub height: i64,
    pub show_partial_text: bool,
    pub show_audio_meter: bool,
    pub font: String,
    pub font_size: f64,
    pub style: String,
    pub animations: bool,
    pub show_transcript: bool,
    pub transcript_words: i64,
    /// Follow the mouse: the card moves to the monitor the mouse is on.
    pub follow_mouse: bool,
    pub accent: String,
    pub fade_ms: i64,
    pub sounds: bool,
}

impl Default for OverlayConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            position: "bottom".into(),
            anchor_horizontal: "center".into(),
            offset_x: 0,
            offset_y: 50,
            theme: "nocturne".into(),
            opacity: 0.86,
            width: 360,
            height: 128,
            show_partial_text: true,
            show_audio_meter: true,
            font: DEFAULT_FONT.into(),
            font_size: DEFAULT_FONT_SIZE,
            style: "hud".into(),
            animations: true,
            show_transcript: true,
            transcript_words: 8,
            follow_mouse: true,
            accent: String::new(),
            fade_ms: 140,
            sounds: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct InjectorConfig {
    pub backend: String,
    pub typing_delay_ms: i64,
    pub strip_whitespace: bool,
    pub paste_shortcut: String,
    pub restore_clipboard: bool,
    pub release_modifiers: bool,
}

impl Default for InjectorConfig {
    fn default() -> Self {
        Self {
            backend: "auto".into(),
            typing_delay_ms: 0,
            strip_whitespace: false,
            paste_shortcut: "auto".into(),
            restore_clipboard: true,
            release_modifiers: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PostprocessConfig {
    pub capitalize_first: bool,
    pub auto_punctuate: bool,
    pub normalize_zwnj: bool,
    pub digits: String,
    pub persian_punctuation: bool,
    pub english_terms: bool,
    pub filter_hallucinations: bool,
    pub voice_commands: bool,
    pub custom_replacements: Vec<(String, String)>,
}

impl Default for PostprocessConfig {
    fn default() -> Self {
        Self {
            capitalize_first: true,
            auto_punctuate: true,
            normalize_zwnj: true,
            digits: "keep".into(),
            persian_punctuation: true,
            english_terms: true,
            filter_hallucinations: true,
            voice_commands: false,
            custom_replacements: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NetworkConfig {
    pub proxy: String,
    pub no_proxy: String,
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            proxy: String::new(),
            no_proxy: "localhost,127.0.0.1,::1".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TranslateConfig {
    pub enabled: bool,
    pub language: String,
    pub source: String,
    pub timeout_seconds: f64,
    pub backend: String,
}

impl Default for TranslateConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            language: "en".into(),
            source: "auto".into(),
            timeout_seconds: 15.0,
            backend: "auto".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct Config {
    pub log_level: String,
    pub notify_errors: bool,
    pub hotkey: HotkeyConfig,
    pub stt: SttConfig,
    pub audio: AudioConfig,
    pub overlay: OverlayConfig,
    pub injector: InjectorConfig,
    pub postprocess: PostprocessConfig,
    pub network: NetworkConfig,
    pub translate: TranslateConfig,
}

// ---------------------------------------------------------------- validation

pub const PROVIDERS: [&str; 5] = ["chatgpt", "google_free", "google_cloud", "vosk", "whisper"];

/// Palettes accepted by `overlay.theme`.
pub const THEME_NAMES: [&str; 8] = [
    "catppuccin-mocha",
    "dracula",
    "gruvbox-dark",
    "nocturne",
    "nord",
    "rose-pine",
    "tokyo-night",
    "tokyo-night-light",
];

/// Pre-1.0 `overlay.theme` values, still accepted for existing config files.
pub const LEGACY_THEME_NAMES: [&str; 2] = ["dark", "light"];

const WHISPER_MODELS: [&str; 7] = [
    "tiny", "base", "small", "medium", "large", "large-v2", "large-v3",
];

fn enums() -> &'static BTreeMap<&'static str, &'static [&'static str]> {
    use std::sync::OnceLock;
    static MAP: OnceLock<BTreeMap<&'static str, &'static [&'static str]>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut m = BTreeMap::new();
        m.insert("hotkey.toggle_mode", &["press", "hold"][..]);
        m.insert("stt.provider", &PROVIDERS[..]);
        m.insert("stt.whisper.device", &["cpu", "cuda"][..]);
        m.insert("overlay.position", &["top", "center", "bottom"][..]);
        m.insert(
            "overlay.anchor_horizontal",
            &["left", "center", "right"][..],
        );
        m.insert(
            "overlay.theme",
            &[
                "dark",
                "light",
                "catppuccin-mocha",
                "dracula",
                "gruvbox-dark",
                "nocturne",
                "nord",
                "rose-pine",
                "tokyo-night",
                "tokyo-night-light",
            ][..],
        );
        m.insert(
            "overlay.style",
            &["hud", "pill", "waveform", "vu_meter"][..],
        );
        m.insert(
            "injector.backend",
            &["auto", "paste", "wtype", "ydotool", "xdotool"][..],
        );
        m.insert("audio.backend", &["auto", "pipewire", "portaudio"][..]);
        m.insert(
            "injector.paste_shortcut",
            &["auto", "ctrl+v", "ctrl+shift+v"][..],
        );
        m.insert("postprocess.digits", &["keep", "latin", "persian"][..]);
        m.insert(
            "translate.backend",
            &["auto", "services", "googletrans"][..],
        );
        m.insert("log_level", &["DEBUG", "INFO", "WARNING", "ERROR"][..]);
        m
    })
}

struct Range {
    lo: f64,
    hi: f64,
    lo_repr: &'static str,
    hi_repr: &'static str,
}

fn ranges() -> &'static BTreeMap<&'static str, Range> {
    use std::sync::OnceLock;
    static MAP: OnceLock<BTreeMap<&'static str, Range>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut m = BTreeMap::new();
        let mut add = |k: &'static str, lo: f64, hi: f64, lr: &'static str, hr: &'static str| {
            m.insert(
                k,
                Range {
                    lo,
                    hi,
                    lo_repr: lr,
                    hi_repr: hr,
                },
            );
        };
        add("stt.silence_threshold_seconds", 0.5, 30.0, "0.5", "30.0");
        add("stt.timeout_seconds", 5.0, 300.0, "5.0", "300.0");
        add("stt.fallback_after", 1.0, 20.0, "1", "20");
        add("stt.stream_interim_seconds", 0.0, 10.0, "0.0", "10.0");
        add("stt.stream_pause_seconds", 0.2, 3.0, "0.2", "3.0");
        add("stt.stream_max_segment_seconds", 3.0, 30.0, "3.0", "30.0");
        add("audio.blocksize", 160.0, 16000.0, "160", "16000");
        add("audio.max_buffer_seconds", 5.0, 3600.0, "5.0", "3600.0");
        add("overlay.offset_x", -1920.0, 1920.0, "-1920", "1920");
        add("overlay.offset_y", -1080.0, 1080.0, "-1080", "1080");
        add("overlay.opacity", 0.0, 1.0, "0.0", "1.0");
        add("overlay.width", 120.0, 1920.0, "120", "1920");
        add("overlay.height", 48.0, 480.0, "48", "480");
        add("overlay.fade_ms", 0.0, 1000.0, "0", "1000");
        add("overlay.transcript_words", 1.0, 12.0, "1", "12");
        add("overlay.font_size", 0.0, 72.0, "0.0", "72.0");
        add("injector.typing_delay_ms", 0.0, 50.0, "0", "50");
        add("translate.timeout_seconds", 1.0, 120.0, "1.0", "120.0");
        m
    })
}

fn theme_names_lower() -> Vec<String> {
    enums()["overlay.theme"]
        .iter()
        .map(|s| s.to_lowercase())
        .collect()
}

fn is_hex_color(value: &str) -> bool {
    let bytes = value.as_bytes();
    let hex =
        |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b) || (b'A'..=b'F').contains(&b);
    if bytes.first() != Some(&b'#') {
        return false;
    }
    let digits = &bytes[1..];
    matches!(digits.len(), 3 | 4 | 6 | 8) && digits.iter().all(|b| hex(*b))
}

/// A language is a code ("en", "zh-CN") or a name ("English", "chinese").
fn is_language(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.is_empty() || !bytes[0].is_ascii_alphabetic() {
        return false;
    }
    if bytes.len() > 32 {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b' ' || *b == b'_' || *b == b'-')
}

/// True when an `overlay.theme` value points at a file instead of naming a palette.
fn is_theme_path(value: &str) -> bool {
    let lower = value.to_lowercase();
    lower.ends_with(".css") || value.contains('/') || value.contains('~')
}

fn check_theme_path(path: &str, value: &str) -> Result<(), ConfigError> {
    let candidate = normalize_path(&expanduser(Path::new(value)));
    if !candidate.is_file() {
        return Err(fail(
            path,
            &format!("theme file not found: {}", candidate.display()),
        ));
    }
    let suffix = candidate
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if suffix != "css" {
        return Err(fail(
            path,
            &format!("must be a .css file (got {})", py_repr_str(value)),
        ));
    }
    Ok(())
}

fn check_accent(path: &str, value: &str) -> Result<(), ConfigError> {
    if value.is_empty() {
        return Ok(());
    }
    if !is_hex_color(value) {
        return Err(fail(
            path,
            &format!(
                "must be empty or a hex colour like '#7aa2f7' (got {})",
                py_repr_str(value)
            ),
        ));
    }
    Ok(())
}

fn check_language(path: &str, value: &str) -> Result<(), ConfigError> {
    let text = value.trim();
    if text.is_empty() {
        return Err(fail(path, "must not be empty"));
    }
    if !is_language(text) {
        return Err(fail(
            path,
            &format!(
                "must be a language code or name like 'en' or 'English' (got {})",
                py_repr_str(value)
            ),
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------- TOML values

/// A TOML value, kept close to Python's `tomllib` output.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Array(Vec<Value>),
    Table(BTreeMap<String, Value>),
}

impl Value {
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Str(_) => "str",
            Value::Int(_) => "int",
            Value::Float(_) => "float",
            Value::Bool(_) => "bool",
            Value::Array(_) => "list",
            Value::Table(_) => "table",
        }
    }

    /// Python's `repr()` of the value — the error messages quote it.
    pub fn to_repr(&self) -> String {
        match self {
            Value::Str(s) => py_repr_str(s),
            Value::Int(i) => i.to_string(),
            Value::Float(f) => py_repr_float(*f),
            Value::Bool(b) => if *b { "True" } else { "False" }.to_string(),
            Value::Array(items) => {
                let inner: Vec<String> = items.iter().map(|v| v.to_repr()).collect();
                format!("[{}]", inner.join(", "))
            }
            Value::Table(map) => {
                let inner: Vec<String> = map
                    .iter()
                    .map(|(k, v)| format!("{k:?}: {}", v.to_repr()))
                    .collect();
                format!("{{{}}}", inner.join(", "))
            }
        }
    }
}

/// Python's `repr()` of a string.
pub fn py_repr_str(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(s.len() + 2);
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || (c as u32) == 0x7f => {
                let _ = write!(out, "\\x{:02x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// Python's `repr()` of a float (shortest round-trip, with Python's exponent rules).
pub fn py_repr_float(value: f64) -> String {
    if value.is_nan() {
        return "nan".into();
    }
    if value.is_infinite() {
        return if value > 0.0 {
            "inf".into()
        } else {
            "-inf".into()
        };
    }
    // Rust's `{}` gives the shortest round-tripping decimal, like Python.
    let mut text = format!("{value}");
    // Python switches to scientific notation outside [1e-4, 1e16).
    let abs = value.abs();
    let needs_exp = abs != 0.0 && (abs < 1e-4 || abs >= 1e16);
    if needs_exp {
        let mut exp = format!("{value:e}");
        // Rust writes `1e30`, Python writes `1e+30`.
        if let Some(pos) = exp.find('e') {
            let (mantissa, e) = exp.split_at(pos);
            let exponent: i32 = e[1..].parse().unwrap_or(0);
            let mantissa = if mantissa.contains('.') {
                mantissa.to_string()
            } else {
                format!("{mantissa}.0")
            };
            exp = format!("{mantissa}e{exponent:+}");
        }
        text = exp;
    } else if !text.contains('.') && !text.contains('e') && !text.contains("inf") {
        text.push_str(".0");
    }
    text
}

fn from_toml(value: toml::Value) -> Value {
    match value {
        toml::Value::String(s) => Value::Str(s),
        toml::Value::Integer(i) => Value::Int(i),
        toml::Value::Float(f) => Value::Float(f),
        toml::Value::Boolean(b) => Value::Bool(b),
        toml::Value::Datetime(d) => Value::Str(d.to_string()),
        toml::Value::Array(items) => Value::Array(items.into_iter().map(from_toml).collect()),
        toml::Value::Table(map) => {
            Value::Table(map.into_iter().map(|(k, v)| (k, from_toml(v))).collect())
        }
    }
}

// ---------------------------------------------------------------- building

macro_rules! check_unknown {
    ($data:expr, $path:expr, [$($field:literal),* $(,)?]) => {{
        let known: &[&str] = &[$($field),*];
        let mut unknown: Vec<&String> = $data
            .keys()
            .filter(|k| !known.contains(&k.as_str()))
            .collect();
        unknown.sort();
        if let Some(first) = unknown.first() {
            return Err(fail(&format!("{}{}", $path, first), "is not a known option"));
        }
    }};
}

fn get_bool(
    data: &BTreeMap<String, Value>,
    path: &str,
    name: &str,
) -> Result<Option<bool>, ConfigError> {
    match data.get(name) {
        None => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(v) => Err(fail(
            &format!("{path}{name}"),
            &format!("must be true/false (got {})", v.to_repr()),
        )),
    }
}

fn get_int(
    data: &BTreeMap<String, Value>,
    path: &str,
    name: &str,
) -> Result<Option<i64>, ConfigError> {
    match data.get(name) {
        None => Ok(None),
        Some(Value::Int(i)) => Ok(Some(*i)),
        Some(v) => Err(fail(
            &format!("{path}{name}"),
            &format!("must be an integer (got {})", v.to_repr()),
        )),
    }
}

fn get_float(
    data: &BTreeMap<String, Value>,
    path: &str,
    name: &str,
) -> Result<Option<f64>, ConfigError> {
    match data.get(name) {
        None => Ok(None),
        Some(Value::Int(i)) => Ok(Some(*i as f64)),
        Some(Value::Float(f)) => Ok(Some(*f)),
        Some(v) => Err(fail(
            &format!("{path}{name}"),
            &format!("must be a number (got {})", v.to_repr()),
        )),
    }
}

fn get_str(
    data: &BTreeMap<String, Value>,
    path: &str,
    name: &str,
) -> Result<Option<String>, ConfigError> {
    match data.get(name) {
        None => Ok(None),
        Some(Value::Str(s)) => Ok(Some(s.clone())),
        Some(v) => Err(fail(
            &format!("{path}{name}"),
            &format!("must be a string (got {})", v.to_repr()),
        )),
    }
}

fn get_str_list(
    data: &BTreeMap<String, Value>,
    path: &str,
    name: &str,
) -> Result<Option<Vec<String>>, ConfigError> {
    match data.get(name) {
        None => Ok(None),
        Some(Value::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Value::Str(s) => out.push(s.clone()),
                    _ => return Err(fail(&format!("{path}{name}"), "must be a list of strings")),
                }
            }
            Ok(Some(out))
        }
        Some(_) => Err(fail(&format!("{path}{name}"), "must be a list of strings")),
    }
}

/// The enum check and the range check for a value that already passed its type check.
fn check_enum_and_range(path: &str, value: &Value) -> Result<(), ConfigError> {
    if let Some(allowed) = enums().get(path) {
        let ok = match value {
            Value::Str(s) => allowed.contains(&s.as_str()),
            _ => false,
        };
        if !ok {
            let list = allowed.join(", ");
            return Err(fail(
                path,
                &format!("must be one of {list} (got {})", value.to_repr()),
            ));
        }
    }
    if let Some(range) = ranges().get(path) {
        let number = match value {
            Value::Int(i) => *i as f64,
            Value::Float(f) => *f,
            _ => f64::NAN,
        };
        if !(range.lo <= number && number <= range.hi) {
            return Err(fail(
                path,
                &format!(
                    "must be between {} and {} (got {})",
                    range.lo_repr,
                    range.hi_repr,
                    value.to_repr()
                ),
            ));
        }
    }
    Ok(())
}

fn build_hotkey(data: &BTreeMap<String, Value>) -> Result<HotkeyConfig, ConfigError> {
    check_unknown!(
        data,
        "hotkey.",
        ["combo", "toggle_mode", "escape_stops", "extra_stops"]
    );
    let mut cfg = HotkeyConfig::default();
    if let Some(v) = get_str(data, "hotkey.", "combo")? {
        cfg.combo = v;
    }
    if let Some(v) = get_str(data, "hotkey.", "toggle_mode")? {
        cfg.toggle_mode = v;
    }
    if let Some(v) = get_bool(data, "hotkey.", "escape_stops")? {
        cfg.escape_stops = v;
    }
    if let Some(v) = get_str_list(data, "hotkey.", "extra_stops")? {
        cfg.extra_stops = v;
    }
    if let Some(v) = data.get("toggle_mode") {
        check_enum_and_range("hotkey.toggle_mode", v)?;
    }
    Ok(cfg)
}

fn build_vosk(data: &BTreeMap<String, Value>) -> Result<VoskConfig, ConfigError> {
    check_unknown!(data, "stt.vosk.", ["model_path"]);
    let mut cfg = VoskConfig::default();
    if let Some(v) = get_str(data, "stt.vosk.", "model_path")? {
        cfg.model_path = v;
    }
    Ok(cfg)
}

fn build_whisper(data: &BTreeMap<String, Value>) -> Result<WhisperConfig, ConfigError> {
    check_unknown!(data, "stt.whisper.", ["model", "device"]);
    let mut cfg = WhisperConfig::default();
    if let Some(v) = get_str(data, "stt.whisper.", "model")? {
        cfg.model = v;
    }
    if let Some(v) = get_str(data, "stt.whisper.", "device")? {
        cfg.device = v;
    }
    if let Some(v) = data.get("device") {
        check_enum_and_range("stt.whisper.device", v)?;
    }
    Ok(cfg)
}

fn build_google_cloud(data: &BTreeMap<String, Value>) -> Result<GoogleCloudConfig, ConfigError> {
    check_unknown!(data, "stt.google_cloud.", ["keyfile"]);
    let mut cfg = GoogleCloudConfig::default();
    if let Some(v) = get_str(data, "stt.google_cloud.", "keyfile")? {
        cfg.keyfile = v;
    }
    Ok(cfg)
}

fn build_chatgpt(data: &BTreeMap<String, Value>) -> Result<ChatGptConfig, ConfigError> {
    check_unknown!(data, "stt.chatgpt.", ["language"]);
    let mut cfg = ChatGptConfig::default();
    if let Some(v) = get_str(data, "stt.chatgpt.", "language")? {
        cfg.language = v;
    }
    Ok(cfg)
}

fn build_stt(data: &BTreeMap<String, Value>) -> Result<SttConfig, ConfigError> {
    check_unknown!(
        data,
        "stt.",
        [
            "provider",
            "language",
            "silence_threshold_seconds",
            "timeout_seconds",
            "fallback_provider",
            "fallback_after",
            "streaming",
            "stream_interim_seconds",
            "stream_pause_seconds",
            "stream_max_segment_seconds",
            "vosk",
            "whisper",
            "google_cloud",
            "chatgpt",
        ]
    );
    let mut cfg = SttConfig::default();
    if let Some(v) = get_str(data, "stt.", "provider")? {
        cfg.provider = v;
    }
    if let Some(v) = get_str(data, "stt.", "language")? {
        cfg.language = v;
    }
    if let Some(v) = get_float(data, "stt.", "silence_threshold_seconds")? {
        cfg.silence_threshold_seconds = v;
    }
    if let Some(v) = get_float(data, "stt.", "timeout_seconds")? {
        cfg.timeout_seconds = v;
    }
    if let Some(v) = get_str(data, "stt.", "fallback_provider")? {
        cfg.fallback_provider = v;
    }
    if let Some(v) = get_int(data, "stt.", "fallback_after")? {
        cfg.fallback_after = v;
    }
    if let Some(v) = get_bool(data, "stt.", "streaming")? {
        cfg.streaming = v;
    }
    if let Some(v) = get_float(data, "stt.", "stream_interim_seconds")? {
        cfg.stream_interim_seconds = v;
    }
    if let Some(v) = get_float(data, "stt.", "stream_pause_seconds")? {
        cfg.stream_pause_seconds = v;
    }
    if let Some(v) = get_float(data, "stt.", "stream_max_segment_seconds")? {
        cfg.stream_max_segment_seconds = v;
    }

    if let Some(Value::Table(t)) = data.get("vosk") {
        cfg.vosk = build_vosk(t)?;
    } else if data.contains_key("vosk") {
        return Err(fail("stt.vosk", "must be a table"));
    }
    if let Some(Value::Table(t)) = data.get("whisper") {
        cfg.whisper = build_whisper(t)?;
    } else if data.contains_key("whisper") {
        return Err(fail("stt.whisper", "must be a table"));
    }
    if let Some(Value::Table(t)) = data.get("google_cloud") {
        cfg.google_cloud = build_google_cloud(t)?;
    } else if data.contains_key("google_cloud") {
        return Err(fail("stt.google_cloud", "must be a table"));
    }
    if let Some(Value::Table(t)) = data.get("chatgpt") {
        cfg.chatgpt = build_chatgpt(t)?;
    } else if data.contains_key("chatgpt") {
        return Err(fail("stt.chatgpt", "must be a table"));
    }

    for (name, path) in [
        ("provider", "stt.provider"),
        ("silence_threshold_seconds", "stt.silence_threshold_seconds"),
        ("timeout_seconds", "stt.timeout_seconds"),
        ("fallback_after", "stt.fallback_after"),
        ("stream_interim_seconds", "stt.stream_interim_seconds"),
        ("stream_pause_seconds", "stt.stream_pause_seconds"),
        (
            "stream_max_segment_seconds",
            "stt.stream_max_segment_seconds",
        ),
    ] {
        if let Some(v) = data.get(name) {
            check_enum_and_range(path, v)?;
        }
    }
    Ok(cfg)
}

fn build_audio(data: &BTreeMap<String, Value>) -> Result<AudioConfig, ConfigError> {
    check_unknown!(
        data,
        "audio.",
        [
            "device",
            "backend",
            "blocksize",
            "max_buffer_seconds",
            "debug_save_audio",
            "pause_media",
        ]
    );
    let mut cfg = AudioConfig::default();
    if let Some(v) = get_str(data, "audio.", "device")? {
        cfg.device = v;
    }
    if let Some(v) = get_str(data, "audio.", "backend")? {
        cfg.backend = v;
    }
    if let Some(v) = get_int(data, "audio.", "blocksize")? {
        cfg.blocksize = v;
    }
    if let Some(v) = get_float(data, "audio.", "max_buffer_seconds")? {
        cfg.max_buffer_seconds = v;
    }
    if let Some(v) = get_bool(data, "audio.", "debug_save_audio")? {
        cfg.debug_save_audio = v;
    }
    if let Some(v) = get_bool(data, "audio.", "pause_media")? {
        cfg.pause_media = v;
    }
    for (name, path) in [
        ("backend", "audio.backend"),
        ("blocksize", "audio.blocksize"),
        ("max_buffer_seconds", "audio.max_buffer_seconds"),
    ] {
        if let Some(v) = data.get(name) {
            check_enum_and_range(path, v)?;
        }
    }
    Ok(cfg)
}

fn build_overlay(data: &BTreeMap<String, Value>) -> Result<OverlayConfig, ConfigError> {
    check_unknown!(
        data,
        "overlay.",
        [
            "enabled",
            "position",
            "anchor_horizontal",
            "offset_x",
            "offset_y",
            "theme",
            "opacity",
            "width",
            "height",
            "show_partial_text",
            "show_audio_meter",
            "font",
            "font_size",
            "style",
            "animations",
            "show_transcript",
            "transcript_words",
            "follow_mouse",
            "accent",
            "fade_ms",
            "sounds",
        ]
    );
    let mut cfg = OverlayConfig::default();
    if let Some(v) = get_bool(data, "overlay.", "enabled")? {
        cfg.enabled = v;
    }
    if let Some(v) = get_str(data, "overlay.", "position")? {
        cfg.position = v;
    }
    if let Some(v) = get_str(data, "overlay.", "anchor_horizontal")? {
        cfg.anchor_horizontal = v;
    }
    if let Some(v) = get_int(data, "overlay.", "offset_x")? {
        cfg.offset_x = v;
    }
    if let Some(v) = get_int(data, "overlay.", "offset_y")? {
        cfg.offset_y = v;
    }
    if let Some(v) = get_str(data, "overlay.", "theme")? {
        cfg.theme = v.clone();
        // A theme is either a palette name (case-insensitive) or a CSS file.
        if is_theme_path(&v) {
            check_theme_path("overlay.theme", &v)?;
        } else if !theme_names_lower().contains(&v.trim().to_lowercase()) {
            let list = enums()["overlay.theme"].join(", ");
            return Err(fail(
                "overlay.theme",
                &format!("must be one of {list} (got {})", py_repr_str(&v)),
            ));
        }
    }
    if let Some(v) = get_float(data, "overlay.", "opacity")? {
        cfg.opacity = v;
    }
    if let Some(v) = get_int(data, "overlay.", "width")? {
        cfg.width = v;
    }
    if let Some(v) = get_int(data, "overlay.", "height")? {
        cfg.height = v;
    }
    if let Some(v) = get_bool(data, "overlay.", "show_partial_text")? {
        cfg.show_partial_text = v;
    }
    if let Some(v) = get_bool(data, "overlay.", "show_audio_meter")? {
        cfg.show_audio_meter = v;
    }
    if let Some(v) = get_str(data, "overlay.", "font")? {
        cfg.font = v;
    }
    if let Some(v) = get_float(data, "overlay.", "font_size")? {
        cfg.font_size = v;
    }
    if let Some(v) = get_str(data, "overlay.", "style")? {
        cfg.style = v;
    }
    if let Some(v) = get_bool(data, "overlay.", "animations")? {
        cfg.animations = v;
    }
    if let Some(v) = get_bool(data, "overlay.", "show_transcript")? {
        cfg.show_transcript = v;
    }
    if let Some(v) = get_int(data, "overlay.", "transcript_words")? {
        cfg.transcript_words = v;
    }
    if let Some(v) = get_bool(data, "overlay.", "follow_mouse")? {
        cfg.follow_mouse = v;
    }
    if let Some(v) = get_str(data, "overlay.", "accent")? {
        check_accent("overlay.accent", &v)?;
        cfg.accent = v;
    }
    if let Some(v) = get_int(data, "overlay.", "fade_ms")? {
        cfg.fade_ms = v;
    }
    if let Some(v) = get_bool(data, "overlay.", "sounds")? {
        cfg.sounds = v;
    }
    for (name, path) in [
        ("position", "overlay.position"),
        ("anchor_horizontal", "overlay.anchor_horizontal"),
        ("style", "overlay.style"),
        ("opacity", "overlay.opacity"),
        ("offset_x", "overlay.offset_x"),
        ("offset_y", "overlay.offset_y"),
        ("width", "overlay.width"),
        ("height", "overlay.height"),
        ("font_size", "overlay.font_size"),
        ("transcript_words", "overlay.transcript_words"),
        ("fade_ms", "overlay.fade_ms"),
    ] {
        if let Some(v) = data.get(name) {
            check_enum_and_range(path, v)?;
        }
    }
    Ok(cfg)
}

fn build_injector(data: &BTreeMap<String, Value>) -> Result<InjectorConfig, ConfigError> {
    check_unknown!(
        data,
        "injector.",
        [
            "backend",
            "typing_delay_ms",
            "strip_whitespace",
            "paste_shortcut",
            "restore_clipboard",
            "release_modifiers",
        ]
    );
    let mut cfg = InjectorConfig::default();
    if let Some(v) = get_str(data, "injector.", "backend")? {
        cfg.backend = v;
    }
    if let Some(v) = get_int(data, "injector.", "typing_delay_ms")? {
        cfg.typing_delay_ms = v;
    }
    if let Some(v) = get_bool(data, "injector.", "strip_whitespace")? {
        cfg.strip_whitespace = v;
    }
    if let Some(v) = get_str(data, "injector.", "paste_shortcut")? {
        cfg.paste_shortcut = v;
    }
    if let Some(v) = get_bool(data, "injector.", "restore_clipboard")? {
        cfg.restore_clipboard = v;
    }
    if let Some(v) = get_bool(data, "injector.", "release_modifiers")? {
        cfg.release_modifiers = v;
    }
    for (name, path) in [
        ("backend", "injector.backend"),
        ("paste_shortcut", "injector.paste_shortcut"),
        ("typing_delay_ms", "injector.typing_delay_ms"),
    ] {
        if let Some(v) = data.get(name) {
            check_enum_and_range(path, v)?;
        }
    }
    Ok(cfg)
}

fn build_postprocess(data: &BTreeMap<String, Value>) -> Result<PostprocessConfig, ConfigError> {
    check_unknown!(
        data,
        "postprocess.",
        [
            "capitalize_first",
            "auto_punctuate",
            "normalize_zwnj",
            "digits",
            "persian_punctuation",
            "english_terms",
            "filter_hallucinations",
            "voice_commands",
            "custom_replacements",
        ]
    );
    let mut cfg = PostprocessConfig::default();
    if let Some(v) = get_bool(data, "postprocess.", "capitalize_first")? {
        cfg.capitalize_first = v;
    }
    if let Some(v) = get_bool(data, "postprocess.", "auto_punctuate")? {
        cfg.auto_punctuate = v;
    }
    if let Some(v) = get_bool(data, "postprocess.", "normalize_zwnj")? {
        cfg.normalize_zwnj = v;
    }
    if let Some(v) = get_str(data, "postprocess.", "digits")? {
        cfg.digits = v;
    }
    if let Some(v) = get_bool(data, "postprocess.", "persian_punctuation")? {
        cfg.persian_punctuation = v;
    }
    if let Some(v) = get_bool(data, "postprocess.", "english_terms")? {
        cfg.english_terms = v;
    }
    if let Some(v) = get_bool(data, "postprocess.", "filter_hallucinations")? {
        cfg.filter_hallucinations = v;
    }
    if let Some(v) = get_bool(data, "postprocess.", "voice_commands")? {
        cfg.voice_commands = v;
    }
    if let Some(value) = data.get("custom_replacements") {
        match value {
            Value::Table(map) => {
                let mut pairs = Vec::new();
                for (k, v) in map {
                    match v {
                        Value::Str(s) => pairs.push((k.clone(), s.clone())),
                        _ => {
                            return Err(fail(
                                "postprocess.custom_replacements",
                                "must be a table of string → string",
                            ))
                        }
                    }
                }
                cfg.custom_replacements = pairs;
            }
            _ => {
                return Err(fail(
                    "postprocess.custom_replacements",
                    "must be a table of string → string",
                ))
            }
        }
    }
    if let Some(v) = data.get("digits") {
        check_enum_and_range("postprocess.digits", v)?;
    }
    Ok(cfg)
}

fn build_network(data: &BTreeMap<String, Value>) -> Result<NetworkConfig, ConfigError> {
    check_unknown!(data, "network.", ["proxy", "no_proxy"]);
    let mut cfg = NetworkConfig::default();
    if let Some(v) = get_str(data, "network.", "proxy")? {
        cfg.proxy = v;
    }
    if let Some(v) = get_str(data, "network.", "no_proxy")? {
        cfg.no_proxy = v;
    }
    Ok(cfg)
}

fn build_translate(data: &BTreeMap<String, Value>) -> Result<TranslateConfig, ConfigError> {
    check_unknown!(
        data,
        "translate.",
        [
            "enabled",
            "language",
            "source",
            "timeout_seconds",
            "backend"
        ]
    );
    let mut cfg = TranslateConfig::default();
    if let Some(v) = get_bool(data, "translate.", "enabled")? {
        cfg.enabled = v;
    }
    if let Some(v) = get_str(data, "translate.", "language")? {
        check_language("translate.language", &v)?;
        cfg.language = v;
    }
    if let Some(v) = get_str(data, "translate.", "source")? {
        check_language("translate.source", &v)?;
        cfg.source = v;
    }
    if let Some(v) = get_float(data, "translate.", "timeout_seconds")? {
        cfg.timeout_seconds = v;
    }
    if let Some(v) = get_str(data, "translate.", "backend")? {
        cfg.backend = v;
    }
    for (name, path) in [
        ("backend", "translate.backend"),
        ("timeout_seconds", "translate.timeout_seconds"),
    ] {
        if let Some(v) = data.get(name) {
            check_enum_and_range(path, v)?;
        }
    }
    Ok(cfg)
}

/// Cross-field checks that single-field validation can't express.
pub fn validate(cfg: Config) -> Result<Config, ConfigError> {
    if cfg.stt.provider == "whisper" && !WHISPER_MODELS.contains(&cfg.stt.whisper.model.as_str()) {
        return Err(fail(
            "stt.whisper.model",
            &format!("must be one of {}", WHISPER_MODELS.join(", ")),
        ));
    }
    if cfg.stt.provider == "google_cloud" && cfg.stt.google_cloud.keyfile.is_empty() {
        return Err(fail(
            "stt.google_cloud.keyfile",
            "is required when provider = \"google_cloud\"",
        ));
    }
    let fb = &cfg.stt.fallback_provider;
    if !fb.is_empty() && !PROVIDERS.contains(&fb.as_str()) {
        return Err(fail(
            "stt.fallback_provider",
            &format!("must be empty or one of {}", PROVIDERS.join(", ")),
        ));
    }
    if cfg.hotkey.combo.trim().is_empty() {
        return Err(fail("hotkey.combo", "must not be empty"));
    }
    if !cfg.network.proxy.trim().is_empty() {
        if let Err(e) = parse_proxy(&cfg.network.proxy) {
            return Err(fail("network.proxy", &e.to_string()));
        }
    }
    Ok(cfg)
}

/// Build a configuration from a parsed TOML table.
pub fn parse_config(data: &BTreeMap<String, Value>) -> Result<Config, ConfigError> {
    let mut cfg = Config {
        log_level: "INFO".into(),
        notify_errors: true,
        ..Default::default()
    };
    check_unknown!(
        data,
        "",
        [
            "log_level",
            "notify_errors",
            "hotkey",
            "stt",
            "audio",
            "overlay",
            "injector",
            "postprocess",
            "network",
            "translate",
        ]
    );
    if let Some(v) = get_str(data, "", "log_level")? {
        cfg.log_level = v;
    }
    if let Some(v) = get_bool(data, "", "notify_errors")? {
        cfg.notify_errors = v;
    }
    for (name, path) in [("log_level", "log_level")] {
        if let Some(v) = data.get(name) {
            check_enum_and_range(path, v)?;
        }
    }
    match data.get("hotkey") {
        Some(Value::Table(t)) => cfg.hotkey = build_hotkey(t)?,
        Some(_) => return Err(fail("hotkey", "must be a table")),
        None => {}
    }
    match data.get("stt") {
        Some(Value::Table(t)) => cfg.stt = build_stt(t)?,
        Some(_) => return Err(fail("stt", "must be a table")),
        None => {}
    }
    match data.get("audio") {
        Some(Value::Table(t)) => cfg.audio = build_audio(t)?,
        Some(_) => return Err(fail("audio", "must be a table")),
        None => {}
    }
    match data.get("overlay") {
        Some(Value::Table(t)) => cfg.overlay = build_overlay(t)?,
        Some(_) => return Err(fail("overlay", "must be a table")),
        None => {}
    }
    match data.get("injector") {
        Some(Value::Table(t)) => cfg.injector = build_injector(t)?,
        Some(_) => return Err(fail("injector", "must be a table")),
        None => {}
    }
    match data.get("postprocess") {
        Some(Value::Table(t)) => cfg.postprocess = build_postprocess(t)?,
        Some(_) => return Err(fail("postprocess", "must be a table")),
        None => {}
    }
    match data.get("network") {
        Some(Value::Table(t)) => cfg.network = build_network(t)?,
        Some(_) => return Err(fail("network", "must be a table")),
        None => {}
    }
    match data.get("translate") {
        Some(Value::Table(t)) => cfg.translate = build_translate(t)?,
        Some(_) => return Err(fail("translate", "must be a table")),
        None => {}
    }
    validate(cfg)
}

fn read_toml(path: &Path) -> Result<BTreeMap<String, Value>, ConfigError> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            return Err(ConfigError(format!(
                "config: cannot read {}: {}",
                path.display(),
                e
            )))
        }
    };
    let parsed: toml::Value = match toml::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            return Err(ConfigError(format!(
                "config: {} is not valid TOML: {}",
                path.display(),
                e
            )))
        }
    };
    let table = match parsed {
        toml::Value::Table(t) => t,
        _ => toml::map::Map::new(),
    };
    Ok(table.into_iter().map(|(k, v)| (k, from_toml(v))).collect())
}

/// Tables merge recursively; every other value in `override` replaces the base value.
pub fn deep_merge(
    base: &BTreeMap<String, Value>,
    override_map: &BTreeMap<String, Value>,
) -> BTreeMap<String, Value> {
    let mut out = base.clone();
    for (k, v) in override_map {
        out.insert(
            k.clone(),
            match (v, out.get(k)) {
                (Value::Table(new), Some(Value::Table(old))) => Value::Table(deep_merge(old, new)),
                _ => v.clone(),
            },
        );
    }
    out
}

fn profile_name_pattern(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The directory the profiles live in.
pub fn profiles_dir(config_path: Option<&Path>) -> PathBuf {
    let base = match config_path {
        Some(p) => p.to_path_buf(),
        None => default_config_path(),
    };
    base.parent()
        .map(|p| p.join("profiles"))
        .unwrap_or_else(|| PathBuf::from("profiles"))
}

/// The names of the available profiles, sorted.
pub fn list_profiles(config_path: Option<&Path>) -> Vec<String> {
    let dir = profiles_dir(config_path);
    let mut names: Vec<String> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().map(|e| e == "toml").unwrap_or(false) {
                if let Some(stem) = path.file_stem() {
                    names.push(stem.to_string_lossy().to_string());
                }
            }
        }
    }
    names.sort();
    names
}

/// True when `name` may be used as a profile name.
pub fn valid_profile_name(name: &str) -> bool {
    profile_name_pattern(name)
}

/// Load the configuration from `path` (optionally overlaid with `profiles/<profile>.toml`).
pub fn load_config(path: Option<&Path>, profile: Option<&str>) -> Result<Config, ConfigError> {
    let path = path
        .map(|p| p.to_path_buf())
        .unwrap_or_else(default_config_path);
    let mut data = if path.exists() {
        read_toml(&path)?
    } else {
        BTreeMap::new()
    };
    if let Some(profile) = profile {
        if !valid_profile_name(profile) {
            return Err(ConfigError(format!(
                "config: invalid profile name '{profile}'"
            )));
        }
        let ppath = profiles_dir(Some(&path)).join(format!("{profile}.toml"));
        if !ppath.exists() {
            return Err(ConfigError(format!(
                "config: profile '{profile}' not found ({})",
                ppath.display()
            )));
        }
        let overlay = read_toml(&ppath)?;
        data = deep_merge(&data, &overlay);
    }
    parse_config(&data)
}

pub const SAMPLE_CONFIG: &str = r##"# VoiceType configuration — every key is optional; these are the defaults.
log_level = "INFO"
notify_errors = true       # desktop notification on errors (notify-send)

[hotkey]
combo = "super+alt+v"      # used by install-user.sh and the optional evdev listener
toggle_mode = "press"      # press | hold (hold needs the evdev listener + group 'input')
escape_stops = true
extra_stops = ["esc"]

[stt]
provider = "chatgpt"        # chatgpt | google_free | google_cloud | vosk | whisper
language = "fa-IR"
silence_threshold_seconds = 3.0
timeout_seconds = 60.0
fallback_provider = "vosk" # after N consecutive failures; "" disables
fallback_after = 3
streaming = true           # text appears while you speak (segments are sent at pauses)
stream_interim_seconds = 1.5   # refresh the sentence in progress; 0 = only at pauses
stream_pause_seconds = 0.6
stream_max_segment_seconds = 12.0

[stt.vosk]
model_path = "/usr/share/vosk/vosk-model-fa-0.42"

[stt.whisper]
model = "small"
device = "cpu"

[stt.google_cloud]
keyfile = ""

[stt.chatgpt]
language = ""              # empty = the service decides; e.g. "fa"

[audio]
device = ""
backend = "auto"          # auto | pipewire | portaudio
blocksize = 1600
debug_save_audio = false
pause_media = false        # pause playing media (playerctl) while recording

[overlay]
enabled = true
position = "bottom"
anchor_horizontal = "center"
offset_x = 0
offset_y = 50
theme = "nocturne"         # palette name (nocturne, tokyo-night, nord, …), legacy dark/light, or a .css path
opacity = 0.86
width = 360                # the fixed width of the card
height = 128               # the fixed height of the card
show_partial_text = true
show_audio_meter = true
font = ""                   # empty = the system's own font; e.g. "JetBrains Mono"
font_size = 0.0             # 0 = the system's own size; otherwise in points
style = "hud"              # deprecated: the card has one shape now
animations = true          # master switch for the animated transitions
show_transcript = true     # live word-by-word transcript on the card
transcript_words = 8       # how many words the live preview keeps
follow_mouse = true        # the card follows the mouse to the other monitor
accent = ""                # hex accent override, e.g. "#7aa2f7"; "" = palette default
fade_ms = 140              # show/hide fade duration in milliseconds
sounds = false             # audible start/stop/error cues

[injector]
backend = "auto"           # auto | paste | wtype | ydotool | xdotool
typing_delay_ms = 0
strip_whitespace = false
paste_shortcut = "auto"
restore_clipboard = true

[network]
proxy = ""                 # http://host:port | socks5h://user:pass@host:1080  ("" = use HTTP(S)_PROXY env vars)
no_proxy = "localhost,127.0.0.1,::1"

[postprocess]
capitalize_first = true
auto_punctuate = true
normalize_zwnj = true
digits = "keep"            # keep | latin | persian
persian_punctuation = true
english_terms = true
filter_hallucinations = true
voice_commands = false

[postprocess.custom_replacements]
# "می شود" = "می‌شود"

[translate]
enabled = false          # translate the transcript into `language` before injecting it
language = "en"          # target language: a code ("en") or a name ("English")
source = "auto"          # "auto" detects the language you spoke
timeout_seconds = 15.0   # give up on a translation after this many seconds
backend = "auto"         # auto | services | googletrans
"##;

/// Create a commented sample config if none exists.  Returns (path, created).
pub fn ensure_default_config(path: Option<&Path>) -> (PathBuf, bool) {
    let path = path
        .map(|p| p.to_path_buf())
        .unwrap_or_else(default_config_path);
    if path.exists() {
        return (path, false);
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&path, SAMPLE_CONFIG);
    (path, true)
}

/// The result of [`repair_config`].
#[derive(Debug, Clone)]
pub struct ConfigRepair {
    pub path: PathBuf,
    /// "created" | "repaired" | "ok"
    pub status: String,
    pub backup: Option<PathBuf>,
}

/// A free backup name next to `path` (`config.toml.bak-20260101-120000`).
pub fn config_backup_path(path: &Path) -> PathBuf {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "config.toml".into());
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let mut candidate = parent.join(format!("{name}.bak-{stamp}"));
    let mut n = 1;
    while candidate.exists() {
        candidate = parent.join(format!("{name}.bak-{stamp}-{n}"));
        n += 1;
    }
    candidate
}

/// Make sure a *usable* config file exists.
pub fn repair_config(path: Option<&Path>) -> ConfigRepair {
    let path = path
        .map(|p| p.to_path_buf())
        .unwrap_or_else(default_config_path);
    if !path.exists() {
        ensure_default_config(Some(&path));
        return ConfigRepair {
            path,
            status: "created".into(),
            backup: None,
        };
    }
    match load_config(Some(&path), None) {
        Ok(_) => ConfigRepair {
            path,
            status: "ok".into(),
            backup: None,
        },
        Err(_) => {
            let backup = config_backup_path(&path);
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::copy(&path, &backup);
            let _ = std::fs::write(&path, SAMPLE_CONFIG);
            ConfigRepair {
                path,
                status: "repaired".into(),
                backup: Some(backup),
            }
        }
    }
}

/// Thread-safe holder of the current immutable [`Config`].
#[derive(Debug, Clone)]
pub struct ConfigManager {
    path: PathBuf,
    profile: Arc<Mutex<Option<String>>>,
    config: Arc<Mutex<Config>>,
}

impl ConfigManager {
    pub fn new(path: Option<&Path>) -> Result<ConfigManager, ConfigError> {
        let path = path
            .map(|p| p.to_path_buf())
            .unwrap_or_else(default_config_path);
        let config = load_config(Some(&path), None)?;
        Ok(ConfigManager {
            path,
            profile: Arc::new(Mutex::new(None)),
            config: Arc::new(Mutex::new(config)),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn profile(&self) -> Option<String> {
        self.profile
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// The current configuration.
    pub fn get(&self) -> Config {
        self.config
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Re-read the file.  On error the previous config stays active and the error is raised.
    pub fn reload(&self) -> Result<Config, ConfigError> {
        let profile = self.profile();
        let new = load_config(Some(&self.path), profile.as_deref())?;
        *self.config.lock().unwrap_or_else(|e| e.into_inner()) = new.clone();
        Ok(new)
    }

    /// Switch profile (`None` = the base config).  On error nothing changes.
    pub fn set_profile(&self, name: Option<&str>) -> Result<Config, ConfigError> {
        let new = load_config(Some(&self.path), name)?;
        *self.config.lock().unwrap_or_else(|e| e.into_inner()) = new.clone();
        *self.profile.lock().unwrap_or_else(|e| e.into_inner()) = name.map(|s| s.to_string());
        Ok(new)
    }

    /// Cycle: base → profile1 → profile2 → … → base.
    pub fn next_profile(&self) -> Result<Option<String>, ConfigError> {
        let names = list_profiles(Some(&self.path));
        if names.is_empty() {
            return Err(ConfigError(format!(
                "config: no profiles found in {}",
                profiles_dir(Some(&self.path)).display()
            )));
        }
        match self.profile() {
            None => Ok(Some(names[0].clone())),
            Some(current) => {
                let index = names
                    .iter()
                    .position(|n| n == &current)
                    .map(|i| i + 1)
                    .unwrap_or(0);
                if index < names.len() {
                    Ok(Some(names[index].clone()))
                } else {
                    Ok(None)
                }
            }
        }
    }
}
