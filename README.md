# VoiceType — Rust

A voice-to-text overlay daemon for Linux, written in Rust.  It is a port of
the Python original in `/mnt/127/Projects/voicetype`: the same behaviour, the
same configuration file, the same control socket, the same card on the
screen.

The daemon listens to the microphone, sends the audio to a speech-to-text
service, cleans the transcript up (Persian first: ZWNJ, digits,
punctuation, English terms, the replacements of the configuration), injects
it into the focused window and — when it is asked to — translates it.

## The crates

| crate | what it is |
| --- | --- |
| `voicetype` | the library and the two binaries (`voicetype`, `voicetype-toggle`) |
| `voicetype-conformance` | the Rust side of the differential harness |

## Building

```sh
cargo build --release
```

The overlay needs GTK4, `gtk4-layer-shell`, Pango and Cairo.  On Debian and
Ubuntu:

```sh
sudo apt install libgtk-4-dev libgtk4-layer-shell-dev libpango1.0-dev libcairo2-dev
```

The other backends need no libraries: the microphone is captured through
`pw-cat`, the text is injected with `wl-copy`, `wtype` or `ydotool`.

## Running

```sh
voicetype run          # the daemon
voicetype toggle       # start/stop the recording
voicetype doctor       # check what the machine is missing
voicetype config path  # where the configuration lives
```

## The tests

```sh
cargo test --workspace        # the unit tests
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check
```

## The differential harness

The port is verified against the original itself: both read the same
operations and must answer the same thing.

```sh
python3 tools/gen_cases.py                       # the corpus
cargo build -p voicetype-conformance
VOICETYPE_PYTHON=/path/to/python python3 tools/run_conformance.py
```

`tools/conformance_python.py` is the oracle — it imports the Python original
and answers with its own results; `crates/voicetype-conformance` is the port.
Every difference is printed, and the runner exits with 1 when there is one.

See `PORT_NOTES.md` for what is covered and what is different.
