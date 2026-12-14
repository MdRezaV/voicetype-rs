# Security policy

## Supported versions

| Version | Supported |
| --- | --- |
| 0.1.x | ✅ |

## Reporting a vulnerability

Please **do not** open a public issue for a security problem.

Report it privately through GitHub's
[private vulnerability reporting](https://github.com/MdRezaV/voicetype-rs/security/advisories/new)
on this repository, or by e-mail to the maintainer. Include:

- what the problem is and how it can be reached,
- the version or commit,
- the steps to reproduce it, and
- what you think the impact is.

You will get an acknowledgement within a few days. The fix goes out as fast as
it can be built, and you are credited in the advisory unless you would rather
not be.

## The threat model

VoiceType listens to the microphone, transcribes what it hears and types it
into the application that has focus. The things that matter:

- **The audio never leaves the machine except to the speech provider you
  configured.** The default provider is ChatGPT, which means the audio is sent
  to OpenAI. The offline providers (`vosk`, `whisper`) never send anything
  anywhere.
- **The transcript is data, never code.** It is never passed to a shell, never
  evaluated, and the control characters are stripped before it is injected.
  A transcript that contains shell metacharacters types shell metacharacters
  and does nothing else.
- **The control socket is private.** It is created with mode `0600` and lives
  in a directory of the user. Anything that can talk to it can drive the
  daemon, so it is not world-writable and never listens on a TCP port.
- **The session of ChatGPT is yours.** It is kept in
  `~/.config/voicetype/chatgpt.json` with mode `0600` and is never sent
  anywhere but to the endpoint it belongs to.
- **The credential files are yours to protect.** The Google Cloud key file
  and the session of ChatGPT are read from your disk and are never uploaded,
  logged or included in a crash report.

## What is out of scope

- The private endpoint of ChatGPT. It belongs to OpenAI, it can change and it
  is not a part of this project.
- The security of the speech providers themselves.
- Running the daemon as root. It does not need to, and it should not be.
- The compositor or the desktop environment.

## Hardening notes

- Run the daemon as an ordinary user.
- Keep `~/.config/voicetype` at mode `0700`; VoiceType creates the session
  file with mode `0600`, but the directory is yours.
- If you use a proxy with a password in it, remember that the configuration
  file can hold it. Redact it before you paste it into an issue.
