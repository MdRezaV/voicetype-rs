//! A probe of the Codex CLI: it starts the app-server, asks for the page of
//! the sign-in and prints the address.  It does not wait for the login and
//! it changes nothing.
//!
//! It is the way to see whether the Codex CLI is reachable and whether it
//! answers — the same handshake `voicetype login` does.
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

fn main() {
    let codex = voicetype::stt::codex::codex_executable().expect("the Codex CLI");
    println!("the Codex CLI: {}", codex.display());
    let mut child = Command::new(&codex)
        .args(["app-server", "--stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("the Codex CLI starts");
    let mut stdin = child.stdin.take().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let send = |stdin: &mut std::process::ChildStdin, msg: &str| {
        stdin.write_all(msg.as_bytes()).unwrap();
        stdin.flush().unwrap();
    };
    send(
        &mut stdin,
        "{\"id\":1,\"method\":\"initialize\",\"params\":{\"clientInfo\":{\"name\":\"voicetype\",\"version\":\"0.1.0\"},\"capabilities\":{\"experimentalApi\":true}}}\n",
    );
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    println!("initialize -> {}", line.trim());
    send(&mut stdin, "{\"method\":\"initialized\"}\n");
    send(
        &mut stdin,
        "{\"id\":2,\"method\":\"account/login/start\",\"params\":{\"type\":\"chatgpt\"}}\n",
    );
    for _ in 0..8 {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap() == 0 {
            break;
        }
        let line = line.trim();
        if line.contains("authUrl") {
            println!("login -> {}", line);
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}
