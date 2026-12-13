#!/usr/bin/env python3
"""The Python oracle of the differential harness.

Reads the same JSONL as the Rust side (`{"op": ..., "args": {...}}`) and writes
the same JSONL results, computed with the *original* implementation.

The original package is imported from `$VOICETYPE_PYTHON_ROOT`
(default: /mnt/127/Projects/voicetype).
"""

from __future__ import annotations

import json
import os
import sys
from pathlib import Path

ROOT = os.environ.get("VOICETYPE_PYTHON_ROOT", "/mnt/127/Projects/voicetype")
sys.path.insert(0, ROOT)

from voicetype import injector, metrics, network, text  # noqa: E402
from voicetype.config import parse_config  # noqa: E402
from voicetype.postprocess import (  # noqa: E402
    commands,
    hallucination,
    persian,
    pipeline,
    replacements,
    terms,
)


def _cfg(args: dict):
    """Build a PostprocessConfig from the JSON arguments."""
    from voicetype.config import PostprocessConfig

    import dataclasses

    base = PostprocessConfig()
    raw = args.get("cfg") or {}
    changes = {}
    for name in (
        "capitalize_first",
        "auto_punctuate",
        "normalize_zwnj",
        "persian_punctuation",
        "english_terms",
        "filter_hallucinations",
        "voice_commands",
    ):
        if name in raw:
            changes[name] = bool(raw[name])
    if "digits" in raw:
        changes["digits"] = str(raw["digits"])
    if "custom_replacements" in raw:
        changes["custom_replacements"] = tuple(
            (str(a), str(b)) for a, b in raw["custom_replacements"]
        )
    return dataclasses.replace(base, **changes)


def run(op: str, args: dict):
    if op == "postprocess.pipeline":
        return pipeline.Pipeline(_cfg(args))(args.get("text", ""))
    if op == "postprocess.normalize_zwnj":
        return persian.normalize_zwnj(args.get("text", ""))
    if op == "postprocess.convert_digits":
        return persian.convert_digits(args.get("text", ""), args.get("target", "keep"))
    if op == "postprocess.persian_punctuation":
        return persian.persian_punctuation(args.get("text", ""))
    if op == "postprocess.has_persian":
        return persian.has_persian(args.get("text", ""))
    if op == "postprocess.is_hallucination":
        return hallucination.is_hallucination(args.get("text", ""))
    if op == "postprocess.apply_terms":
        return terms.apply_terms(args.get("text", ""))
    if op == "postprocess.match_command":
        return commands.match_command(args.get("text", ""))
    if op == "postprocess.capitalize_first":
        return pipeline.capitalize_first(args.get("text", ""))
    if op == "postprocess.auto_punctuate":
        return pipeline.auto_punctuate(args.get("text", ""))
    if op == "postprocess.compile_replacements":
        rules = replacements.compile_replacements(
            tuple((str(a), str(b)) for a, b in args.get("pairs", []))
        )
        return {"count": len(rules)}

    if op == "text.base_direction":
        return text.base_direction(args.get("text", ""))
    if op == "text.first_strong_direction":
        return text.first_strong_direction(args.get("text", ""))
    if op == "text.is_rtl":
        return text.is_rtl(args.get("text", ""))
    if op == "text.word_direction":
        return text.word_direction(
            args.get("word", ""), args.get("fallback", "ltr")
        )
    if op == "text.word_directions":
        return text.word_directions(
            args.get("words", []), args.get("fallback", "ltr")
        )

    if op == "metrics.normalize":
        return metrics.normalize(args.get("text", ""))
    if op == "metrics.wer":
        return metrics.wer(args.get("ref", ""), args.get("hyp", ""))
    if op == "metrics.cer":
        return metrics.cer(args.get("ref", ""), args.get("hyp", ""))

    if op == "network.parse_proxy":
        spec = network.parse_proxy(args.get("text", ""))
        return {
            "scheme": spec.scheme,
            "host": spec.host,
            "port": spec.port,
            "username": spec.username,
            "password": spec.password,
            "url": spec.url,
            "redacted": spec.redacted(),
            "is_socks": spec.is_socks,
        }
    if op == "network.split_no_proxy":
        return network.split_no_proxy(args.get("text", ""))
    if op == "network.bypass":
        return network.bypass(args.get("host", ""), args.get("patterns", []))

    if op == "config.parse":
        import tomllib

        data = tomllib.loads(args.get("toml", ""))
        import dataclasses

        cfg = parse_config(data)
        return dataclasses.asdict(cfg)

    if op == "injector.sanitize":
        return injector.sanitize(args.get("text", ""), bool(args.get("strip", False)))
    if op == "injector.detect_session":
        return injector.detect_session(args.get("env") or {})
    if op == "injector.choose_backend":
        tools = injector.Tools(
            wl_copy=bool(args.get("wl_copy")),
            wl_paste=bool(args.get("wl_paste")),
            wtype=bool(args.get("wtype")),
            ydotool=bool(args.get("ydotool")),
            xdotool=bool(args.get("xdotool")),
            xclip=bool(args.get("xclip")),
            kdotool=bool(args.get("kdotool")),
        )
        return injector.choose_backend(
            args.get("session", "unknown"),
            tools,
            args.get("requested", "auto"),
        )

    raise KeyError(op)


def main() -> int:
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        record = json.loads(line)
        op = record.get("op", "")
        args = record.get("args") or {}
        try:
            value = run(op, args)
            out = {"op": op, "ok": True, "value": value}
        except Exception as e:  # noqa: BLE001 - the error *is* the result
            out = {"op": op, "ok": False, "error": str(e)}
        sys.stdout.write(json.dumps(out, ensure_ascii=False, sort_keys=True) + "\n")
        sys.stdout.flush()
    return 0


if __name__ == "__main__":
    sys.exit(main())
