# Architecture

A walk through the port: the processes, the state machine, the modules and
where the data flows. The [README](../README.md) is the guide for the users;
this one is the guide for the people who change the code.

---

## The processes

VoiceType is two programs and one socket.

```
  voicetype run                     the daemon
  │   ├── the microphone
  │   ├── the speech-to-text backend
  │   ├── the postprocess pipeline
  │   ├── the translation
  │   ├── the overlay card
  │   └── the control socket  ◄──►  voicetype / voicetype-toggle
```

The daemon owns everything that has state: the microphone, the provider, the
card. The client is a thin program that writes one line to the socket and
reads one line back.

The split exists for a reason. A hotkey has to fire from any keyboard layout
and any terminal, and it has to work while the daemon is already running — a
separate process that speaks a line protocol is the simplest way to get that
without a dependency on a session bus or a D-Bus service file.

## The control socket

A Unix socket in `$XDG_RUNTIME_DIR`, created with mode `0600`. The client
sends one line, the server answers with one line.

| Command | What it does |
| --- | --- |
| `toggle` | start the recording, or stop it if it is running |
| `start` | start the recording |
| `stop` | stop the recording and transcribe it |
| `cancel` | throw the recording away |
| `status` | what the daemon is doing |
| `reload` | read the configuration again |
| `quit` | stop the daemon |
| `profile` | the settings of a profile |

The answers are `ok ...` or `error ...`. The protocol is the same as the
original's, in both directions: the Rust client talks to the Python daemon,
and the Python client talks to the Rust daemon.

## The state machine

The dispatcher owns the state of the daemon. Every transition happens under
one lock and is logged.

```
  IDLE ──start──► LISTENING ──silence──► TRANSCRIBING
    ▲                │                        │
    │                │cancel                  │
    │                ▼                        ▼
    └──────────── IDLE ◄──inject── INJECTING ◄─┘
                                     │
                                     ▼
                              TRANSLATING (only when enabled)
```

The overlay shows the state: *listening*, *transcribing*, *translating*,
*translated*, *idle* and *failed*.

## The data flow

One recording goes through these stages, in this order:

1. **Capture** — `audio.rs` reads the microphone through `pw-cat` (PipeWire)
   or ALSA. The samples are 16 kHz, 16-bit, mono.
2. **Silence** — `silence.rs` watches the level. The noise floor of the room
   is followed, so the recording ends when the user stops talking.
3. **Segment** — `stt/segmenting.rs` cuts the stream into the segments the
   backend wants, and `stt/chunking.rs` splits a long one.
4. **Transcribe** — `stt/registry.rs` picks the backend the configuration
   names. `stt/chatgpt.rs`, `stt/gapgpt.rs`, `stt/google_free.rs`,
   `stt/google_cloud.rs`, `stt/vosk_backend.rs`, `stt/whisper_backend.rs`.
5. **Postprocess** — `postprocess/pipeline.rs` runs the stages in order:
   strip → filter the hallucinations → replace → the English terms → the
   ZWNJ → the digits → the punctuation → capitalize → auto-punctuate.
   Every stage is switched on and off by the configuration.
6. **Translate** — `translate/` resolves the language and asks the services
   in the configured order, one after the other, until one of them answers.
7. **Inject** — `injector.rs` delivers the text: the clipboard plus a
   simulated paste, or the keystrokes themselves.

The transcript is **data** at every step. It is never passed to a shell, never
evaluated, and the control characters are stripped before it is injected.

## The modules

| Module | What it holds |
| --- | --- |
| `audio.rs` | the microphone: PipeWire and ALSA |
| `bench.rs` | the benchmarks |
| `cli.rs` | the command line and the help of every command |
| `clock.rs` | the clock, so the tests can control the time |
| `config.rs` | the configuration, its defaults, its validation and its errors |
| `control.rs` | the Unix socket and its protocol |
| `daemon.rs` | the daemon: it wires everything together |
| `dispatcher.rs` | the state machine |
| `doctor.rs` | the checklist of the machine |
| `hotkey.rs` | the shortcut, read from `/dev/input` |
| `injector.rs` | the delivery of the text |
| `log.rs` | the logger |
| `media.rs` | the pause of the media players while the recording runs |
| `metrics.rs` | the CER and the WER |
| `models.rs` | the models of the offline speech-to-text |
| `network.rs` | the proxy and the `no_proxy` rules |
| `notify.rs` | the desktop notifications |
| `overlay/` | the GTK4 card and its logic |
| `pointer.rs` | the position of the mouse, asked of the compositor |
| `postprocess/` | the text pipeline |
| `silence.rs` | the silence detection |
| `stt/` | the speech-to-text backends |
| `text.rs` | the direction of a text and of every word of it |
| `translate/` | the translation |
| `ui/` | the theme, the sounds, the animations, the easing |
| `unicode/` | the tables of the Unicode database |

The modules mirror the layout of the original, one to one, so that every
piece can be read side by side with the piece it was ported from. That is
also what makes the [differential harness](../PORT_NOTES.md) possible: both
sides answer the same operations.

## The overlay

`overlay/mod.rs` builds the overlay and `overlay/gtk_impl.rs` draws it. The
GTK part is loaded lazily: without a display server (or without GTK) the
daemon runs with an empty overlay and keeps working.

The card is a layer-shell surface: it never takes focus and the clicks pass
through it. Its size is fixed — the text lives in a box inside it and rolls
through it — so the overlay never resizes while you talk.

`overlay/logic.rs` holds the part that does not need GTK: the layout of the
card, the ticker, the waveform, the cues and the palette. That is the part
the harness compares.

## The threads

- the **main** thread runs the daemon and the control server;
- the **audio** thread reads the microphone and feeds the silence detector;
- the **injection** thread does the talking to the tools, so a slow paste
  never blocks the socket;
- the **overlay** thread owns the GTK main loop, because GTK is not
  thread-safe and everything about it has to stay on one thread.

The state that the socket can change — the configuration, the dispatcher, the
overlay — sits behind one lock, so `reload` can rebuild the configuration
while the daemon runs.

## The injection matrix

| Session | `injector.backend` | What is used |
| --- | --- | --- |
| Wayland | `paste` | `wl-copy` + `ydotool` (the shortcut `ctrl+v`) |
| Wayland | `wtype` | the keystrokes themselves |
| Wayland | `ydotool` | the keystrokes themselves |
| X11 | `paste` | `xclip` + `xdotool` |
| X11 | `xdotool` | the keystrokes themselves |

`auto` walks the list and takes the first one the machine can actually run.
`voicetype doctor` prints the matrix for the machine it is run on.

## Where to extend

- **A new speech provider** — implement `SttBackend` in `stt/`, register it
  in `stt/registry.rs`, and add it to `config::PROVIDERS`.
- **A new postprocess stage** — add it to `postprocess/pipeline.rs` and
  switch it in `postprocess/mod.rs`. The order of the stages is the order of
  the original: do not change it without changing the original too.
- **A new theme** — add the palette to `ui/theme_palettes.rs` (or to the
  generator that writes it) and the name to `config::THEME_NAMES`.
- **A new command** — add it to `cli::parse_args`, to the `COMMAND_HELP`, to
  `control::COMMANDS` if the daemon has to answer it, and to the help of the
  command.

## The generated tables

Four tables are generated and never edited by hand — see the
[README](../README.md#the-generated-tables). If a change touches one of them,
change the generator and regenerate it.
