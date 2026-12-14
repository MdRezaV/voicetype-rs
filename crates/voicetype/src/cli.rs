//! Command line entry points: `voicetype <cmd>` and `voicetype-toggle`.

use std::path::PathBuf;

use crate::config::{self, ConfigError, DEFAULT_FONT, DEFAULT_FONT_SIZE};
use crate::control::{self, COMMANDS};

/// The commands the client can send to the running daemon.
pub fn client_commands() -> Vec<&'static str> {
    COMMANDS
        .iter()
        .filter(|c| **c != "profile")
        .copied()
        .collect()
}

/// The parsed command line.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Run,
    Client(String),
    Profile(Option<String>),
    Doctor,
    NetTest {
        url: Option<String>,
        proxy: Option<String>,
    },
    Config {
        action: String,
        repair: bool,
    },
    Models {
        action: String,
        name: Option<String>,
        sha256: Option<String>,
    },
    /// Sign in with ChatGPT.
    Login {
        /// A cURL copied from the browser, used instead of the sign-in of
        /// VoiceType.
        curl: Option<String>,
    },
    /// Sign out of ChatGPT.
    Logout,
    /// The ways in that the Codex CLI offers.
    Codex {
        action: String,
    },
    /// Transcribe an audio file — the bridge for the other programs.
    Transcribe {
        input: String,
        output: String,
        language: Option<String>,
        provider: Option<String>,
        model: Option<String>,
    },
    Translate(String),
    Version,
    Help,
}

/// The usage text of the original.
pub const USAGE: &str = "usage: voicetype [-h] [--version] {run,toggle,start,stop,cancel,status,reload,quit,profile,doctor,net-test,config,models,translate,login,logout,codex,transcribe} ...";

/// The help text of the original.
pub const HELP: &str = "Voice-to-text overlay daemon (Persian-first)";

/// Parse the arguments of the command line.
pub fn parse_args(argv: &[String]) -> Result<Command, String> {
    let mut args = argv.iter();
    let Some(first) = args.next() else {
        return Err(USAGE.to_string());
    };
    match first.as_str() {
        "--version" => Ok(Command::Version),
        "-h" | "--help" => Ok(Command::Help),
        "run" => Ok(Command::Run),
        "toggle" => Ok(Command::Client("toggle".into())),
        "start" => Ok(Command::Client("start".into())),
        "stop" => Ok(Command::Client("stop".into())),
        "cancel" => Ok(Command::Client("cancel".into())),
        "status" => Ok(Command::Client("status".into())),
        "reload" => Ok(Command::Client("reload".into())),
        "quit" => Ok(Command::Client("quit".into())),
        "profile" => {
            let name = args.next().cloned();
            if let Some(extra) = args.next() {
                return Err(format!("unrecognized arguments: {extra}"));
            }
            Ok(Command::Profile(name))
        }
        "doctor" => Ok(Command::Doctor),
        "login" => {
            let mut curl = None;
            let rest: Vec<&String> = args.collect();
            let mut index = 0;
            while index < rest.len() {
                match rest[index].as_str() {
                    "--curl" => {
                        index += 1;
                        curl = rest.get(index).map(|s| s.to_string());
                    }
                    other => return Err(format!("unrecognized arguments: {other}")),
                }
                index += 1;
            }
            Ok(Command::Login { curl })
        }
        "logout" => Ok(Command::Logout),
        "codex" => {
            let action = args.next().cloned().unwrap_or_default();
            if let Some(extra) = args.next() {
                return Err(format!("unrecognized arguments: {extra}"));
            }
            Ok(Command::Codex { action })
        }
        "net-test" => {
            let mut url = None;
            let mut proxy = None;
            let rest: Vec<&String> = args.collect();
            let mut index = 0;
            while index < rest.len() {
                match rest[index].as_str() {
                    "--url" => {
                        index += 1;
                        url = rest.get(index).map(|s| s.to_string());
                    }
                    "--proxy" => {
                        index += 1;
                        proxy = rest.get(index).map(|s| s.to_string());
                    }
                    other => return Err(format!("unrecognized arguments: {other}")),
                }
                index += 1;
            }
            Ok(Command::NetTest { url, proxy })
        }
        "config" => {
            let action = args
                .next()
                .cloned()
                .ok_or_else(|| "the following arguments are required: action".to_string())?;
            if !["init", "path", "check"].contains(&action.as_str()) {
                return Err(format!(
                    "argument action: invalid choice: '{action}' (choose from 'init', 'path', 'check')"
                ));
            }
            let mut repair = false;
            let rest: Vec<&String> = args.collect();
            let mut index = 0;
            while index < rest.len() {
                match rest[index].as_str() {
                    "--repair" => repair = true,
                    other => return Err(format!("unrecognized arguments: {other}")),
                }
                index += 1;
            }
            Ok(Command::Config { action, repair })
        }
        "models" => {
            let action = args
                .next()
                .cloned()
                .ok_or_else(|| "the following arguments are required: action".to_string())?;
            if !["list", "install"].contains(&action.as_str()) {
                return Err(format!(
                    "argument action: invalid choice: '{action}' (choose from 'list', 'install')"
                ));
            }
            let mut name = None;
            let mut sha256 = None;
            let rest: Vec<&String> = args.collect();
            let mut index = 0;
            while index < rest.len() {
                match rest[index].as_str() {
                    "--sha256" => {
                        index += 1;
                        sha256 = rest.get(index).map(|s| s.to_string());
                    }
                    other if name.is_none() && !other.starts_with("--") => {
                        name = Some(other.to_string());
                    }
                    other => return Err(format!("unrecognized arguments: {other}")),
                }
                index += 1;
            }
            Ok(Command::Models { action, name, sha256 })
        }
        "transcribe" => {
            let mut input = None;
            let mut output = None;
            let mut language = None;
            let mut provider = None;
            let mut model = None;
            let rest: Vec<&String> = args.collect();
            let mut index = 0;
            while index < rest.len() {
                match rest[index].as_str() {
                    "--input" => {
                        index += 1;
                        input = rest.get(index).map(|s| s.to_string());
                    }
                    "--output" => {
                        index += 1;
                        output = rest.get(index).map(|s| s.to_string());
                    }
                    "--language" => {
                        index += 1;
                        language = rest.get(index).map(|s| s.to_string());
                    }
                    "--provider" => {
                        index += 1;
                        provider = rest.get(index).map(|s| s.to_string());
                    }
                    "--model" => {
                        index += 1;
                        model = rest.get(index).map(|s| s.to_string());
                    }
                    other => return Err(format!("unrecognized arguments: {other}")),
                }
                index += 1;
            }
            let input = input.ok_or_else(|| "the following arguments are required: --input".to_string())?;
            let output =
                output.ok_or_else(|| "the following arguments are required: --output".to_string())?;
            Ok(Command::Transcribe {
                input,
                output,
                language,
                provider,
                model,
            })
        }
        "translate" => {
            let text = args
                .next()
                .cloned()
                .ok_or_else(|| "the following arguments are required: text".to_string())?;
            Ok(Command::Translate(text))
        }
        other => Err(format!(
            "argument cmd: invalid choice: '{other}' (choose from 'run', 'toggle', 'start', 'stop', 'cancel', 'status', 'reload', 'quit', 'profile', 'doctor', 'net-test', 'config', 'models', 'translate')"
        )),
    }
}

/// Run the command line; returns the exit code.
pub fn main(argv: &[String]) -> i32 {
    let command = match parse_args(argv) {
        Ok(command) => command,
        Err(message) => {
            eprintln!("{message}");
            return 2;
        }
    };
    match command {
        Command::Version => {
            println!("voicetype {}", crate::VERSION);
            0
        }
        Command::Help => {
            println!("{USAGE}\n\n{HELP}");
            0
        }
        Command::Run => {
            use crate::daemon::Daemon;
            match Daemon::new(None) {
                Err(e) => {
                    eprintln!("{e}");
                    2
                }
                Ok(mut daemon) => daemon.run(),
            }
        }
        Command::Client(cmd) => client(&cmd),
        Command::Profile(name) => {
            let cmd = match name {
                Some(name) => format!("profile {name}"),
                None => "profile".to_string(),
            };
            client(&cmd)
        }
        Command::Login { curl } => login(curl.as_deref()),
        Command::Logout => logout(),
        Command::Codex { action } => codex_command(&action),
        Command::Doctor => {
            let (text, code) = crate::doctor::report(&crate::doctor::run_checks());
            println!("{text}");
            code
        }
        Command::NetTest { url, proxy } => net_test(url, proxy),
        Command::Config { action, repair } => config_command(&action, repair),
        Command::Models {
            action,
            name,
            sha256,
        } => models_command(&action, name, sha256),
        Command::Translate(text) => translate_command(&text),
        Command::Transcribe {
            input,
            output,
            language,
            provider,
            model,
        } => transcribe_command(
            &input,
            &output,
            language.as_deref(),
            provider.as_deref(),
            model.as_deref(),
        ),
    }
}

/// Transcribe an audio file and write the transcript out.
///
/// This is the door for the other programs: the whole engine of VoiceType —
/// the provider, the Persian post-processing — without the daemon, the
/// overlay and the recorder.
fn transcribe_command(
    input: &str,
    output: &str,
    language: Option<&str>,
    provider: Option<&str>,
    model: Option<&str>,
) -> i32 {
    let config = match config::load_config(None, None) {
        Ok(config) => config,
        Err(e) => {
            eprintln!("voicetype: {e}");
            return 2;
        }
    };

    // The proxy of the configuration is the proxy of the request.
    if let Err(e) = crate::network::configure(&config.network.proxy, &config.network.no_proxy) {
        eprintln!("voicetype: the proxy was ignored: {e}");
    }

    let pcm = match decode_audio(std::path::Path::new(input)) {
        Ok(pcm) => pcm,
        Err(e) => {
            eprintln!("voicetype: {e}");
            return 1;
        }
    };

    let mut options = crate::stt::registry::Options::from_config(&config.stt);
    if let Some(language) = language.filter(|l| !l.trim().is_empty()) {
        options.language = language.to_string();
    }
    if let Some(model) = model.filter(|m| !m.trim().is_empty()) {
        options.whisper_model = model.to_string();
    }
    let name = provider
        .filter(|p| !p.trim().is_empty())
        .unwrap_or(config.stt.provider.as_str())
        .to_string();

    let backend = match crate::stt::registry::create(&name, &options) {
        Ok(backend) => backend,
        Err(e) => {
            eprintln!("voicetype: the provider '{name}' is not available: {e}");
            return 1;
        }
    };

    let result = match backend.transcribe(&pcm, None) {
        Ok(result) => result,
        Err(e) => {
            eprintln!("voicetype: the transcription failed: {e}");
            return 1;
        }
    };

    // The Persian post-processing: ZWNJ, the English terms, the punctuation.
    let text = match crate::postprocess::Pipeline::new(config.postprocess.clone()) {
        Ok(pipeline) => pipeline
            .apply(&result.text)
            .unwrap_or_else(|_| result.text.clone()),
        Err(_) => result.text.clone(),
    };

    let path = std::path::Path::new(output);
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    if let Err(e) = std::fs::write(path, text.as_bytes()) {
        eprintln!("voicetype: the transcript could not be written: {e}");
        return 1;
    }
    if !text.trim().is_empty() {
        println!("{text}");
    }
    0
}

/// Decode an audio file into 16 kHz mono 16-bit PCM.
///
/// `ffmpeg` reads every container it knows; the voices of VoiceType are
/// always this one format.
fn decode_audio(path: &std::path::Path) -> Result<Vec<u8>, String> {
    let output = std::process::Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-i",
            &path.to_string_lossy(),
            "-ac",
            "1",
            "-ar",
            "16000",
            "-f",
            "s16le",
            "-acodec",
            "pcm_s16le",
            "-",
        ])
        .output()
        .map_err(|e| format!("ffmpeg could not be started: {e}"))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        let detail = detail.trim();
        return Err(if detail.is_empty() {
            format!("ffmpeg could not read the audio (exit {})", output.status)
        } else {
            format!(
                "ffmpeg could not read the audio: {}",
                &detail[..detail.len().min(500)]
            )
        });
    }
    if output.stdout.is_empty() {
        return Err("the audio file holds no samples".to_string());
    }
    Ok(output.stdout)
}

/// Send a command to the running daemon.
fn client(cmd: &str) -> i32 {
    match control::send_command(cmd, None, 3.0) {
        Err(e) => {
            eprintln!("voicetype: {e}");
            3
        }
        Ok(reply) => {
            println!("{reply}");
            if reply.starts_with("ok") {
                0
            } else {
                1
            }
        }
    }
}

/// `voicetype config <action>`.
fn config_command(action: &str, repair: bool) -> i32 {
    if action == "path" {
        println!("{}", config::default_config_path().display());
        return 0;
    }
    if action == "init" {
        if !repair {
            let (path, created) = config::ensure_default_config(None);
            println!(
                "{}: {}",
                if created { "created" } else { "already exists" },
                path.display()
            );
            return 0;
        }
        let result = config::repair_config(None);
        match result.status.as_str() {
            "repaired" => println!(
                "repaired: {} (the broken config was backed up as {})",
                result.path.display(),
                result
                    .backup
                    .as_ref()
                    .map(|b| b.display().to_string())
                    .unwrap_or_default()
            ),
            "created" => println!("created: {}", result.path.display()),
            _ => println!("already exists: {}", result.path.display()),
        }
        return 0;
    }
    match config::load_config(None, None) {
        Ok(cfg) => {
            if cfg.translate.enabled {
                if let Err(e) = crate::translate::check_translate_config(&cfg.translate) {
                    eprintln!("{e}");
                    return 2;
                }
            }
            println!("OK: {}", config::default_config_path().display());
            0
        }
        Err(e) => {
            eprintln!("{e}");
            2
        }
    }
}

/// `voicetype models <action>`.
fn models_command(action: &str, name: Option<String>, sha256: Option<String>) -> i32 {
    if action == "list" {
        let have = crate::models::installed(None);
        for info in crate::models::MODELS.iter() {
            let state = match have.iter().find(|(key, _)| key == info.key) {
                Some((_, path)) => format!("installed ({})", path.display()),
                None => "not installed".to_string(),
            };
            println!("{:<10} ~{} MB  {state}", info.key, info.size_mb);
        }
        return 0;
    }
    let Some(name) = name else {
        eprintln!("usage: voicetype models install <fa-small|fa>");
        return 2;
    };
    match crate::models::install(&name, None, None, sha256.as_deref(), None) {
        Err(e) => {
            eprintln!("voicetype: {e}");
            1
        }
        Ok(path) => {
            println!("installed: {}", path.display());
            println!(
                "set in config:  [stt.vosk] model_path = \"{}\"",
                path.display()
            );
            0
        }
    }
}

/// `voicetype login` — sign in with ChatGPT.
///
/// Three ways in, in the order of how easy they are:
///
/// The browser is opened at the page of the sign-in; the user signs in with
/// their ChatGPT account and the session comes back to VoiceType, which
/// keeps it and renews it by itself.
///
/// The second way in is for the people who prefer the session of their
/// browser: a request of `chatgpt.com` copied as a cURL carries the token,
/// the account and the cookies.
///
/// The third way in is the Codex CLI: `voicetype codex login`.
fn login(curl: Option<&str>) -> i32 {
    use crate::stt::session;

    if let Some(path) = curl {
        let data = match std::fs::read_to_string(path) {
            Ok(data) => data,
            Err(e) => {
                eprintln!("voicetype: the file could not be read: {e}");
                return 2;
            }
        };
        let credentials = match session::decode_curl(&data) {
            Ok(credentials) => credentials,
            Err(e) => {
                eprintln!("voicetype: {e}");
                return 2;
            }
        };
        if let Err(e) = session::save_session(&credentials) {
            eprintln!("voicetype: {e}");
            return 2;
        }
        println!(
            "signed in with ChatGPT — the session is in {}",
            session::session_file().display()
        );
        return 0;
    }

    match crate::stt::login::login(|url| {
        println!("the browser is opening the page of the sign-in: {url}");
        open_in_browser(url);
    }) {
        Ok(credentials) => {
            println!(
                "signed in with ChatGPT — the account {} is ready",
                short_account(&credentials.account_id)
            );
            0
        }
        Err(e) => {
            eprintln!("voicetype: {e}");
            2
        }
    }
}

/// `voicetype logout` — remove the session of ChatGPT.
fn logout() -> i32 {
    use crate::stt::session;
    let removed = session::clear_session();
    if removed {
        println!("signed out of ChatGPT");
    } else {
        println!("there was no ChatGPT session of VoiceType");
    }
    let codex = session::codex_auth_file();
    if codex.exists() {
        println!(
            "the session of the Codex CLI ({}) is left alone — `codex logout` removes it",
            codex.display()
        );
    }
    0
}

/// `voicetype codex <action>` — the ways in that the Codex CLI offers.
///
/// * `login` — the Codex CLI opens the page of the sign-in in the browser and
///   VoiceType takes a copy of the session it writes.
/// * `refresh` — the session of the Codex CLI is renewed and copied again.
///
/// The session of the CLI is never changed: `codex logout` removes it.
fn codex_command(action: &str) -> i32 {
    use crate::stt::codex;
    use crate::stt::session;

    match action {
        "login" => match codex::sign_in(|url| {
            println!("the browser is opening the page of the sign-in: {url}");
            open_in_browser(url);
        }) {
            Ok(credentials) => {
                println!(
                    "signed in with ChatGPT — the account {} is ready (the session is in {})",
                    short_account(&credentials.account_id),
                    session::session_file().display()
                );
                0
            }
            Err(e) => {
                eprintln!("voicetype: {e}");
                2
            }
        },
        "refresh" => match codex::refresh() {
            Ok(credentials) => {
                println!(
                    "the session was renewed — the account {} is ready",
                    short_account(&credentials.account_id)
                );
                0
            }
            Err(e) => {
                eprintln!("voicetype: {e}");
                2
            }
        },
        "" => {
            println!("usage: voicetype codex {{login,refresh}}");
            2
        }
        other => {
            eprintln!("voicetype: unknown action: {other}");
            println!("usage: voicetype codex {{login,refresh}}");
            2
        }
    }
}

/// The first part of an account id, the way a person reads it.
fn short_account(account: &str) -> String {
    account.chars().take(8).collect()
}

/// Open an address in the browser of the desktop.
fn open_in_browser(url: &str) {
    let _ = std::process::Command::new("xdg-open")
        .arg(url)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

/// `voicetype net-test`.
fn net_test(url: Option<String>, proxy: Option<String>) -> i32 {
    let cfg = match config::load_config(None, None) {
        Ok(cfg) => cfg,
        Err(e) => {
            eprintln!("voicetype: {e}");
            return 2;
        }
    };
    let proxy_value = proxy.clone().unwrap_or_else(|| cfg.network.proxy.clone());
    if let Err(e) = crate::network::configure(&proxy_value, &cfg.network.no_proxy) {
        eprintln!("voicetype: {e}");
        return 2;
    }
    let spec = match crate::network::effective_proxy(&proxy_value) {
        Ok(spec) => spec,
        Err(e) => {
            eprintln!("voicetype: {e}");
            return 2;
        }
    };
    println!(
        "proxy: {}",
        match &spec {
            Some(spec) => spec.redacted(),
            None => "none (environment variables apply)".to_string(),
        }
    );
    let url = url.unwrap_or_else(|| crate::network::CHECK_URL.to_string());
    let (ok, detail) = crate::network::check_connectivity(&url, 8.0);
    println!("{} {detail}", if ok { "OK  " } else { "FAIL" });
    if ok {
        0
    } else {
        1
    }
}

/// `voicetype translate <text>`.
fn translate_command(text: &str) -> i32 {
    let cfg = match config::load_config(None, None) {
        Ok(cfg) => cfg,
        Err(e) => {
            eprintln!("voicetype: {e}");
            return 2;
        }
    };
    if let Err(e) = crate::network::configure(&cfg.network.proxy, &cfg.network.no_proxy) {
        eprintln!("voicetype: {e}");
        return 2;
    }
    let mut translate_cfg = cfg.translate.clone();
    translate_cfg.enabled = true;
    let translator = match crate::translate::build_translator(
        &translate_cfg,
        &crate::network::proxy_url(&cfg.network.proxy).unwrap_or_default(),
        None,
    ) {
        Ok(Some(translator)) => translator,
        Ok(None) => {
            eprintln!("voicetype: the translation is switched off");
            return 2;
        }
        Err(e) => {
            eprintln!("voicetype: {e}");
            return 2;
        }
    };
    let pipeline = match crate::postprocess::Pipeline::new(cfg.postprocess.clone()) {
        Ok(pipeline) => pipeline,
        Err(e) => {
            eprintln!("voicetype: {e}");
            return 2;
        }
    };
    let chain = crate::translate::translate_stage(&pipeline, Some(&translator), &cfg.postprocess);
    let out = match chain(text) {
        Ok(out) => out,
        Err(e) => {
            eprintln!("voicetype: {e}");
            return 2;
        }
    };
    println!("{out}");
    0
}

/// The default configuration path of the command line.
pub fn config_path() -> PathBuf {
    config::default_config_path()
}

/// The default font of the overlay.
pub fn default_font() -> &'static str {
    DEFAULT_FONT
}

/// The default font size of the overlay.
pub fn default_font_size() -> f64 {
    DEFAULT_FONT_SIZE
}

/// The error of an invalid configuration.
pub fn config_error(error: ConfigError) -> i32 {
    eprintln!("{error}");
    2
}
