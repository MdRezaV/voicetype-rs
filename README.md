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

## ChatGPT

The default speech-to-text backend is **ChatGPT**: the audio goes to the
same endpoint the ChatGPT desktop app uses, and the session is the user's
own sign-in — no API key, no account of your own.

```sh
voicetype login        # sign in with ChatGPT
voicetype logout       # sign out
```

There are three ways in, and every one of them is the user's own sign-in —
no API key, no account of your own:

1. **the browser.**  `voicetype login` opens the page of the sign-in in the
   browser, the user signs in there with their ChatGPT account, and the
   session comes back to VoiceType through a callback on `127.0.0.1`.  The
   session is kept in `~/.config/voicetype/chatgpt.json` (mode 0600) and is
   renewed by itself.  The page of the sign-in is printed as well, so it can
   be opened by hand.

2. **the session of the browser.**  A request of `chatgpt.com` copied as a
   cURL out of the developer tools carries the token, the account and the
   cookies of the browser — the way
   [gpt-transcription](https://github.com/SergeyStepanenko/gpt-transcription)
   does it:

   ```sh
   voicetype login --curl ~/curl
   ```

   Open `chatgpt.com` in the browser, open the developer tools, pick any
   request of `https://chatgpt.com/backend-api`, copy it as cURL and save it in
   a file.

3. **the Codex CLI.**  `voicetype codex login` lets the Codex CLI sign in —
   it opens the page of the sign-in in the browser — and VoiceType takes a
   copy of the session it writes.  `voicetype codex refresh` takes the
   session of the CLI again, without a sign-in.  The session of the CLI is
   never changed: `codex logout` removes it.

> The endpoint is private and undocumented: it belongs to the ChatGPT
> desktop app, it can change, and it is not the platform API.  The
> `google_free`, `google_cloud`, `vosk` and `whisper` providers are all
> still there.

## The card and the mouse

The card follows the mouse: it moves to the monitor the mouse is on, so it
shows up on the screen you are looking at.  Turn it off with

```toml
[overlay]
follow_mouse = false
```

GDK cannot see the pointer on Wayland, so the daemon asks the compositor: a
small script of its own watches the cursor of the compositor and tells the
daemon over the session bus where the mouse is.  That needs KDE Plasma (the
scripting of KWin); without it the card stays on the monitor it is on.

## The end of the recording

The recording ends on its own when you stop talking: the silence that follows
the speech has to last `stt.silence_threshold_seconds` (three seconds by
default).  The noise floor of the room is followed while it listens, so the
recording also ends when the room gets louder while you talk.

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
