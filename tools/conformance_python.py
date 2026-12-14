#!/usr/bin/env python3
"""The Python oracle of the differential harness.

Reads the same JSONL as the Rust side (`{"op": ..., "args": {...}}`) and writes
the same JSONL results, computed with the *original* implementation.

The original package is imported from `$VOICETYPE_PYTHON_ROOT`, or
from a checkout next to this repository — see `tools/original_root.py`.
"""

from __future__ import annotations

import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from original_root import require_original_root  # noqa: E402

ROOT = require_original_root()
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


LEVEL_SMOOTHING = 0.35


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

        def normalise_provider_list(message):
            """The list of the providers in an error message.

            The port has one provider more than the original — ChatGPT — so
            the list is the only place where the two differ.  It is left out
            of the comparison; every other word of the message has to be the
            same.
            """
            marker = "one of "
            if marker not in message:
                return message
            start = message.index(marker) + len(marker)
            tail = message[start:]
            end = tail.find(" (got")
            if end < 0:
                end = len(tail)
            return message[:start] + "one of <the providers>" + tail[end:]


        data = tomllib.loads(args.get("toml", ""))
        import dataclasses

        try:
            cfg = parse_config(data)
        except Exception as e:  # noqa: BLE001 - the message is compared
            raise ValueError(normalise_provider_list(str(e)))
        value = dataclasses.asdict(cfg)
        # Two fields are left out, because the port deliberately differs
        # there: the default provider is "chatgpt" (the original has
        # "google_free") and the port has a "[stt.chatgpt]" section of its
        # own.  Everything else has to be the same.
        value["stt"].pop("provider", None)
        value["stt"].pop("chatgpt", None)
        return value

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
        import tomllib

        from voicetype.config import SAMPLE_CONFIG

        # The sample configuration is compared with the two deliberate
        # differences taken out: the default provider and the section of the
        # ChatGPT backend.  Everything else — every setting and its default —
        # has to be the same.
        data = tomllib.loads(SAMPLE_CONFIG)
        for section, entries in data.items():
            if not isinstance(entries, dict):
                continue
            entries.pop("chatgpt", None)
            if "provider" in entries:
                entries["provider"] = "<the default provider>"
        return data

    if op == "overlay.resolve_anchors":
        from voicetype.overlay import resolve_anchors

        anchors = resolve_anchors(
            args.get("position", ""),
            args.get("anchor_horizontal", ""),
            args.get("offset_x", 0),
            args.get("offset_y", 0),
        )
        return {
            "edges": list(anchors.edges),
            "margins": dict(anchors.margins),
        }

    if op == "overlay.status_text_for":
        from voicetype.overlay import status_text_for

        return status_text_for(args.get("mode", ""))

    if op == "overlay.mode_sound":
        from voicetype.overlay import mode_sound

        return mode_sound(args.get("previous", ""), args.get("mode", ""))

    if op == "overlay.meter_audio":
        from voicetype.overlay import meter_audio

        level, samples = meter_audio(
            bool(args.get("enabled", True)),
            args.get("level", 0.0),
            args.get("samples", []),
        )
        return {"level": level, "samples": list(samples)}

    if op == "overlay.smooth":
        from voicetype.overlay import smooth

        return smooth(
            args.get("current", 0.0),
            args.get("target", 0.0),
            args.get("factor", LEVEL_SMOOTHING),
        )

    if op == "overlay.resolve_accent":
        from voicetype.overlay import resolve_accent
        from voicetype.ui.theme import Theme

        theme = Theme(args.get("theme", "nocturne"))
        return list(resolve_accent(theme.palette, args.get("accent", "")))

    if op == "overlay.style_palette":
        from voicetype.overlay import style_palette
        from voicetype.ui.theme import Theme

        theme = Theme(args.get("theme", "nocturne"))
        palette = style_palette(
            theme.palette,
            args.get("accent", ""),
            args.get("opacity", 1.0),
        )
        return {
            "background": list(palette.background),
            "border": list(palette.border),
            "text": list(palette.text),
            "text_dim": list(palette.text_dim),
            "accent": list(palette.accent),
            "accent_alt": list(palette.accent_alt),
            "recording": list(palette.recording),
            "paused": list(palette.paused),
            "processing": list(palette.processing),
            "error": list(palette.error),
            "success": list(palette.success),
            "bar_left": list(palette.bar_left),
            "bar_right": list(palette.bar_right),
            "shadow": list(palette.shadow),
        }

    if op == "hud.state":
        from voicetype.ui.hud import hud_label

        return hud_label(_hud_state(args.get("state", "")))

    if op == "hud.color":
        from voicetype.ui.hud import hud_color
        from voicetype.ui.theme import resolve_palette

        return list(hud_color(resolve_palette("nocturne"), _hud_state(args.get("state", ""))))

    if op == "hud.inner_surface":
        from voicetype.ui.hud import inner_surface
        from voicetype.ui.theme import resolve_palette

        return list(inner_surface(resolve_palette("nocturne")))

    if op == "hud.font_sizes":
        from voicetype.ui.hud import hud_font_sizes

        return list(hud_font_sizes(float(args.get("configured", 0.0)), float(args.get("system_size", 0.0))))

    if op == "hud.layout":
        from voicetype.ui.hud import (
            HudContent,
            HudMeasures,
            HudMetrics,
            hud_layout,
        )

        content = HudContent(
            state=_hud_state(args.get("state", "")),
            primary=args.get("primary", ""),
            secondary=args.get("secondary", ""),
            language=args.get("language", ""),
            label=args.get("label", ""),
        )
        measures = HudMeasures(
            status_width=float(args.get("status_width", 0.0)),
            status_height=float(args.get("status_height", 0.0)),
            language_width=float(args.get("language_width", 0.0)),
        )
        frame = hud_layout(
            content,
            measures,
            HudMetrics(),
            width=float(args.get("width", 0.0)),
            height=float(args.get("height", 0.0)),
            line_height=float(args.get("line_height", 0.0)),
        )
        return {
            "width": frame.width,
            "height": frame.height,
            "status_y": frame.status_y,
            "status_height": frame.status_height,
            "dot_center": list(frame.dot_center),
            "label_x": frame.label_x,
            "label_y": frame.label_y,
            "language": list(frame.language),
            "text_box": list(frame.text_box),
            "wave": list(frame.wave),
            "has_wave": frame.has_wave,
        }

    if op == "hud.resample":
        from voicetype.ui.hud import _resample

        return _resample([float(v) for v in args.get("values", [])], int(args.get("count", 0)))

    if op == "hud.ticker":
        from voicetype.ui.hud import HudMetrics, TextTicker

        ticker = TextTicker(HudMetrics(), clock=lambda: 0.0)
        out = []
        for step in args.get("steps", []):
            action = step.get("action")
            if action == "set":
                out.append(
                    {
                        "changed": ticker.set(
                            step.get("primary", ""),
                            step.get("secondary", ""),
                            bool(step.get("instant", False)),
                            bool(step.get("live", False)),
                        )
                    }
                )
            elif action == "advance":
                ticker.advance(float(step.get("dt", 0.0)))
                out.append({})
            elif action == "set_roll":
                ticker.set_roll(float(step.get("distance", 0.0)))
                out.append({})
            elif action == "set_overflow":
                ticker.set_overflow(float(step.get("overflow", 0.0)))
                out.append({})
            else:
                out.append({})
            out.append(
                {
                    "current": ticker.current[0],
                    "previous": ticker.previous[0] if ticker.previous else None,
                    "progress": ticker.progress,
                    "scroll": ticker.scroll,
                    "previous_scroll": ticker.previous_scroll,
                    "roll": ticker.roll,
                }
            )
        return out

    if op == "hud.waveform":
        from voicetype.ui.hud import HudMetrics, Waveform

        waveform = Waveform(HudMetrics(), clock=lambda: 0.0)
        out = []
        for step in args.get("steps", []):
            waveform.update(
                _hud_state(step.get("state", "")),
                float(step.get("level", 0.0)),
                [float(v) for v in step.get("history", [])],
                step.get("dt"),
            )
            out.append(list(waveform.heights))
        return out

    if op == "translate.resolve_service_language":
        from voicetype.translate import resolve_service_language

        return resolve_service_language(
            args.get("value", ""),
            path=args.get("path", "translate.language"),
            allow_auto=bool(args.get("allow_auto", False)),
        )

    if op == "translate.service_language_label":
        from voicetype.translate import service_language_label

        return service_language_label(args.get("code", ""))

    if op == "translate.resolve_language":
        from voicetype.translate import resolve_language

        return resolve_language(
            args.get("value", ""),
            path=args.get("path", "translate.language"),
            allow_auto=bool(args.get("allow_auto", False)),
        )

    if op == "translate.language_label":
        from voicetype.translate import language_label

        return language_label(args.get("code", ""))

    if op == "translate.with_fallback":
        from voicetype.translate import translate_with_fallback

        failing = set(args.get("failing_services", []))

        def call(text, translator, from_language, to_language, timeout, proxies=None):
            if translator in failing:
                raise RuntimeError(f"the '{translator}' service is blocked")
            return f"translated by {translator}"

        return translate_with_fallback(
            args.get("text", ""),
            args.get("from", "fa"),
            args.get("to", "en"),
            services=args.get("services", ["google", "bing", "yandex", "alibaba"]),
            timeout=float(args.get("timeout", 15.0)),
            translate=call,
        )

    if op == "stt.split_pcm":
        from voicetype.stt.chunking import split_pcm

        pcm = bytes.fromhex(args.get("pcm_hex", ""))
        return [chunk.hex() for chunk in split_pcm(pcm, float(args.get("max_seconds", 50.0)))]

    if op == "stt.classify":
        import socket
        import urllib.error

        from voicetype.stt.google_free import classify_exception

        status = args.get("status")
        message = args.get("message", "")
        kind = args.get("kind", "")
        if kind == "unknown_value":
            error = classify_exception(
                type("UnknownValueError", (Exception,), {})("no words")
            )
        elif kind == "http":
            error = classify_exception(
                urllib.error.HTTPError("http://x", int(status or 0), "e", {}, None)
            )
        elif kind == "url_error":
            error = classify_exception(urllib.error.URLError(message))
        elif kind == "timeout":
            error = classify_exception(socket.timeout(message))
        elif kind == "connection":
            error = classify_exception(ConnectionError(message))
        elif kind == "os_error":
            error = classify_exception(OSError(message))
        elif kind == "request":
            error = classify_exception(
                type("RequestError", (Exception,), {})("request failed: " + message)
            )
        else:
            error = classify_exception(RuntimeError(message))
        kinds = {
            "STTNetworkError": "network",
            "STTRateLimitError": "rate_limit",
            "STTUnintelligibleError": "unintelligible",
            "STTUnavailableError": "unavailable",
            "STTCancelled": "cancelled",
            "STTError": "other",
        }
        return {
            "kind": kinds.get(type(error).__name__, "other"),
            "user_message": error.user_message,
            "notify": error.notify,
        }

    if op == "cli.parse_args":
        from voicetype.cli import build_parser

        parser = build_parser()
        try:
            namespace = parser.parse_args(args.get("argv", []))
        except SystemExit:
            raise RuntimeError("invalid arguments")
        return {
            "cmd": namespace.cmd,
            "name": getattr(namespace, "name", None),
            "text": getattr(namespace, "text", None),
            "action": getattr(namespace, "action", None),
            "repair": bool(getattr(namespace, "repair", False)),
            "sha256": getattr(namespace, "sha256", None),
            "url": getattr(namespace, "url", None),
            "proxy": getattr(namespace, "proxy", None),
        }

    if op == "doctor.check_line":
        from voicetype.doctor import Check

        check = Check(
            name=args.get("name", ""),
            ok=bool(args.get("ok", False)),
            detail=args.get("detail", ""),
            required=bool(args.get("required", True)),
        )
        return check.line()

    raise KeyError(op)


def _hud_state(name):
    from voicetype.ui.hud import HudState

    return {
        "listening": HudState.LISTENING,
        "transcribing": HudState.TRANSCRIBING,
        "translating": HudState.TRANSLATING,
        "translated": HudState.TRANSLATED,
        "done": HudState.DONE,
        "error": HudState.ERROR,
        "notice": HudState.NOTICE,
    }.get(name, HudState.READY)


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
