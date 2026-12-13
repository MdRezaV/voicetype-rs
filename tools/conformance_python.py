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

    if op == "silence.detect":
        from voicetype.silence import SilenceDetector

        detector = SilenceDetector(
            float(args.get("timeout_seconds", 0.0)),
            float(args.get("poll_interval", 0.1)),
            float(args.get("fixed_threshold", 0.0)),
        )
        fired = [detector.feed(level) for level in args.get("levels", [])]
        return {
            "fired": fired,
            "threshold": detector.threshold,
            "armed": detector.armed,
        }

    if op == "silence.accumulator":
        from voicetype.silence import LevelAccumulator

        acc = LevelAccumulator(int(args.get("samples_per_tick", 1600)))
        ticks = []
        for level, samples in args.get("chunks", []):
            ticks.extend(acc.add(float(level), int(samples)))
        return ticks

    if op == "control.parse_command":
        from voicetype.control import parse_command

        return parse_command(args.get("line", "").encode("utf-8", "replace"))

    if op == "hotkey.parse_combo":
        from voicetype.hotkey import parse_combo

        combo = parse_combo(args.get("text", ""))
        return {"groups": [sorted(group) for group in combo.groups]}

    if op == "hotkey.tracker":
        from voicetype.hotkey import ComboTracker, parse_combo

        tracker = ComboTracker(parse_combo(args.get("combo", "")))
        edges = []
        for key, down in args.get("events", []):
            edges.append(tracker.event(key, bool(down)))
        return edges

    if op == "theme.resolve_palette":
        import dataclasses

        from voicetype.ui import theme

        palette = theme.resolve_palette(args.get("name", ""))
        return {
            name: list(colour)
            for name, colour in dataclasses.asdict(palette).items()
        }

    if op == "theme.hex_to_rgba":
        from voicetype.ui.theme import hex_to_rgba

        return list(hex_to_rgba(args.get("value", "")))

    if op == "theme.parse_css_colors":
        import tempfile
        from pathlib import Path

        from voicetype.ui.theme import parse_css_colors

        with tempfile.NamedTemporaryFile("w", suffix=".css", delete=False) as fh:
            fh.write(args.get("content", ""))
            path = Path(fh.name)
        try:
            colors = parse_css_colors(path)
        finally:
            path.unlink(missing_ok=True)
        return {name: list(colour) for name, colour in colors.items()}

    if op == "theme.palette_names":
        from voicetype.ui.theme import PALETTE_NAMES

        return list(PALETTE_NAMES)

    if op == "ui.easing":
        from voicetype.ui import easing

        name = args.get("fn")
        value = float(args.get("value", 0.0))
        if name == "clamp":
            return easing.clamp(value, float(args.get("min", 0.0)), float(args.get("max", 0.0)))
        if name == "lerp":
            return easing.lerp(float(args.get("a", 0.0)), float(args.get("b", 0.0)), value)
        if name == "ease_out_cubic":
            return easing.ease_out_cubic(value)
        if name == "ease_in_out":
            return easing.ease_in_out(value)
        if name == "ease_out_quad":
            return easing.ease_out_quad(value)
        if name == "ease_out_back":
            return easing.ease_out_back(value)
        if name == "progress":
            return easing.progress(value, float(args.get("duration", 0.0)), float(args.get("delay", 0.0)))
        raise KeyError(name)

    if op == "ui.auto_gain":
        from voicetype.ui.animations import AutoGain

        gain = AutoGain(float(args.get("min_gain", 0.0)), float(args.get("noise_floor", 0.0)))
        return [gain.update(peak) for peak in args.get("peaks", [])]

    if op == "ui.fade":
        from voicetype.ui.animations import FadeEnvelope

        clock = [0.0]
        envelope = FadeEnvelope(int(args.get("duration_ms", 140)), clock=lambda: clock[0])
        values = []
        for step in range(int(args.get("steps", 5))):
            clock[0] = step * 0.05
            envelope.set_target(1.0)
            clock[0] = step * 0.05 + 0.05
            values.append(envelope.value)
        return values

    if op == "ui.transcript_frame":
        import dataclasses

        from voicetype.ui.transcript import TranscriptAnimator, TranscriptConfig

        cfg = TranscriptConfig()
        raw = args.get("cfg") or {}
        changes = {}
        if "enabled" in raw:
            changes["enabled"] = bool(raw["enabled"])
        if "word_limit" in raw:
            changes["word_limit"] = int(raw["word_limit"])
        if "idle_timeout_seconds" in raw:
            changes["idle_timeout_seconds"] = float(raw["idle_timeout_seconds"])
        cfg = dataclasses.replace(cfg, **changes)
        animator = TranscriptAnimator(cfg, clock=lambda: 0.0)
        frames = []
        for index, item in enumerate(args.get("texts", [])):
            now = float(args.get("times", [])[index]) if index < len(args.get("times", [])) else index * 0.1
            animator.set_text(item, now)
            frame = animator.frame(now + 0.05)
            frames.append(
                {
                    "previous": list(frame.previous_words),
                    "current": list(frame.current_words),
                    "direction": frame.direction,
                    "words": [
                        {
                            "text": w.text,
                            "source": w.source,
                            "index": w.index,
                            "alpha": w.alpha,
                            "y_offset": w.y_offset,
                            "matched_from": w.matched_from,
                            "layout_progress": w.layout_progress,
                        }
                        for w in frame.words
                    ],
                }
            )
        return frames

    if op == "sounds.render_wav":
        from voicetype.ui.sounds import ToneSpec, render_wav

        spec = ToneSpec(
            float(args.get("frequency", 0.0)),
            tuple(int(d) for d in args.get("durations_ms", [])),
            int(args.get("gap_ms", 0)),
        )
        return render_wav(spec).hex()

    if op == "models.list":
        import dataclasses

        from voicetype.models import MODELS

        return [dataclasses.asdict(info) for info in MODELS.values()]

    if op == "config.sample":
        from voicetype.config import SAMPLE_CONFIG

        return SAMPLE_CONFIG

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
