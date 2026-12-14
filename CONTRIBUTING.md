# Contributing to VoiceType (Rust)

Thank you for taking the time. This is a port of the
[Python original](https://github.com/isalehgholami/voicetype), and every
change has to keep that promise: **the port answers the same as the original**.

## The ground rules

1. **The behaviour is the original's.** If the original does something, the
   port does the same thing — down to the text of the error messages. When
   they must differ, the difference is written down in
   [PORT_NOTES.md](PORT_NOTES.md), with the reason.
2. **The harness is the judge.** A change that the differential harness cannot
   see is a change that nobody has verified. Extend the harness with the
   change when the behaviour is new.
3. **Nothing is pasted into a shell.** Transcribed text is data. It is never
   passed to a shell, never evaluated, never interpolated into a command.
4. **The user's session is the user's own.** VoiceType never asks for an API
   key of ours, never runs an account of ours, and never reads a credential
   the user did not offer it.

## Getting started

```sh
git clone https://github.com/MdRezaV/voicetype-rs.git
cd voicetype-rs
cargo build
cargo test --workspace
```

The system libraries are the ones of the [README](README.md#system-packages).

## The workflow

1. Open an issue first for anything bigger than a fix — it saves everybody the
   work of a pull request that goes the wrong way.
2. Branch off `main`: `feature/something` or `fix/something`.
3. Keep the commits small and readable, with the subject in the imperative
   mood and a body that says *why*.
4. Make sure the checks pass before you push:

   ```sh
   cargo fmt --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   ```

5. Open the pull request and describe what changed and what was verified.

## The style of the code

The code follows the conventions of the original, module by module: the
comments explain *why* and not *what*, the doc comments are complete sentences,
and the tests live next to the code they test. Where the original has a
function, the port has the same function with the same name, so the two can be
read side by side.

- Rust 2021, the minimum supported version is 1.93 — the bindings of GTK 4 need it.
- `cargo fmt` is the formatter; `cargo clippy -- -D warnings` is the linter.
- The public items have doc comments.
- The errors that the user sees are strings, because they are the messages of
  the original.

## The differential harness

The most useful thing you can bring is a case that the harness does not cover
yet.

```sh
python3 tools/gen_cases.py
cargo build -p voicetype-conformance
VOICETYPE_PYTHON_ROOT=/path/to/python-original python3 tools/run_conformance.py
```

The oracle imports the Python original; the Rust side must answer the same
thing for every case, or the runner exits with 1 and prints the difference.

When you add an operation to the harness, add it to **both** sides: the
oracle in `tools/conformance_python.py` and the port in
`crates/voicetype-conformance`. A one-sided operation is not a comparison.

## The generated tables

Four tables are generated and never edited by hand:

```sh
python3 tools/gen_unicode_tables.py
python3 tools/gen_theme.py
python3 tools/gen_translate_languages.py
python3 tools/gen_key_codes.py
```

If a change touches one of them, change the generator and regenerate it. The
generator needs the source it reads — CPython's own Unicode database, the
themes of the original, the tables of `googletrans`, and
`linux/input-event-codes.h`.

## Reporting a bug

The [bug report template](.github/ISSUE_TEMPLATE/bug_report.yml) asks for the
output of `voicetype doctor`, the configuration and the version. Please
redact what is personal — the configuration can hold a proxy with a password
in it.

## Code of conduct

This project follows the [Code of Conduct](CODE_OF_CONDUCT.md). By taking part
you are agreeing to it.
