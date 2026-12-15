<div align="center">

# 🎙️ VoiceType — Rust

**Persian-first voice typing for Linux.** Press a shortcut, speak, and the
transcript is pasted at the cursor of whichever application has focus — browser,
terminal, IDE, messenger or office suite.

[![Rust](https://img.shields.io/badge/rust-1.93%2B-orange?logo=rust&logoColor=white)](https://www.rust-lang.org)
[![Platform](https://img.shields.io/badge/platform-Linux%20%2B%20Wayland%20%2F%20X11-1793D1?logo=linux&logoColor=white)](https://www.kernel.org)
[![Tests](https://img.shields.io/badge/tests-136%20passing-brightgreen)](https://github.com/MdRezaV/voicetype-rs/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-MIT-blue)](LICENSE)
[![Build](https://github.com/MdRezaV/voicetype-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/MdRezaV/voicetype-rs/actions/workflows/ci.yml)

[Features](#features) · [How it works](#how-it-works) · [Requirements](#requirements) · [Installation](#installation) · [Usage](#usage) · [Configuration](#configuration) · [Providers](#speech-providers) · [Development](#development) · [Architecture](docs/ARCHITECTURE.md) · [Port notes](#port-notes)

[فارسی](https://github.com/isalehgholami/voicetype)

</div>

---

## Features

- **Persian-first dictation.** Correct half-spaces (ZWNJ), Persian punctuation
  and a configurable digit system.
- **Mixed Persian and English.** Persian transliterations of technical terms are
  normalised to their canonical Latin spelling: «پایتون» becomes `Python`,
  «گیت‌هاب» becomes `GitHub`.
- **Optional translation.** Transcripts can be translated into English or any
  other supported language before they are injected. Disabled by default.
- **Injection into any application.** Text is delivered by clipboard paste
  (Wayland: `wl-copy` with `ydotool`; X11: `xclip` with `xdotool`) or by
  direct keystroke injection (`wtype`, `ydotool`, `xdotool`). The previous
  clipboard contents are restored afterwards.
- **Floating overlay.** GTK4 with the `wlr-layer-shell` protocol, so it never
  takes focus and clicks pass through. One minimal dark HUD card that shows
  only a status row, the text that matters, and a slim waveform that follows
  the microphone.
- **The card follows the mouse.** It moves to the monitor the pointer is on, so
  it shows up on the screen you are actually looking at.
- **Five speech engines.** ChatGPT (your own sign-in, no API key), Google free,
  Google Cloud, Vosk (offline) and Whisper (offline). Automatic fallback to a
  secondary provider after repeated failures.
- **Adaptive stop.** The silence detector calibrates against the noise floor of
  the room instead of using a fixed threshold, so the recording ends when you
  stop talking — even if the room got louder while you were speaking.
- **Predictable security posture.** The control socket is created with mode
  `0600`, control characters are stripped from transcripts, and transcribed
  text is never passed to a shell or evaluated.
- **Self-diagnosing.** `voicetype doctor` inspects the environment and prints
  the exact command needed to fix each missing dependency.
- **Tested.** 136 automated tests, plus a differential harness that compares
  this port against the Python original over 6366 cases.

> **Status: v0.1.** The core is covered by unit and integration tests, but the
> parts that need a real desktop session (overlay rendering, shortcut
> registration, paste injection, microphone capture) can only be verified on
> your own machine. Run `voicetype doctor` first.

## How it works

```
 Super+Alt+V ──► voicetype-toggle ──► daemon (Unix socket, mode 0600)
                                         │
       ┌────────────────────────────────┼─────────────────────────┐
       ▼                                ▼                         ▼
  AudioCapture                     Dispatcher                  Overlay
  (pw-cat / ALSA)                  (provider →                (GTK4 +
                                   postprocess →              layer-shell)
                                   translate)                      │
       │                                                          │
       └──────────────────────► Injector ◄───────────────────────┘
                        (wl-copy / wtype / ydotool)
                                  │
                                  ▼
                        the focused application
```

The daemon owns the microphone, the card and the provider. The client is a
thin program that talks to it over a Unix socket, so the hotkey works from any
terminal, from any keyboard layout, and the daemon keeps running in the
background.

| crate | what it is |
| --- | --- |
| `voicetype` | the library and the two binaries (`voicetype`, `voicetype-toggle`) |
| `voicetype-conformance` | the Rust side of the differential harness |

## Requirements

- Linux, x86-64 or aarch64
- Rust 1.93 or newer (2021 edition)
- A Wayland or X11 session
- GTK 4, `gtk4-layer-shell`, Pango, Cairo and ALSA

Optional, depending on how you configure it:

| tool | needed for |
| --- | --- |
| `pw-cat` | capturing the microphone through PipeWire |
| `wl-copy` | the clipboard on Wayland |
| `wtype` | the direct injection on Wayland |
| `ydotool` + `ydotoold` | the paste shortcut and the hold-mode hotkey |
| `xclip`, `xdotool` | the injection on X11 |

`voicetype doctor` checks for all of them and tells you what to install.

### System packages

**Debian / Ubuntu**

```sh
sudo apt install libgtk-4-dev libgtk4-layer-shell-dev libpango1.0-dev libcairo2-dev libasound2-dev
```

> **Ubuntu 24.04 does not ship `libgtk4-layer-shell-dev`** — the package
> appears in the `universe` component from Ubuntu 25.10 on. On 24.04 the
> library has to be built from source; the recipe is in the
> [gtk4-layer-shell](https://github.com/wmww/gtk4-layer-shell) repository, and
> the build needs `meson`, `ninja-build`, `wayland-protocols` and
> `libwayland-dev`. Everything else works the same.

**Arch Linux**

```sh
sudo pacman -S gtk4 gtk4-layer-shell pango cairo alsa-lib
```

**Fedora**

```sh
sudo dnf install gtk4-devel gtk4-layer-shell-devel pango-devel cairo-devel alsa-lib-devel
```

## Installation

### From the sources

```sh
git clone https://github.com/MdRezaV/voicetype-rs.git
cd voicetype-rs
cargo build --release
```

The two binaries land in `target/release/`:

```sh
sudo install -Dm755 target/release/voicetype       /usr/local/bin/voicetype
sudo install -Dm755 target/release/voicetype-toggle /usr/local/bin/voicetype-toggle
```

### A systemd user service

The daemon is meant to run in the background. A user service keeps it out of
the way and starts it with the session:

```ini
# ~/.config/systemd/user/voicetype.service
[Unit]
Description=VoiceType — voice-to-text overlay daemon
After=graphical-session.target

[Service]
ExecStart=%h/.local/bin/voicetype run
Restart=on-failure
RestartSec=2

[Install]
WantedBy=graphical-session.target
```

```sh
systemctl --user enable --now voicetype
```

## Usage

```sh
voicetype run          # the daemon
voicetype toggle       # start and stop the recording
voicetype start        # start the recording
voicetype stop         # stop the recording and transcribe it
voicetype cancel       # throw the recording away
voicetype status       # what the daemon is doing
voicetype reload       # read the configuration again
voicetype quit         # stop the daemon
```

The tools:

```sh
voicetype doctor            # what the machine is missing
voicetype net-test          # whether the network is any good
voicetype config path       # where the configuration lives
voicetype config init       # write a file with the defaults
voicetype config check      # whether the file is good
voicetype models list       # the models of the offline speech-to-text
voicetype models install <name>
voicetype translate <text>  # translate a text
voicetype transcribe --input <file> --output <file>
voicetype serve             # OpenAI-compatible HTTP speech-to-text API
```

### HTTP API

`voicetype serve` exposes the same engine over HTTP, so another program such as
a gateway can use it as its speech-to-text provider. The endpoint is
OpenAI-compatible: send a multipart upload with a `file` field to
`/v1/audio/transcriptions` and read `{"text": "…"}` back.

```sh
VOICETYPE_HTTP_API_KEY=secret voicetype serve --host 127.0.0.1 --port 20129

curl http://127.0.0.1:20129/v1/audio/transcriptions \
  -H "Authorization: Bearer secret" \
  -F file=@audio.wav -F model=whisper-1 -F language=fa-IR
```

The service also answers `GET /health` and `GET /v1/models`. It accepts the
usual `response_format` values (`json`, `text`, `verbose_json`, `srt`, `vtt`),
raw audio bodies, and `VOICETYPE_HTTP_API_KEY` to require a bearer key. For a
9router connection use the **Self-hosted STT** provider with the base URL
`http://127.0.0.1:20129/v1/audio/transcriptions` and any non-empty API key.

And the sign-ins of ChatGPT and gapGPT:

```sh
voicetype login                 # sign in with ChatGPT
voicetype login --gapgpt        # sign in with gapGPT
voicetype logout --gapgpt       # forget the gapGPT session
voicetype logout                # forget the ChatGPT session
```

Every command has its own help:

```sh
voicetype --help
voicetype login --help
```

## Speech providers

| provider | offline | needs | notes |
| --- | --- | --- | --- |
| `chatgpt` | no | your own ChatGPT sign-in | the default; no API key, no account of ours |
| `gapgpt` | no | your own gapGPT sign-in | the dictation endpoint of gapgpt.ir |
| `google_free` | no | nothing | the free endpoint of the web interface |
| `google_cloud` | no | a key file | the official Google Cloud API |
| `vosk` | yes | a model on disk | streaming, the fast one |
| `whisper` | yes | a model on disk | the accurate one |

### ChatGPT

The default backend sends the audio to the same endpoint the ChatGPT desktop
application uses, with **your own sign-in** — no API key and no account of our
own. There are two ways in, and both of them are yours:

1. **The browser.** `voicetype login` opens the sign-in page, you sign in
   there, and the session comes back to VoiceType through a callback on
   `127.0.0.1`. The session is kept in `~/.config/voicetype/chatgpt.json`
   (mode `0600`) and renews itself.
2. **The session of the browser.** A request of `chatgpt.com` copied as a
   cURL out of the developer tools carries the token, the account and the
   cookies:

   ```sh
   voicetype login --curl ~/curl
   ```

> The endpoint is private and undocumented: it belongs to the ChatGPT desktop
> application, it can change, and it is **not** the OpenAI platform API. The
> other providers are all still there.

### gapGPT

The `gapgpt` backend sends the audio to the dictation endpoint of
[gapgpt.ir](https://gapgpt.ir) (`/api/v1/transcribe_audio`) with **your own
sign-in** — no API key and no account of ours. The session is kept in
`~/.config/voicetype/gapgpt.json` (mode `0600`).

There are three ways in:

1. **Username and password.** `voicetype login --gapgpt` asks for your gapGPT
   username and password and keeps the session (it renews it with the refresh
   token while it can).
2. **A copied request.** A request of `gapgpt.ir` copied as a cURL from the
   developer tools of the browser carries the `accessToken` and
   `__Host-gap_dk` cookies:

   ```sh
   voicetype login --gapgpt --curl ~/curl
   ```

3. **An exported HAR archive.** A HAR file exported by the browser with a
   dictation request of `gapgpt.ir` carries the same cookies:

   ```sh
   voicetype login --gapgpt --har ~/gapgpt.har
   ```

> The gapGPT endpoint is the private endpoint of its web application: it can
> change, and it may be limited by the quota of your gapGPT account. A browser
> session copied from a cURL or a HAR carries no refresh token, so when its
> access token expires, sign in again.

## Configuration

The configuration is a TOML file:

```sh
voicetype config path
```

It lives at `$XDG_CONFIG_HOME/voicetype/config.toml` — by default
`~/.config/voicetype/config.toml`. The `VOICETYPE_CONFIG` environment
variable overrides the path.

```toml
log_level = "INFO"
notify_errors = true

[hotkey]
combo = "super+alt+v"
toggle_mode = "press"      # "press" or "hold"
escape_stops = true
extra_stops = ["esc"]

[stt]
provider = "chatgpt"       # chatgpt | gapgpt | google_free | google_cloud | vosk | whisper
language = "fa-IR"
silence_threshold_seconds = 3.0
timeout_seconds = 60.0
fallback_provider = "vosk"
fallback_after = 3
streaming = true

[audio]
backend = "auto"           # auto | pipewire | portaudio
blocksize = 1600
max_buffer_seconds = 120.0

[overlay]
enabled = true
position = "bottom"        # top | center | bottom
anchor_horizontal = "center"   # left | center | right
theme = "nocturne"         # see the list below
style = "hud"              # hud | pill | waveform | vu_meter
opacity = 0.86
width = 360
height = 128
show_partial_text = true
show_audio_meter = true
show_transcript = true
transcript_words = 8
follow_mouse = true
animations = true
fade_ms = 140
sounds = false

[injector]
backend = "auto"           # auto | paste | wtype | ydotool | xdotool
typing_delay_ms = 0
paste_shortcut = "auto"    # auto | ctrl+v | ctrl+shift+v
restore_clipboard = true
release_modifiers = true

[postprocess]
capitalize_first = true
auto_punctuate = true
normalize_zwnj = true
digits = "keep"            # keep | latin | persian
persian_punctuation = true
english_terms = true
filter_hallucinations = true
voice_commands = false
custom_replacements = [["پایتون", "Python"]]

[network]
proxy = ""
no_proxy = "localhost,127.0.0.1,::1"

[translate]
enabled = false
language = "en"
source = "auto"
backend = "auto"           # auto | services | googletrans
```

The themes: `catppuccin-mocha`, `dracula`, `gruvbox-dark`, `nocturne`,
`nord`, `rose-pine`, `tokyo-night`, `tokyo-night-light`.

### The card

The card is a layer-shell surface: it never takes focus and the clicks pass
through it. It has a fixed size — the text lives in a box inside it and rolls
through it — so the overlay never resizes while you talk.

`overlay.follow_mouse` (on by default) moves the card to the monitor the
pointer is on. GDK cannot see the pointer on Wayland, so the daemon asks the
compositor through a small script of its own; that needs KDE Plasma (the
scripting of KWin). Without it the card stays on the monitor it is on.

### The end of the recording

The recording ends on its own when you stop talking: the silence that follows
the speech has to last `stt.silence_threshold_seconds` (three seconds by
default). The noise floor of the room is followed while it listens, so the
recording also ends when the room gets louder while you talk.

## Development

```sh
cargo test --workspace        # the unit tests
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check
```

### The differential harness

The port is verified against the original itself: both read the same
operations and must answer the same thing.

```sh
python3 tools/gen_cases.py                       # the corpus
cargo build -p voicetype-conformance
VOICETYPE_PYTHON_ROOT=/path/to/python-original \
    python3 tools/run_conformance.py
```

`tools/conformance_python.py` is the oracle — it imports the Python original
and answers with its own results; `crates/voicetype-conformance` is the port.
Every difference is printed, and the runner exits with 1 when there is one.
6366 cases over 65 operations are compared: the text pipeline, the
configuration and its error messages, the metrics, the injection, the network,
the card, the theme, the backends, the daemon and the command line.

See [PORT_NOTES.md](PORT_NOTES.md) for what is covered and what is different.

### The generated tables

Four tables are generated from a source outside the repository and are never
edited by hand:

| file | generator | source |
| --- | --- | --- |
| `crates/voicetype/src/unicode/tables.rs` | `tools/gen_unicode_tables.py` | CPython's own Unicode database |
| `crates/voicetype/src/ui/theme_palettes.rs` | `tools/gen_theme.py` | the themes of the original |
| `crates/voicetype/src/translate/language_tables.rs` | `tools/gen_translate_languages.py` | the tables of `googletrans` |
| `crates/voicetype/src/hotkey/key_codes.rs` | `tools/gen_key_codes.py` | `linux/input-event-codes.h` |

### The layout

The architecture, module by module, is in
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

```
crates/
  voicetype/
    src/
      audio.rs        the microphone: PipeWire and ALSA
      cli.rs          the command line
      config.rs       the configuration, its defaults and its errors
      control.rs      the Unix socket and its protocol
      daemon.rs       the daemon itself
      dispatcher.rs   provider → postprocess → translate → inject
      doctor.rs       the checklist of the machine
      hotkey.rs       the shortcut
      injector.rs     the delivery of the text
      overlay/        the GTK4 card
      pointer.rs      the position of the mouse
      postprocess/    the text pipeline
      stt/            the speech-to-text backends
      translate/      the translation
      ui/             the theme, the sounds, the animations
  voicetype-conformance/
tools/                the generators and the harness
docs/                 the architecture of the port
```

## Port notes

This is a port of the [Python original](https://github.com/isalehgholami/voicetype).
It keeps the configuration file, its keys, its defaults and every error
message; the text pipeline in the same order; the postprocess rules; the
direction of a text; the metrics; the injection; the proxy handling; the
silence detection; the speech-to-text backends; the translation; the card; the
theme; the control socket and its commands; the command line.

It differs in eleven deliberate ways — the default provider is ChatGPT and
there are the ChatGPT and gapGPT sign-ins, the native Vosk and Whisper backends are not linked, only
the Google translation service is implemented, the drawing is not
pixel-identical, the live preview fades in, `doctor` checks fewer things, the
install hints name cargo features, the key codes come from the kernel's table,
the hotkey needs no `evdev`, the silence detection follows the room, and the
card follows the mouse.

They are listed one by one, with the reason, in [PORT_NOTES.md](PORT_NOTES.md).

## Contributing

Contributions are welcome — see [CONTRIBUTING.md](CONTRIBUTING.md) for the
ground rules, the workflow and the style of the commits.

## License

MIT — see [LICENSE](LICENSE) and [NOTICE.md](NOTICE.md) for the attribution of
the original.

## Acknowledgements

- The Python original, the base of this port:
  [isalehgholami/voicetype](https://github.com/isalehgholami/voicetype)
- The approach of the ChatGPT backend:
  [gpt-voice](https://github.com/entropyconquers/gpt-voice) and
  [gpt-transcription](https://github.com/SergeyStepanenko/gpt-transcription)
