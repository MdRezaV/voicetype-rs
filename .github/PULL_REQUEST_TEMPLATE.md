## What this changes

<!-- What does the pull request do, and why? -->

## The parity with the original

<!--
  VoiceType is a port: the original and the port must answer the same thing.
  Say what you compared, and what the harness reported:

      python3 tools/gen_cases.py
      cargo build -p voicetype-conformance
      VOICETYPE_PYTHON_ROOT=/path/to/voicetype python3 tools/run_conformance.py

  If the behaviour differs from the original on purpose, say so here and add
  the reason to PORT_NOTES.md.
-->

## How it was verified

- [ ] `cargo fmt --all --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`
- [ ] the differential harness (if the behaviour changed)

## Checklist

- [ ] The change is covered by a test.
- [ ] The new test fails without the change.
- [ ] The user-visible messages are the messages of the original, unless
      PORT_NOTES.md says otherwise.
- [ ] Nothing user-visible was changed without a note in PORT_NOTES.md and a
      line in CHANGELOG.md.
- [ ] No credential, token, cookie or session is in the diff.
