//! The command line of VoiceType.

use voicetype::cli::{parse_args, Command};

fn args(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

/// The commands that do something when they are asked for the help.
#[test]
fn a_help_flag_gives_the_help_and_nothing_else() {
    // The commands that do something must not do it when they are asked for
    // the help.
    for command in [
        "run", "toggle", "start", "stop", "cancel", "status", "reload", "quit", "logout",
    ] {
        let parsed = parse_args(&args(&[command, "--help"])).expect("the help");
        assert!(
            matches!(parsed, Command::CommandHelp(name) if name == command),
            "{command} --help did something else"
        );
    }
}

/// The commands that carry the help themselves.
#[test]
fn the_ways_in_have_their_own_help() {
    assert!(matches!(
        parse_args(&args(&["login", "--help"])).expect("the help"),
        Command::Login { help: true, .. }
    ));
    assert!(matches!(
        parse_args(&args(&["doctor", "--help"])).expect("the help"),
        Command::Doctor { help: true }
    ));
    assert!(matches!(
        parse_args(&args(&["net-test", "--help"])).expect("the help"),
        Command::NetTest { help: true, .. }
    ));
    assert!(matches!(
        parse_args(&args(&["config", "--help"])).expect("the help"),
        Command::Config { help: true, .. }
    ));
    assert!(matches!(
        parse_args(&args(&["models", "--help"])).expect("the help"),
        Command::Models { help: true, .. }
    ));
    assert!(matches!(
        parse_args(&args(&["serve", "--help"])).expect("the help"),
        Command::Serve { help: true, .. }
    ));
    assert!(matches!(
        parse_args(&args(&["transcribe", "--help"])).expect("the help"),
        Command::Transcribe { help: true, .. }
    ));
    assert!(matches!(
        parse_args(&args(&["profile", "--help"])).expect("the help"),
        Command::Profile { help: true, .. }
    ));
}

#[test]
fn the_help_of_every_command_says_something() {
    for command in [
        "run",
        "toggle",
        "start",
        "stop",
        "cancel",
        "status",
        "reload",
        "quit",
        "logout",
        "translate",
        "doctor",
        "net-test",
        "config",
        "models",
        "serve",
        "transcribe",
        "profile",
        "login",
    ] {
        assert!(
            !voicetype::cli::help_of(command).is_empty(),
            "{command} has no help"
        );
    }
}

#[test]
fn the_commands_still_work_without_a_help() {
    assert!(matches!(
        parse_args(&args(&["toggle"])).expect("the command"),
        Command::Client(cmd) if cmd == "toggle"
    ));
    assert!(matches!(
        parse_args(&args(&["login", "--curl", "/tmp/curl"])).expect("the command"),
        Command::Login { gapgpt: false, curl, help, .. }
            if curl.as_deref() == Some("/tmp/curl") && !help
    ));
    assert!(matches!(
        parse_args(&args(&["login", "--gapgpt"])).expect("the command"),
        Command::Login {
            gapgpt: true,
            help: false,
            ..
        }
    ));
    assert!(matches!(
        parse_args(&args(&["login", "--gapgpt", "--har", "/tmp/x.har"])).expect("the command"),
        Command::Login { gapgpt: true, har, help: false, .. }
            if har.as_deref() == Some("/tmp/x.har")
    ));
    assert!(matches!(
        parse_args(&args(&["logout"])).expect("the command"),
        Command::Logout { gapgpt: false }
    ));
    assert!(matches!(
        parse_args(&args(&["logout", "--gapgpt"])).expect("the command"),
        Command::Logout { gapgpt: true }
    ));
    assert!(matches!(
        parse_args(&args(&["serve", "--host", "0.0.0.0", "--port", "8080"]))
            .expect("the command"),
        Command::Serve { host, port: 8080, help: false } if host == "0.0.0.0"
    ));
}
