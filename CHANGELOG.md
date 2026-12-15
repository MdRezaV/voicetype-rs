# Changelog

All the notable changes to this project are documented here. The format is
based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this
project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- **The HTTP transcription service.** `voicetype serve` exposes an
  OpenAI-compatible `POST /v1/audio/transcriptions` endpoint (plus `/health`
  and `/v1/models`) using the configured provider and the post-processing
  pipeline, with optional bearer-key auth (`VOICETYPE_HTTP_API_KEY`).
- **The gapGPT provider.** `provider = "gapgpt"` sends the audio to the
  dictation endpoint of gapgpt.ir with the user's own gapGPT session, as the
  web application does (the `file`, `request_id` and `duration` multipart
  fields, the CSRF token and the `__Host-gap_dk` device binding).
- **The gapGPT sign-in.** `voicetype login --gapgpt` signs in with the
  username and password; `voicetype login --gapgpt --curl <file>` takes the
  session from a copied request and `voicetype login --gapgpt --har <file>`
  from an exported HAR archive. The session is kept in
  `~/.config/voicetype/gapgpt.json` and renews itself when it can.
  `voicetype logout --gapgpt` forgets it.

### Fixed

- **The Google Web Speech response.** `google_free` now reads the
  `result[].alternative[].transcript` shape the endpoint actually returns, in
  addition to the flat `transcript` shape.

## [0.1.0] — 2026-12-14

The first public release: the Rust port of
[VoiceType](https://github.com/isalehgholami/voicetype).

### Added

- **The daemon.** The microphone, the provider, the postprocess pipeline, the
  translation, the injection and the overlay card, wired together.
- **The client and the control socket.** `voicetype` and `voicetype-toggle`
  talk to the daemon over a Unix socket created with mode `0600`. The socket
  speaks the same protocol in both directions as the Python original.
- **The overlay.** A GTK4 card with the `wlr-layer-shell` protocol: a fixed
  size, a status row, a live preview, a waveform and a rolling transcript, in
  four styles and eight themes.
- **The card follows the mouse.** The card moves to the monitor the pointer is
  on; the compositor is asked over the session bus, because GDK cannot see the
  pointer on Wayland.
- **The speech-to-text backends.** `chatgpt`, `google_free`,
  `google_cloud`, `vosk` and `whisper`, with the automatic fallback to a
  secondary provider.
- **The ChatGPT sign-in.** `voicetype login` opens the sign-in page and keeps
  the session; `voicetype login --curl <file>` takes the session of the
  browser. Both are the user's own sign-in — no API key.
- **The text pipeline.** The Persian punctuation, the ZWNJ, the digits, the
  English terms, the replacements of the configuration, the hallucination
  filter and the voice commands, in the order the original applies them.
- **The translation.** The language tables of `googletrans`, the resolution
  of a language and the fallback chain over the services.
- **The commands.** `run`, `toggle`, `start`, `stop`, `cancel`,
  `status`, `reload`, `quit`, `profile`, `doctor`, `net-test`,
  `config`, `models`, `translate`, `login`, `logout` and `transcribe`,
  each with its own help.
- **The differential harness.** 6366 cases over 65 operations, comparing this
  port against the Python original, with the exit code of the runner telling
  whether they agree.
- **136 automated tests**, including a smoke test that builds the real GTK
  overlay and puts a card on the screen.

### Known limitations

- The `vosk` and `whisper` backends answer `Unavailable`: `libvosk` and
  `whisper.cpp` are not linked. The Google backends are complete.
- Only the Google translation service is implemented; Bing, Yandex and
  Alibaba answer "not available in the Rust port".
- The drawing is not pixel-identical to the original: the geometry, the
  palette and the fonts are the same, but the text is shaped by Pango in both
  and the hinting is what it is.

[Unreleased]: https://github.com/MdRezaV/voicetype-rs/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/MdRezaV/voicetype-rs/releases/tag/v0.1.0
