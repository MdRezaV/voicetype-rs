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
    Profile {
        name: Option<String>,
        help: bool,
    },
    Doctor {
        help: bool,
    },
    NetTest {
        url: Option<String>,
        proxy: Option<String>,
        help: bool,
    },
    Config {
        action: String,
        repair: bool,
        help: bool,
    },
    Models {
        action: String,
        name: Option<String>,
        sha256: Option<String>,
        help: bool,
    },
    /// Sign in with ChatGPT or gapGPT.
    Login {
        /// Sign in with gapGPT instead of ChatGPT.
        gapgpt: bool,
        /// A cURL copied from the browser, used instead of the sign-in of
        /// VoiceType.
        curl: Option<String>,
        /// A HAR archive of the browser (gapGPT).
        har: Option<String>,
        /// The help of the ways in.
        help: bool,
    },
    /// Sign out of ChatGPT or gapGPT.
    Logout {
        /// Sign out of gapGPT instead of ChatGPT.
        gapgpt: bool,
    },
    /// Run the OpenAI-compatible HTTP transcription service.
    Serve {
        host: String,
        port: u16,
        help: bool,
    },
    /// Transcribe an audio file — the bridge for the other programs.
    Transcribe {
        input: String,
        output: String,
        language: Option<String>,
        provider: Option<String>,
        model: Option<String>,
        help: bool,
    },
    Translate(String),
    Version,
    Help,
    /// The help of one command.
    CommandHelp(String),
}

/// The usage text of the original.
pub const USAGE: &str = "usage: voicetype [-h] [--version] {run,toggle,start,stop,cancel,status,reload,quit,profile,doctor,net-test,config,models,translate,login,logout,serve,transcribe} ...";

/// The help text of the original.
pub const HELP: &str = "Voice-to-text overlay daemon (Persian-first)";

/// What every command of VoiceType does.
pub const COMMAND_HELP: &str = "\
the daemon:
  run               the daemon itself
  toggle            start and stop the recording
  start, stop       one side of it
  cancel            throw the recording away
  status            what the daemon is doing
  reload            read the configuration again
  quit              stop the daemon
  profile <name>    the settings of a profile

the tools:
  doctor            what the machine is missing
  net-test          whether the network is any good
  config <action>   path | init | check
  models <action>   list | install
  translate <text>  translate a text

the sign-ins:
  login             sign in — `voicetype login --help` says how
  logout            forget a session of VoiceType (--gapgpt for gapGPT)

the bridge for the other programs:
  serve             run the OpenAI-compatible HTTP transcription service
  transcribe --input <file> --output <file> [--language <code>] [--provider <name>]
";

/// The help of the ways in.
pub const LOGIN_HELP: &str = "\
Two ways to sign in with ChatGPT, and three ways to sign in with gapGPT.
All of them are your own sign-in: no API key, no account of our own.

ChatGPT:
  voicetype login                VoiceType opens the page of the sign-in in the
                                 browser, you sign in there, and the session
                                 comes back to VoiceType, which keeps it and
                                 renews it by itself.

  voicetype login --curl <file>  A request of chatgpt.com copied as a cURL out
                                 of the developer tools of the browser: it
                                 carries the token, the account and the
                                 cookies of the browser.

gapGPT:
  voicetype login --gapgpt       VoiceType asks for the gapGPT username and
                                 password, signs in and keeps the session.

  voicetype login --gapgpt --curl <file>
                                 A request of gapgpt.ir copied as a cURL out of
                                 the developer tools of the browser: it carries
                                 the accessToken and __Host-gap_dk cookies.

  voicetype login --gapgpt --har <file>
                                 The same session from a HAR archive exported
                                 by the browser.

  voicetype logout               Forget the ChatGPT session of VoiceType.
  voicetype logout --gapgpt      Forget the gapGPT session of VoiceType.
";

/// The help of the checklist of the machine.
pub const DOCTOR_HELP: &str = "\
What the machine is missing: the microphone, the tools, the sign-in.

  voicetype doctor
";

/// The help of the test of the network.
pub const NET_TEST_HELP: &str = "\
Whether the network is any good.

  voicetype net-test [--url <address>] [--proxy <proxy>]
";

/// The help of the configuration.
pub const CONFIG_HELP: &str = "\
The configuration file.

  voicetype config path              where the file is
  voicetype config init              write a file with the defaults
  voicetype config init --repair     write the keys that are missing
  voicetype config check             whether the file is good
";

/// The help of the models.
pub const MODELS_HELP: &str = "\
The models of the offline speech-to-text.

  voicetype models list
  voicetype models install <name> [--sha256 <hash>]
";

/// The help of the HTTP transcription service.
pub const SERVE_HELP: &str = "\
Run the OpenAI-compatible HTTP speech-to-text service.

  voicetype serve [--host <address>] [--port <port>]

Endpoints:
  GET  /health
  GET  /v1/models
  POST /v1/audio/transcriptions

The API key is read from VOICETYPE_HTTP_API_KEY when it is set.
";

/// The help of the transcription of a file.
pub const TRANSCRIBE_HELP: &str = "\
Transcribe an audio file — the bridge for the other programs.

  voicetype transcribe --input <file> --output <file>
                       [--language <code>] [--provider <name>] [--model <name>]
";

/// The help of the profiles.
pub const PROFILE_HELP: &str = "\
The settings of a profile.

  voicetype profile <name>    the settings of the profile
";

/// The help of one command.
pub fn help_of(name: &str) -> &'static str {
    match name {
        "run" => "The daemon itself: the microphone, the card, the injection.\n\n  voicetype run\n",
        "toggle" => "Start and stop the recording.\n\n  voicetype toggle\n",
        "start" => "Start the recording.\n\n  voicetype start\n",
        "stop" => "Stop the recording and transcribe it.\n\n  voicetype stop\n",
        "cancel" => "Throw the recording away.\n\n  voicetype cancel\n",
        "status" => "What the daemon is doing.\n\n  voicetype status\n",
        "reload" => "Read the configuration again.\n\n  voicetype reload\n",
        "quit" => "Stop the daemon.\n\n  voicetype quit\n",
        "logout" => "Forget the session of ChatGPT or gapGPT.\n\n  voicetype logout [--gapgpt]\n",
        "translate" => "Translate a text.\n\n  voicetype translate <text>\n",
        "doctor" => DOCTOR_HELP,
        "net-test" => NET_TEST_HELP,
        "config" => CONFIG_HELP,
        "models" => MODELS_HELP,
        "serve" => SERVE_HELP,
        "transcribe" => TRANSCRIBE_HELP,
        "profile" => PROFILE_HELP,
        "login" => LOGIN_HELP,
        _ => "",
    }
}

/// A command that takes nothing: a help flag gives the help of the command.
fn simple(name: &str, args: &[String]) -> Command {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        return Command::CommandHelp(name.to_string());
    }
    match name {
        "run" => Command::Run,
        other => Command::Client(other.to_string()),
    }
}

/// Parse the arguments of the command line.
pub fn parse_args(argv: &[String]) -> Result<Command, String> {
    let mut args = argv.iter();
    let Some(first) = args.next() else {
        return Err(USAGE.to_string());
    };
    let rest: Vec<String> = args.cloned().collect();
    let mut args = rest.iter();
    match first.as_str() {
        "--version" => Ok(Command::Version),
        "-h" | "--help" => Ok(Command::Help),
        "run" => Ok(simple("run", &rest)),
        "toggle" => Ok(simple("toggle", &rest)),
        "start" => Ok(simple("start", &rest)),
        "stop" => Ok(simple("stop", &rest)),
        "cancel" => Ok(simple("cancel", &rest)),
        "status" => Ok(simple("status", &rest)),
        "reload" => Ok(simple("reload", &rest)),
        "quit" => Ok(simple("quit", &rest)),
        "profile" => {
            let mut name = None;
            let mut help = false;
            let rest: Vec<&String> = args.collect();
            let mut index = 0;
            while index < rest.len() {
                match rest[index].as_str() {
                    "-h" | "--help" => help = true,
                    other => {
                        if name.is_some() {
                            return Err(format!("unrecognized arguments: {other}"));
                        }
                        name = Some(other.to_string());
                    }
                }
                index += 1;
            }
            Ok(Command::Profile { name, help })
        }
        "doctor" => {
            let mut help = false;
            let rest: Vec<&String> = args.collect();
            for arg in rest {
                match arg.as_str() {
                    "-h" | "--help" => help = true,
                    other => return Err(format!("unrecognized arguments: {other}")),
                }
            }
            Ok(Command::Doctor { help })
        }
        "login" => {
            let mut gapgpt = false;
            let mut curl = None;
            let mut har = None;
            let mut help = false;
            let rest: Vec<&String> = args.collect();
            let mut index = 0;
            while index < rest.len() {
                match rest[index].as_str() {
                    "--gapgpt" => gapgpt = true,
                    "--curl" => {
                        index += 1;
                        curl = rest.get(index).map(|s| s.to_string());
                    }
                    "--har" => {
                        index += 1;
                        har = rest.get(index).map(|s| s.to_string());
                    }
                    "-h" | "--help" => help = true,
                    other => return Err(format!("unrecognized arguments: {other}")),
                }
                index += 1;
            }
            Ok(Command::Login {
                gapgpt,
                curl,
                har,
                help,
            })
        }
        "logout" => {
            let mut gapgpt = false;
            let mut help = false;
            let rest: Vec<&String> = args.collect();
            for arg in rest {
                match arg.as_str() {
                    "--gapgpt" => gapgpt = true,
                    "-h" | "--help" => help = true,
                    other => return Err(format!("unrecognized arguments: {other}")),
                }
            }
            if help {
                Ok(Command::CommandHelp("logout".to_string()))
            } else {
                Ok(Command::Logout { gapgpt })
            }
        }
        "net-test" => {
            let mut url = None;
            let mut proxy = None;
            let mut help = false;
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
                    "-h" | "--help" => help = true,
                    other => return Err(format!("unrecognized arguments: {other}")),
                }
                index += 1;
            }
            Ok(Command::NetTest { url, proxy, help })
        }
        "config" => {
            let mut help = false;
            #[allow(unused_mut)]
            let first = args.next().cloned();
            if matches!(first.as_deref(), Some("-h") | Some("--help")) {
                help = true;
            }
            let action = if help {
                "help".to_string()
            } else {
                first.ok_or_else(|| {
                    "the following arguments are required: action".to_string()
                })?
            };
            if !help && !["init", "path", "check"].contains(&action.as_str()) {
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
                    "-h" | "--help" => help = true,
                    other => return Err(format!("unrecognized arguments: {other}")),
                }
                index += 1;
            }
            Ok(Command::Config { action, repair, help })
        }
        "models" => {
            let mut help = false;
            let first = args.next().cloned();
            if matches!(first.as_deref(), Some("-h") | Some("--help")) {
                help = true;
            }
            let action = if help {
                "help".to_string()
            } else {
                first.ok_or_else(|| {
                    "the following arguments are required: action".to_string()
                })?
            };
            if !help && !["list", "install"].contains(&action.as_str()) {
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
                    "-h" | "--help" => help = true,
                    other if name.is_none() && !other.starts_with("--") => {
                        name = Some(other.to_string());
                    }
                    other => return Err(format!("unrecognized arguments: {other}")),
                }
                index += 1;
            }
            Ok(Command::Models { action, name, sha256, help })
        }
        "serve" => {
            let mut host = crate::server::DEFAULT_HOST.to_string();
            let mut port = crate::server::DEFAULT_PORT;
            let mut help = false;
            let rest: Vec<&String> = args.collect();
            let mut index = 0;
            while index < rest.len() {
                match rest[index].as_str() {
                    "--host" => {
                        index += 1;
                        let Some(value) = rest.get(index) else {
                            return Err("--host needs an address".to_string());
                        };
                        host = value.to_string();
                    }
                    "--port" => {
                        index += 1;
                        let Some(value) = rest.get(index) else {
                            return Err("--port needs a port".to_string());
                        };
                        port = value
                            .parse::<u16>()
                            .map_err(|_| format!("invalid port: {value}"))?;
                    }
                    "-h" | "--help" => help = true,
                    other => return Err(format!("unrecognized arguments: {other}")),
                }
                index += 1;
            }
            Ok(Command::Serve { host, port, help })
        }
        "transcribe" => {
            let mut input = None;
            let mut output = None;
            let mut language = None;
            let mut provider = None;
            let mut model = None;
            let mut help = false;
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
                    "-h" | "--help" => help = true,
                    other => return Err(format!("unrecognized arguments: {other}")),
                }
                index += 1;
            }
            if help {
                return Ok(Command::Transcribe {
                    input: String::new(),
                    output: String::new(),
                    language: None,
                    provider: None,
                    model: None,
                    help: true,
                });
            }
            let input =
                input.ok_or_else(|| "the following arguments are required: --input".to_string())?;
            let output =
                output.ok_or_else(|| "the following arguments are required: --output".to_string())?;
            Ok(Command::Transcribe {
                input,
                output,
                language,
                provider,
                model,
                help,
            })
        }
        "translate" => {
            let rest: Vec<&String> = args.collect();
            if rest.iter().any(|a| a.as_str() == "-h" || a.as_str() == "--help") {
                return Ok(Command::CommandHelp("translate".into()));
            }
            let text = rest
                .first()
                .map(|s| (*s).clone())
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
            println!("{USAGE}\n\n{HELP}\n\n{COMMAND_HELP}");
            0
        }
        Command::CommandHelp(name) => {
            println!("{}", help_of(&name));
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
        Command::Profile { name, help } => {
            if help {
                println!("{PROFILE_HELP}");
                return 0;
            }
            let cmd = match name {
                Some(name) => format!("profile {name}"),
                None => "profile".to_string(),
            };
            client(&cmd)
        }
        Command::Login {
            gapgpt,
            curl,
            har,
            help,
        } => {
            if help {
                println!("{LOGIN_HELP}");
                return 0;
            }
            if har.is_some() && !gapgpt {
                eprintln!("voicetype: --har is only for --gapgpt");
                return 2;
            }
            if gapgpt {
                login_gapgpt(curl.as_deref(), har.as_deref())
            } else {
                login(curl.as_deref())
            }
        }
        Command::Logout { gapgpt } => {
            if gapgpt {
                logout_gapgpt()
            } else {
                logout()
            }
        }
        Command::Doctor { help } => {
            if help {
                println!("{DOCTOR_HELP}");
                return 0;
            }
            let (text, code) = crate::doctor::report(&crate::doctor::run_checks());
            println!("{text}");
            code
        }
        Command::NetTest { url, proxy, help } => {
            if help {
                println!("{NET_TEST_HELP}");
                return 0;
            }
            net_test(url, proxy)
        }
        Command::Config {
            action,
            repair,
            help,
        } => {
            if help {
                println!("{CONFIG_HELP}");
                return 0;
            }
            config_command(&action, repair)
        }
        Command::Models {
            action,
            name,
            sha256,
            help,
        } => {
            if help {
                println!("{MODELS_HELP}");
                return 0;
            }
            models_command(&action, name, sha256)
        }
        Command::Translate(text) => translate_command(&text),
        Command::Serve { host, port, help } => {
            if help {
                println!("{SERVE_HELP}");
                return 0;
            }
            crate::server::serve(&host, port)
        }
        Command::Transcribe {
            input,
            output,
            language,
            provider,
            model,
            help,
        } => transcribe_command_help(
            &input,
            &output,
            language.as_deref(),
            provider.as_deref(),
            model.as_deref(),
            help,
        ),
    }
}

/// Transcribe an audio file and write the transcript out.
///
/// This is the door for the other programs: the whole engine of VoiceType —
/// the provider, the Persian post-processing — without the daemon, the
/// overlay and the recorder.
fn transcribe_command_help(
    input: &str,
    output: &str,
    language: Option<&str>,
    provider: Option<&str>,
    model: Option<&str>,
    help: bool,
) -> i32 {
    if help {
        println!("{TRANSCRIBE_HELP}");
        return 0;
    }
    transcribe_command(input, output, language, provider, model)
}

/// `voicetype transcribe` — transcribe an audio file.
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
pub(crate) fn decode_audio(path: &std::path::Path) -> Result<Vec<u8>, String> {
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
    0
}

/// `voicetype login --gapgpt` — sign in with gapGPT.
///
/// Without a file it asks for the username and the password; with `--curl`
/// or `--har` it takes the session of the browser instead.
fn login_gapgpt(curl: Option<&str>, har: Option<&str>) -> i32 {
    use crate::stt::gapgpt_session;
    if curl.is_some() && har.is_some() {
        eprintln!("voicetype: give either --curl or --har, not both");
        return 2;
    }
    let credentials = if let Some(path) = curl {
        let data = match std::fs::read_to_string(path) {
            Ok(data) => data,
            Err(e) => {
                eprintln!("voicetype: the file could not be read: {e}");
                return 2;
            }
        };
        match gapgpt_session::decode_curl(&data) {
            Ok(credentials) => credentials,
            Err(e) => {
                eprintln!("voicetype: {e}");
                return 2;
            }
        }
    } else if let Some(path) = har {
        let data = match std::fs::read_to_string(path) {
            Ok(data) => data,
            Err(e) => {
                eprintln!("voicetype: the file could not be read: {e}");
                return 2;
            }
        };
        match gapgpt_session::decode_har(&data) {
            Ok(credentials) => credentials,
            Err(e) => {
                eprintln!("voicetype: {e}");
                return 2;
            }
        }
    } else {
        let username = read_prompt("gapGPT username: ");
        if username.is_empty() {
            eprintln!("voicetype: the username is required");
            return 2;
        }
        let password = read_password("gapGPT password: ");
        if password.is_empty() {
            eprintln!("voicetype: the password is required");
            return 2;
        }
        match gapgpt_session::login_password(&username, &password) {
            Ok(credentials) => credentials,
            Err(e) => {
                eprintln!("voicetype: {e}");
                return 2;
            }
        }
    };
    if let Err(e) = gapgpt_session::save_session(&credentials) {
        eprintln!("voicetype: {e}");
        return 2;
    }
    if credentials.account.is_empty() {
        println!(
            "signed in with gapGPT — the session is in {}",
            gapgpt_session::session_file().display()
        );
    } else {
        println!(
            "signed in with gapGPT — the account {} is ready",
            short_account(&credentials.account)
        );
    }
    0
}

/// `voicetype logout --gapgpt` — remove the session of gapGPT.
fn logout_gapgpt() -> i32 {
    if crate::stt::gapgpt_session::clear_session() {
        println!("signed out of gapGPT");
    } else {
        println!("there was no gapGPT session of VoiceType");
    }
    0
}

/// Print a prompt and read one line from the terminal.
fn read_prompt(prompt: &str) -> String {
    use std::io::Write as _;
    print!("{prompt}");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
    line.trim().to_string()
}

/// Read a password from the terminal without echoing it.
fn read_password(prompt: &str) -> String {
    use std::io::Write as _;
    print!("{prompt}");
    let _ = std::io::stdout().flush();
    let fd = libc::STDIN_FILENO;
    let mut old: libc::termios = unsafe { std::mem::zeroed() };
    let mut changed = false;
    if unsafe { libc::isatty(fd) } == 1 && unsafe { libc::tcgetattr(fd, &mut old) } == 0 {
        let mut quiet = old;
        quiet.c_lflag &= !libc::ECHO;
        if unsafe { libc::tcsetattr(fd, libc::TCSAFLUSH, &quiet) } == 0 {
            changed = true;
        }
    }
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
    if changed {
        unsafe {
            libc::tcsetattr(fd, libc::TCSAFLUSH, &old);
        }
    }
    println!();
    line.trim_end_matches(['\n', '\r']).to_string()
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
