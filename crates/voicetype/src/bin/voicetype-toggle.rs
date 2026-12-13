//! The `voicetype-toggle` command: the shortcut that toggles the daemon.

fn main() {
    std::process::exit(voicetype::cli::main(&["toggle".to_string()]));
}
