//! `voicetype doctor`: the environment checklist.

use std::collections::BTreeMap;
use std::path::Path;

use crate::config;
use crate::injector::{self, Tools};
use crate::network;

/// One check of the checklist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub ok: bool,
    pub detail: String,
    /// `false` → shown as a warning, not a failure.
    pub required: bool,
}

impl Check {
    pub fn new(name: &str, ok: bool, detail: &str) -> Check {
        Check {
            name: name.to_string(),
            ok,
            detail: detail.to_string(),
            required: true,
        }
    }

    pub fn optional(name: &str, ok: bool, detail: &str) -> Check {
        Check {
            name: name.to_string(),
            ok,
            detail: detail.to_string(),
            required: false,
        }
    }

    /// The line of the checklist.
    pub fn line(&self) -> String {
        let mark = if self.ok {
            "✓"
        } else if self.required {
            "✗"
        } else {
            "!"
        };
        if self.detail.is_empty() {
            format!("[{mark}] {}", self.name)
        } else {
            format!("[{mark}] {} — {}", self.name, self.detail)
        }
    }
}

/// The groups of the current user.
pub fn user_groups() -> Vec<String> {
    let mut groups = Vec::new();
    let uid = unsafe { libc::getuid() };
    let gid = unsafe { libc::getgid() };
    let count = unsafe { libc::getgroups(0, std::ptr::null_mut()) };
    if count <= 0 {
        return groups;
    }
    let mut buffer = vec![0u32; count as usize];
    let written = unsafe { libc::getgroups(count, buffer.as_mut_ptr()) };
    if written < 0 {
        return groups;
    }
    for id in &buffer[..written as usize] {
        if let Ok(name) = group_name(*id) {
            groups.push(name);
        }
    }
    let _ = (uid, gid);
    groups
}

/// The name of a group id, read from `/etc/group`.
fn group_name(gid: u32) -> Result<String, String> {
    let Ok(content) = std::fs::read_to_string("/etc/group") else {
        return Err(format!("no group {gid}"));
    };
    for line in content.lines() {
        let mut parts = line.split(':');
        let _name = parts.next();
        let _password = parts.next();
        let Some(id) = parts.next() else { continue };
        if id.parse::<u32>() == Ok(gid) {
            return Ok(_name.unwrap_or_default().to_string());
        }
    }
    Err(format!("no group {gid}"))
}

/// The checks of the checklist.
pub fn run_checks() -> Vec<Check> {
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let mut out: Vec<Check> = Vec::new();
    out.push(Check::new("VoiceType (Rust)", true, crate::VERSION));

    let session = injector::detect_session(&env);
    out.push(Check::new(
        "graphical session",
        session == "wayland" || session == "x11",
        session,
    ));

    let cfg = match config::load_config(None, None) {
        Ok(cfg) => {
            out.push(Check::new(
                "config valid",
                true,
                &config::default_config_path().display().to_string(),
            ));
            Some(cfg)
        }
        Err(e) => {
            out.push(Check::new("config valid", false, &e.0));
            None
        }
    };

    let tools = Tools::detect();
    match injector::choose_backend(
        session,
        &tools,
        cfg.as_ref()
            .map(|c| c.injector.backend.as_str())
            .unwrap_or("auto"),
    ) {
        Ok(backend) => out.push(Check::new("text injection backend", true, backend)),
        Err(e) => out.push(Check::new("text injection backend", false, &e.0)),
    }
    if session == "wayland" {
        out.push(Check::optional(
            "wl-clipboard (wl-copy)",
            tools.wl_copy,
            if tools.wl_copy {
                ""
            } else {
                "pacman -S wl-clipboard"
            },
        ));
        out.push(Check::optional(
            "ydotool",
            tools.ydotool,
            if tools.ydotool {
                ""
            } else {
                "pacman -S ydotool"
            },
        ));
        if tools.ydotool {
            let socket = env.get("YDOTOOL_SOCKET").cloned().unwrap_or_else(|| {
                format!(
                    "{}/.ydotool_socket",
                    env.get("XDG_RUNTIME_DIR")
                        .cloned()
                        .unwrap_or_else(|| "/run/user/1000".to_string())
                )
            });
            let ok = Path::new(&socket).exists() || Path::new("/tmp/.ydotool_socket").exists();
            out.push(Check::optional(
                "ydotoold running",
                ok,
                if ok {
                    &socket
                } else {
                    "systemctl --user enable --now ydotool"
                },
            ));
        }
        let uinput_ok = Path::new("/dev/uinput").exists()
            && unsafe { libc::access(c"/dev/uinput".as_ptr(), libc::W_OK) } == 0;
        out.push(Check::optional(
            "/dev/uinput writable",
            uinput_ok,
            if uinput_ok {
                ""
            } else {
                "needed by ydotool (add udev rule / group 'input')"
            },
        ));
    }
    let groups = user_groups();
    out.push(Check::optional(
        "user in group 'input'",
        groups.iter().any(|g| g == "input"),
        "needed only for hold-mode hotkey and ydotool",
    ));
    out.push(Check::optional(
        "user in group 'audio'",
        groups.iter().any(|g| g == "audio"),
        "",
    ));

    // audio
    let pipewire = crate::audio::pipewire_available(&env);
    let backend = cfg
        .as_ref()
        .map(|c| c.audio.backend.clone())
        .unwrap_or_else(|| "auto".into());
    if pipewire {
        if backend == "portaudio" {
            out.push(Check::optional(
                "capture backend",
                false,
                "portaudio grabs the raw ALSA device and takes the microphone away from PipeWire — set [audio] backend = \"pipewire\"",
            ));
        } else {
            out.push(Check::new(
                "capture backend",
                true,
                "pipewire (pw-cat) — the desktop keeps its microphone",
            ));
        }
        out.push(Check::new(
            "pw-cat installed",
            injector::which("pw-cat").is_some(),
            if injector::which("pw-cat").is_some() {
                ""
            } else {
                "pacman -S pipewire-audio"
            },
        ));
    } else {
        out.push(Check::new("capture backend", true, "alsa (direct)"));
    }

    // the sign-in the configured provider needs
    let provider = cfg
        .as_ref()
        .map(|c| c.stt.provider.as_str())
        .unwrap_or("chatgpt");
    let fallback = cfg
        .as_ref()
        .map(|c| c.stt.fallback_provider.as_str())
        .unwrap_or("");
    if provider == "chatgpt" || fallback == "chatgpt" {
        match crate::stt::session::load_session() {
            Ok(credentials) => out.push(Check::new(
                "ChatGPT sign-in",
                !credentials.expired(),
                if credentials.expired() {
                    "the session has expired — run `voicetype login`"
                } else {
                    "the account is signed in"
                },
            )),
            Err(_) => out.push(Check::new(
                "ChatGPT sign-in",
                false,
                "run `voicetype login` or `voicetype login --curl <file>`",
            )),
        }
    }
    if provider == "gapgpt" || fallback == "gapgpt" {
        match crate::stt::gapgpt_session::load_session() {
            Ok(credentials) => out.push(Check::new(
                "gapGPT sign-in",
                !credentials.expired(),
                if credentials.expired() {
                    "the session has expired — run `voicetype login --gapgpt`"
                } else {
                    "the account is signed in"
                },
            )),
            Err(_) => out.push(Check::new(
                "gapGPT sign-in",
                false,
                "run `voicetype login --gapgpt` (or `--curl` / `--har` with a browser session)",
            )),
        }
    }

    // offline engines
    out.push(Check::optional(
        "vosk model installed",
        !crate::models::installed(None).is_empty(),
        &crate::models::installed(None)
            .iter()
            .map(|(key, _)| key.clone())
            .collect::<Vec<String>>()
            .join(", "),
    ));
    out.push(Check::optional(
        "translation services",
        crate::translate::services_available(),
        "",
    ));

    // network / proxy
    match network::effective_proxy(cfg.as_ref().map(|c| c.network.proxy.as_str()).unwrap_or("")) {
        Ok(None) => {
            let has_env = ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"]
                .iter()
                .any(|key| env.get(*key).is_some_and(|v| !v.is_empty()));
            out.push(Check::optional(
                "proxy",
                true,
                if has_env {
                    "from environment variables"
                } else {
                    "none (direct)"
                },
            ));
        }
        Ok(Some(spec)) => out.push(Check::optional(
            "proxy",
            true,
            &format!("{} — test with: voicetype net-test", spec.redacted()),
        )),
        Err(e) => out.push(Check::new("proxy", false, &e.0)),
    }

    // daemon
    match crate::control::send_command("status", None, 3.0) {
        Ok(reply) => out.push(Check::optional("daemon running", true, &reply)),
        Err(e) => out.push(Check::optional("daemon running", false, &e)),
    }

    // the mouse: where the card goes
    match crate::pointer::PointerWatch::new() {
        Some(watch) => {
            let position = watch
                .position()
                .map(|(x, y)| format!("the mouse is at {x:.0},{y:.0}"))
                .unwrap_or_else(|| "the mouse has not moved yet".to_string());
            out.push(Check::optional("card follows the mouse", true, &position));
        }
        None => {
            // The name of the service belongs to the daemon: when it is taken,
            // the daemon is the one that watches the mouse.
            let daemon = crate::control::send_command("status", None, 3.0);
            match daemon {
                Ok(reply) => out.push(Check::optional(
                    "card follows the mouse",
                    true,
                    &format!("the daemon watches the mouse ({reply})"),
                )),
                Err(e) => out.push(Check::optional(
                    "card follows the mouse",
                    false,
                    &format!("the compositor does not say where the mouse is ({e})"),
                )),
            }
        }
    }
    out
}

/// The report of the checklist: the text and the exit code.
pub fn report(checks: &[Check]) -> (String, i32) {
    let text = checks
        .iter()
        .map(|c| c.line())
        .collect::<Vec<String>>()
        .join("\n");
    let failed = checks.iter().filter(|c| !c.ok && c.required).count();
    (text, if failed > 0 { 1 } else { 0 })
}
