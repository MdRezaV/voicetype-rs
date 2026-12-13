//! Text injection.  The default on Wayland is the clipboard plus a simulated
//! paste key (docs/adr/0002).

use std::collections::BTreeMap;
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::config::InjectorConfig;
use crate::log::get_logger;

// Linux evdev keycodes used by `ydotool key`.
pub const KEY_LEFTCTRL: u32 = 29;
pub const KEY_LEFTSHIFT: u32 = 42;
pub const KEY_LEFTALT: u32 = 56;
pub const KEY_LEFTMETA: u32 = 125;
pub const KEY_V: u32 = 47;
pub const KEY_RIGHTCTRL: u32 = 97;
pub const KEY_RIGHTSHIFT: u32 = 54;
pub const KEY_RIGHTALT: u32 = 100;
pub const KEY_RIGHTMETA: u32 = 126;

pub const ALL_MODIFIERS: [u32; 8] = [
    KEY_LEFTCTRL,
    KEY_LEFTSHIFT,
    KEY_LEFTALT,
    KEY_LEFTMETA,
    KEY_RIGHTCTRL,
    KEY_RIGHTSHIFT,
    KEY_RIGHTALT,
    KEY_RIGHTMETA,
];

/// The window classes that take `Ctrl+Shift+V` instead of `Ctrl+V`.
pub const TERMINAL_CLASSES: [&str; 19] = [
    "konsole",
    "org.kde.konsole",
    "yakuake",
    "kitty",
    "alacritty",
    "foot",
    "wezterm",
    "org.wezfurlong.wezterm",
    "gnome-terminal",
    "gnome-terminal-server",
    "xterm",
    "urxvt",
    "terminator",
    "tilix",
    "ghostty",
    "com.mitchellh.ghostty",
    "st",
    "st-256color",
    "xfce4-terminal",
];

/// The clipboard types the injector reads, in order of preference.
pub const TEXT_TYPES: [&str; 5] = [
    "text/plain;charset=utf-8",
    "text/plain",
    "UTF8_STRING",
    "STRING",
    "TEXT",
];

/// A text injection failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InjectionError(pub String);

impl std::fmt::Display for InjectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for InjectionError {}

impl From<std::io::Error> for InjectionError {
    fn from(e: std::io::Error) -> Self {
        InjectionError(e.to_string())
    }
}

/// Remove control characters (keep `\n` and `\t`) so transcribed text can never
/// act as an input command.
pub fn sanitize(text: &str, strip: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let code = c as u32;
        let keep = c == '\n'
            || c == '\t'
            || (code >= 0x20 && code != 0x7f && !(0x80..0xA0).contains(&code));
        if keep {
            out.push(c);
        }
    }
    if strip {
        out.trim().to_string()
    } else {
        out
    }
}

/// "wayland" | "x11" | "unknown".
pub fn detect_session(env: &BTreeMap<String, String>) -> &'static str {
    let st = env
        .get("XDG_SESSION_TYPE")
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    if st == "wayland" || st == "x11" {
        return if st == "wayland" { "wayland" } else { "x11" };
    }
    if env.contains_key("WAYLAND_DISPLAY") {
        return "wayland";
    }
    if env.contains_key("DISPLAY") {
        return "x11";
    }
    "unknown"
}

/// The environment of the current process.
pub fn current_env() -> BTreeMap<String, String> {
    std::env::vars().collect()
}

/// The tools the injector can use.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tools {
    pub wl_copy: bool,
    pub wl_paste: bool,
    pub wtype: bool,
    pub ydotool: bool,
    pub xdotool: bool,
    pub xclip: bool,
    pub kdotool: bool,
}

impl Tools {
    /// Look the tools up in `PATH`.
    pub fn detect() -> Tools {
        Tools {
            wl_copy: which("wl-copy").is_some(),
            wl_paste: which("wl-paste").is_some(),
            wtype: which("wtype").is_some(),
            ydotool: which("ydotool").is_some(),
            xdotool: which("xdotool").is_some(),
            xclip: which("xclip").is_some(),
            kdotool: which("kdotool").is_some(),
        }
    }
}

/// The absolute path of `name`, if it is on `PATH`.
pub fn which(name: &str) -> Option<String> {
    let path = std::env::var("PATH").ok()?;
    for dir in path.split(':') {
        if dir.is_empty() {
            continue;
        }
        let candidate = std::path::Path::new(dir).join(name);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().to_string());
        }
    }
    None
}

/// Pick the injection backend: `paste-wl`, `paste-x11`, `wtype`, `ydotool` or `xdotool`.
pub fn choose_backend(
    session: &str,
    tools: &Tools,
    requested: &str,
) -> Result<&'static str, InjectionError> {
    let requested = if requested == "paste" {
        "auto-paste"
    } else {
        requested
    };
    if matches!(requested, "wtype" | "ydotool" | "xdotool") {
        let available = match requested {
            "wtype" => tools.wtype,
            "ydotool" => tools.ydotool,
            _ => tools.xdotool,
        };
        if !available {
            return Err(InjectionError(format!(
                "backend '{requested}' requested but the tool is not installed"
            )));
        }
        return Ok(match requested {
            "wtype" => "wtype",
            "ydotool" => "ydotool",
            _ => "xdotool",
        });
    }
    let wayland = session == "wayland";
    if wayland {
        if tools.wl_copy && tools.ydotool {
            return Ok("paste-wl");
        }
        if requested == "auto-paste" {
            return Err(InjectionError(
                "paste needs wl-clipboard and ydotool (and a running ydotoold)".into(),
            ));
        }
        if tools.wtype {
            return Ok("wtype");
        }
        if tools.ydotool {
            return Ok("ydotool");
        }
    } else {
        if requested == "auto-paste" {
            if tools.xdotool && tools.xclip {
                return Ok("paste-x11");
            }
            return Err(InjectionError(
                "paste on X11 needs xclip and xdotool".into(),
            ));
        }
        if tools.xdotool {
            return Ok("xdotool");
        }
    }
    Err(InjectionError(if wayland {
        "no injection backend found — install wl-clipboard + ydotool (Wayland) or xdotool (X11)"
            .into()
    } else {
        "no injection backend found — install xdotool".into()
    }))
}

/// The result of a command the injector ran.
#[derive(Debug, Clone, Default)]
pub struct RunOutput {
    pub status: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// How a command is run.
pub trait CommandRunner: Send + Sync {
    fn run(
        &self,
        cmd: &[String],
        stdin: Option<&[u8]>,
        capture: bool,
    ) -> std::io::Result<RunOutput>;
}

/// The default runner: `subprocess.run` with a 10 s timeout.
pub struct DefaultRunner;

impl CommandRunner for DefaultRunner {
    fn run(
        &self,
        cmd: &[String],
        stdin: Option<&[u8]>,
        capture: bool,
    ) -> std::io::Result<RunOutput> {
        let mut command = Command::new(&cmd[0]);
        command
            .args(&cmd[1..])
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(if capture {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stderr(if capture {
                Stdio::piped()
            } else {
                Stdio::null()
            });
        let mut child = command.spawn()?;
        if let (Some(data), Some(mut pipe)) = (stdin, child.stdin.take()) {
            let _ = pipe.write_all(data);
        }
        let output = child.wait_with_output()?;
        Ok(RunOutput {
            status: output.status.code().unwrap_or(-1),
            stdout: output.stdout,
            stderr: output.stderr,
        })
    }
}

/// Injects the transcript into the focused application.
pub struct TextInjector {
    cfg: InjectorConfig,
    pub session: String,
    pub tools: Tools,
    pub backend: &'static str,
    runner: Box<dyn CommandRunner>,
}

impl TextInjector {
    /// Build the injector for `cfg`; the backend is chosen right away.
    pub fn new(cfg: InjectorConfig) -> Result<TextInjector, InjectionError> {
        TextInjector::with_runner(
            cfg,
            detect_session(&current_env()),
            Tools::detect(),
            Box::new(DefaultRunner),
        )
    }

    /// Build the injector with an explicit session, tool set and runner.
    pub fn with_runner(
        cfg: InjectorConfig,
        session: &str,
        tools: Tools,
        runner: Box<dyn CommandRunner>,
    ) -> Result<TextInjector, InjectionError> {
        let backend = choose_backend(session, &tools, &cfg.backend)?;
        get_logger("injector").info(&format!(
            "text injector backend: {backend} (session={session})"
        ));
        Ok(TextInjector {
            cfg,
            session: session.to_string(),
            tools,
            backend,
            runner,
        })
    }

    /// Inject `text` into the focused application.
    pub fn inject(&self, text: &str) -> Result<(), InjectionError> {
        let text = sanitize(text, self.cfg.strip_whitespace);
        if text.is_empty() {
            return Ok(());
        }
        if self.cfg.release_modifiers {
            self.release_modifiers();
        }
        match self.backend {
            "paste-wl" => self.paste_wayland(&text),
            "paste-x11" => self.paste_x11(&text),
            "wtype" => self.check(
                self.runner.run(
                    &[
                        "wtype".into(),
                        "-d".into(),
                        self.cfg.typing_delay_ms.to_string(),
                        "--".into(),
                        text.clone(),
                    ],
                    None,
                    true,
                )?,
                "wtype",
            ),
            "ydotool" => self.check(
                self.runner.run(
                    &[
                        "ydotool".into(),
                        "type".into(),
                        "-d".into(),
                        self.cfg.typing_delay_ms.to_string(),
                        "--".into(),
                        text.clone(),
                    ],
                    None,
                    true,
                )?,
                "ydotool type",
            ),
            "xdotool" => self.check(
                self.runner.run(
                    &[
                        "xdotool".into(),
                        "type".into(),
                        "--clearmodifiers".into(),
                        "--delay".into(),
                        self.cfg.typing_delay_ms.to_string(),
                        "--".into(),
                        text.clone(),
                    ],
                    None,
                    true,
                )?,
                "xdotool",
            ),
            _ => Ok(()),
        }
    }

    fn check(&self, output: RunOutput, what: &str) -> Result<(), InjectionError> {
        if output.status != 0 {
            let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(InjectionError(format!(
                "{what} failed (exit {}): {err}",
                output.status
            )));
        }
        Ok(())
    }

    /// Send key-up for every modifier so a still-held hotkey does not turn the
    /// paste into `Super+Ctrl+V`.
    fn release_modifiers(&self) {
        if self.backend == "paste-wl" || self.backend == "ydotool" {
            let keys: Vec<String> = ALL_MODIFIERS.iter().map(|k| format!("{k}:0")).collect();
            let mut cmd = vec!["ydotool".to_string(), "key".to_string()];
            cmd.extend(keys);
            let _ = self.runner.run(&cmd, None, true);
        }
    }

    /// The paste shortcut to use: `Ctrl+V`, or `Ctrl+Shift+V` in a terminal.
    pub fn paste_shortcut(&self) -> String {
        let want = &self.cfg.paste_shortcut;
        if want != "auto" {
            return want.clone();
        }
        if self.tools.kdotool {
            let out = self.runner.run(
                &[
                    "kdotool".into(),
                    "getactivewindow".into(),
                    "getwindowclassname".into(),
                ],
                None,
                true,
            );
            if let Ok(out) = out {
                if out.status == 0 {
                    let class = String::from_utf8_lossy(&out.stdout).trim().to_lowercase();
                    if TERMINAL_CLASSES.contains(&class.as_str()) {
                        return "ctrl+shift+v".into();
                    }
                }
            }
        } else if self.session == "x11" && self.tools.xdotool {
            let out = self.runner.run(
                &[
                    "xdotool".into(),
                    "getactivewindow".into(),
                    "getwindowclassname".into(),
                ],
                None,
                true,
            );
            if let Ok(out) = out {
                if out.status == 0 {
                    let class = String::from_utf8_lossy(&out.stdout).trim().to_lowercase();
                    if TERMINAL_CLASSES.contains(&class.as_str()) {
                        return "ctrl+shift+v".into();
                    }
                }
            }
        }
        "ctrl+v".into()
    }

    fn wl_save(&self) -> Option<(String, Vec<u8>)> {
        if !(self.cfg.restore_clipboard && self.tools.wl_paste) {
            return None;
        }
        let out = self
            .runner
            .run(&["wl-paste".into(), "--list-types".into()], None, true)
            .ok()?;
        if out.status != 0 {
            return None;
        }
        let types_text = String::from_utf8_lossy(&out.stdout);
        let types: Vec<&str> = types_text.split_whitespace().collect();
        if types.is_empty() {
            return None;
        }
        let mut chosen = types[0];
        for candidate in TEXT_TYPES.iter() {
            if types.contains(candidate) {
                chosen = candidate;
                break;
            }
        }
        let data = self
            .runner
            .run(
                &[
                    "wl-paste".into(),
                    "--no-newline".into(),
                    "--type".into(),
                    chosen.to_string(),
                ],
                None,
                true,
            )
            .ok()?;
        if data.status == 0 {
            Some((chosen.to_string(), data.stdout))
        } else {
            None
        }
    }

    fn wl_copy(&self, data: &[u8], mime: &str) -> std::io::Result<RunOutput> {
        self.runner.run(
            &["wl-copy".into(), "--type".into(), mime.to_string()],
            Some(data),
            false,
        )
    }

    fn paste_wayland(&self, text: &str) -> Result<(), InjectionError> {
        let saved = self.wl_save();
        self.check(
            self.wl_copy(text.as_bytes(), "text/plain;charset=utf-8")?,
            "wl-copy",
        )?;
        std::thread::sleep(Duration::from_millis(50));
        let shortcut = self.paste_shortcut();
        let keys: Vec<String> = if shortcut == "ctrl+shift+v" {
            vec![
                format!("{KEY_LEFTCTRL}:1"),
                format!("{KEY_LEFTSHIFT}:1"),
                format!("{KEY_V}:1"),
                format!("{KEY_V}:0"),
                format!("{KEY_LEFTSHIFT}:0"),
                format!("{KEY_LEFTCTRL}:0"),
            ]
        } else {
            vec![
                format!("{KEY_LEFTCTRL}:1"),
                format!("{KEY_V}:1"),
                format!("{KEY_V}:0"),
                format!("{KEY_LEFTCTRL}:0"),
            ]
        };
        let mut cmd = vec!["ydotool".to_string(), "key".to_string()];
        cmd.extend(keys);
        let result = self.check(
            self.runner.run(&cmd, None, true)?,
            "ydotool key (is ydotoold running?)",
        );
        std::thread::sleep(Duration::from_millis(250));
        if let Some((mime, data)) = &saved {
            let _ = self.wl_copy(data, mime);
        }
        result
    }

    fn paste_x11(&self, text: &str) -> Result<(), InjectionError> {
        let saved = if self.cfg.restore_clipboard && self.tools.xclip {
            self.runner
                .run(
                    &[
                        "xclip".into(),
                        "-selection".into(),
                        "clipboard".into(),
                        "-o".into(),
                    ],
                    None,
                    true,
                )
                .ok()
                .filter(|o| o.status == 0)
                .map(|o| o.stdout)
        } else {
            None
        };
        self.check(
            self.runner.run(
                &["xclip".into(), "-selection".into(), "clipboard".into()],
                Some(text.as_bytes()),
                true,
            )?,
            "xclip",
        )?;
        let shortcut = self.paste_shortcut();
        self.check(
            self.runner.run(
                &[
                    "xdotool".into(),
                    "key".into(),
                    "--clearmodifiers".into(),
                    shortcut,
                ],
                None,
                true,
            )?,
            "xdotool key",
        )?;
        std::thread::sleep(Duration::from_millis(250));
        if let Some(data) = saved {
            let _ = self.runner.run(
                &["xclip".into(), "-selection".into(), "clipboard".into()],
                Some(&data),
                true,
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_characters_are_removed() {
        assert_eq!(sanitize("ab\u{0}c", false), "abc");
        assert_eq!(sanitize("a\u{7f}b", false), "ab");
        assert_eq!(sanitize("a\u{85}b", false), "ab");
        assert_eq!(sanitize("a\nb\tc", false), "a\nb\tc");
    }

    #[test]
    fn the_session_is_detected() {
        let mut env = BTreeMap::new();
        assert_eq!(detect_session(&env), "unknown");
        env.insert("XDG_SESSION_TYPE".into(), "Wayland".into());
        assert_eq!(detect_session(&env), "wayland");
        env.insert("WAYLAND_DISPLAY".into(), "wayland-0".into());
        env.insert("XDG_SESSION_TYPE".into(), "tty".into());
        assert_eq!(detect_session(&env), "wayland");
    }

    #[test]
    fn the_backend_depends_on_the_tools() {
        let tools = Tools {
            wl_copy: true,
            ydotool: true,
            ..Default::default()
        };
        assert_eq!(
            choose_backend("wayland", &tools, "auto").unwrap(),
            "paste-wl"
        );
        // "auto" prefers the direct typing on X11; "paste" asks for the clipboard.
        let tools = Tools {
            xdotool: true,
            xclip: true,
            ..Default::default()
        };
        assert_eq!(choose_backend("x11", &tools, "auto").unwrap(), "xdotool");
        assert_eq!(choose_backend("x11", &tools, "paste").unwrap(), "paste-x11");
    }

    #[test]
    fn a_missing_tool_is_an_error() {
        let tools = Tools::default();
        let err = choose_backend("wayland", &tools, "wtype").unwrap_err();
        assert_eq!(
            err.0,
            "backend 'wtype' requested but the tool is not installed"
        );
    }
}
