# Notices

## This project

**VoiceType (Rust)** — `voicetype-rs` — is a Rust port of the Python
original of VoiceType.  It is distributed under the MIT License; see
[LICENSE](LICENSE).

## The original

This project is a port and would not exist without the Python original:

> **VoiceType** — Persian-first voice typing for Linux.
> <https://github.com/isalehgholami/voicetype>
> Copyright (c) 2026 VoiceType contributors — MIT License.

The Rust port keeps the behaviour, the configuration file, the control socket
protocol and the on-screen card of the original.  The places where it differs
are deliberate and are listed one by one in [PORT_NOTES.md](PORT_NOTES.md).

## The endpoints VoiceType talks to

The default speech-to-text backend sends audio to the same private endpoint the
ChatGPT desktop application uses.  That endpoint belongs to OpenAI, it is
undocumented, and it can change or disappear without notice.  It is **not** the
OpenAI platform API, and VoiceType offers no guarantee about it.

The sign-in is the user's own ChatGPT sign-in.  VoiceType never asks for an
API key and never runs an account of its own.

## Projects this one learned from

The ChatGPT transcription backend follows the approach of two public projects:

- [gpt-voice](https://github.com/entropyconquers/gpt-voice)
- [gpt-transcription](https://github.com/SergeyStepanenko/gpt-transcription)

## Third-party software

The build depends on the following system libraries (all separately licensed by
their own authors):

| Component | Used for | License |
| --- | --- | --- |
| GTK 4 | the overlay card | LGPL-2.1-or-later |
| gtk4-layer-shell | the layer-shell overlay protocol | MIT |
| Pango / PangoCairo | text shaping and layout | LGPL-2.1-or-later |
| Cairo | the drawing | LGPL-2.1-or-later |
| ALSA | the audio backend | LGPL-2.1-or-later |
| PipeWire (`pw-cat`) | the microphone | MIT |
| wl-clipboard (`wl-copy`) | the clipboard on Wayland | GPL-2.0-or-later |
| ydotool / wtype / xdotool | the injection of the text | various |

Run `cargo tree` for the full list of the Rust dependencies and their
licenses.
