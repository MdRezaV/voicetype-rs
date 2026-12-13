#!/usr/bin/env python3
"""Generate the input corpus of the differential harness.

The corpus is a plain JSONL file: one `{"op": ..., "args": {...}}` per line.
"""

from __future__ import annotations

import itertools
import json
import random
import sys

PERSIAN = [
    "سلام دنیا",
    "من با پایتون کار می کنم",
    "کتاب ها را خوانده ام",
    "بزرگ ترین مشکل این است",
    "من ها",
    "تو ها",
    "آن ها",
    "می شود",
    "نمی روم",
    "می آید",
    "شما هایی",
    "آنها تر",
    "کتاب هایی خوب",
    "دست ها",
    "در ها",
    "ها",
    "می",
    "می ",
    "سلام، حال شما چطور است؟",
    "امروز هوا خیلی خوب است؛ فردا می‌روم.",
    "من از Python برای نوشتن برنامه استفاده می‌کنم.",
    "کد را روی GitHub بارگذاری کردم.",
    "این پروژه با Qt نوشته شده است.",
    "لطفاً فایل JSON را برایم بفرست.",
    "مدل Whisper دقت بهتری دارد.",
    "لینوکس و ویندوز و مک",
    "سلام دنیا ۱۲۳",
    "۱۲۳ سلام",
    "قیمت این کالا چند تومان است؟",
]

ENGLISH = [
    "hello world",
    "Hello, World!",
    "the quick brown fox",
    "Python and Linux and GitHub",
    "pythonic",
    "Git",
    "GitHub",
    "githUb",
    "123",
    "",
    "   ",
    "a",
    "...",
    "test 123,456",
    "Wi-Fi",
    "wi-fi",
]

JUNK = [
    "Thanks for watching",
    "thank you for watching",
    "You",
    "[Music]",
    "(music)",
    "ممنون که تماشا کردید",
    "موسیقی",
    "abcabcabcabcabcabc",
    "abcabcabcabcabc",
    "a a a a a a",
    "thanks thanks thanks thanks thanks thanks",
    "_",
    "!!!",
    "‌",
    "   \n  ",
]

MIXED = PERSIAN + ENGLISH + JUNK + [
    "سلام Hello 123",
    "۱۲۳ abc",
    "e\u0301cole",
    "ﬀ ligature",
    "İstanbul",
    "ǅungla",
    "zero width",
    "emoji 🎤 test",
    "tab\tseparated",
    "new\nline",
]

PROXY = [
    "",
    "   ",
    "http://host:8080",
    "https://host",
    "socks5://user:pass@host:1080",
    "socks5h://host",
    "socks4://host",
    "host:3128",
    "http://HOST.example:8080",
    "http://[::1]:8080",
    "ftp://host",
    "http://host/path",
    "http://host:99999",
    "http://host:abc",
    "http://",
    "://host",
    "socks5://user:p%40ss@host:1080",
    "HTTP://Host:80",
]

CONFIGS = [
    'log_level = "INFO"\n',
    'log_level = "DEBUG"\n',
    'log_level = "NOPE"\n',
    'notify_errors = false\n',
    'notify_errors = "yes"\n',
    '[hotkey]\ncombo = "ctrl+shift+v"\n',
    '[hotkey]\ncombo = ""\n',
    '[hotkey]\ntoggle_mode = "hold"\n',
    '[hotkey]\ntoggle_mode = "nope"\n',
    '[hotkey]\nunknown = 1\n',
    '[hotkey]\ncombo = 5\n',
    '[stt]\nprovider = "vosk"\n',
    '[stt]\nprovider = "nope"\n',
    '[stt]\nfallback_after = 0\n',
    '[stt]\nfallback_after = 100\n',
    '[stt]\nfallback_provider = ""\n',
    '[stt]\nfallback_provider = "nope"\n',
    '[stt]\nsilence_threshold_seconds = 0.1\n',
    '[stt]\nsilence_threshold_seconds = 100.0\n',
    '[stt]\ntimeout_seconds = 5\n',
    '[stt]\nstreaming = false\n',
    '[stt]\nstream_pause_seconds = 0.1\n',
    '[stt.vosk]\nmodel_path = "/tmp/model"\n',
    '[stt.whisper]\nmodel = "large-v3"\n',
    '[stt.whisper]\nmodel = "huge"\n',
    '[stt.whisper]\ndevice = "cuda"\n',
    '[stt.whisper]\ndevice = "gpu"\n',
    '[stt.google_cloud]\nkeyfile = "/tmp/key.json"\n',
    '[audio]\nblocksize = 100\n',
    '[audio]\nblocksize = 16000\n',
    '[audio]\nbackend = "pipewire"\n',
    '[audio]\nbackend = "nope"\n',
    '[audio]\nmax_buffer_seconds = 1.0\n',
    '[overlay]\ntheme = "dracula"\n',
    '[overlay]\ntheme = "DRACULA"\n',
    '[overlay]\ntheme = "dark"\n',
    '[overlay]\ntheme = "nope"\n',
    '[overlay]\ntheme = "./missing.css"\n',
    '[overlay]\naccent = "#7aa2f7"\n',
    '[overlay]\naccent = "#zzz"\n',
    '[overlay]\naccent = ""\n',
    '[overlay]\nopacity = 1.5\n',
    '[overlay]\nopacity = 0\n',
    '[overlay]\nwidth = 100\n',
    '[overlay]\nheight = 1000\n',
    '[overlay]\ntranscript_words = 0\n',
    '[overlay]\nfont_size = 100.0\n',
    '[overlay]\nfade_ms = 5000\n',
    '[overlay]\nposition = "middle"\n',
    '[overlay]\nanchor_horizontal = "middle"\n',
    '[overlay]\nstyle = "pill"\n',
    '[overlay]\nsounds = true\n',
    '[injector]\nbackend = "wtype"\n',
    '[injector]\nbackend = "nope"\n',
    '[injector]\ntyping_delay_ms = 100\n',
    '[injector]\npaste_shortcut = "ctrl+shift+v"\n',
    '[injector]\nrestore_clipboard = false\n',
    '[network]\nproxy = "http://p:8080"\n',
    '[network]\nproxy = "nope://x"\n',
    '[network]\nno_proxy = "example.com"\n',
    '[postprocess]\ndigits = "latin"\n',
    '[postprocess]\ndigits = "persian"\n',
    '[postprocess]\ndigits = "nope"\n',
    '[postprocess]\ncapitalize_first = false\n',
    '[postprocess]\nauto_punctuate = false\n',
    '[postprocess]\nvoice_commands = true\n',
    '[postprocess.custom_replacements]\n"می شود" = "می‌شود"\n',
    '[postprocess.custom_replacements]\n"x" = 5\n',
    '[postprocess.custom_replacements]\n"a" = "b"\n"c" = "d"\n',
    '[translate]\nenabled = true\nlanguage = "en"\n',
    '[translate]\nlanguage = "English"\n',
    '[translate]\nlanguage = ""\n',
    '[translate]\nlanguage = "123"\n',
    '[translate]\nbackend = "services"\n',
    '[translate]\nbackend = "nope"\n',
    '[translate]\ntimeout_seconds = 0.5\n',
    'unknown_key = 1\n',
    '[unknown_table]\nx = 1\n',
    'hotkey = 5\n',
    '[hotkey]\nextra_stops = ["esc", "f1"]\n',
    '[hotkey]\nextra_stops = "esc"\n',
    '[hotkey]\nextra_stops = [1]\n',
]

POSTPROCESS_CFGS = [
    {},
    {"capitalize_first": False},
    {"auto_punctuate": False},
    {"normalize_zwnj": False},
    {"digits": "latin"},
    {"digits": "persian"},
    {"persian_punctuation": False},
    {"english_terms": False},
    {"filter_hallucinations": False},
    {"voice_commands": True},
    {"custom_replacements": [["می شود", "می‌شود"]]},
    {
        "capitalize_first": False,
        "auto_punctuate": False,
        "normalize_zwnj": False,
        "english_terms": False,
        "filter_hallucinations": False,
    },
]


def main() -> int:
    cases = []
    for text in MIXED:
        cases.append({"op": "postprocess.normalize_zwnj", "args": {"text": text}})
        cases.append({"op": "postprocess.persian_punctuation", "args": {"text": text}})
        cases.append({"op": "postprocess.has_persian", "args": {"text": text}})
        cases.append({"op": "postprocess.is_hallucination", "args": {"text": text}})
        cases.append({"op": "postprocess.apply_terms", "args": {"text": text}})
        cases.append({"op": "postprocess.match_command", "args": {"text": text}})
        cases.append({"op": "postprocess.capitalize_first", "args": {"text": text}})
        cases.append({"op": "postprocess.auto_punctuate", "args": {"text": text}})
        cases.append({"op": "text.base_direction", "args": {"text": text}})
        cases.append({"op": "text.first_strong_direction", "args": {"text": text}})
        cases.append({"op": "text.is_rtl", "args": {"text": text}})
        cases.append({"op": "text.word_direction", "args": {"word": text}})
        cases.append({"op": "metrics.normalize", "args": {"text": text}})
        for hyp in MIXED[:20]:
            cases.append(
                {"op": "metrics.wer", "args": {"ref": text, "hyp": hyp}}
            )
            cases.append(
                {"op": "metrics.cer", "args": {"ref": text, "hyp": hyp}}
            )
        for cfg in POSTPROCESS_CFGS:
            cases.append(
                {"op": "postprocess.pipeline", "args": {"text": text, "cfg": cfg}}
            )
    for text in PERSIAN + ENGLISH:
        for target in ("keep", "latin", "persian"):
            cases.append(
                {"op": "postprocess.convert_digits", "args": {"text": text, "target": target}}
            )
    for proxy in PROXY:
        cases.append({"op": "network.parse_proxy", "args": {"text": proxy}})
    for pattern in ["", "a,b", "localhost,127.0.0.1,::1", " * ", ".example.com,foo"]:
        cases.append({"op": "network.split_no_proxy", "args": {"text": pattern}})
    hosts = ["example.com", "a.example.com", "localhost", "127.0.0.1", "EXAMPLE.COM", "example.org"]
    for host, pattern in itertools.product(hosts, ["", "example.com", ".example.com", "*", "localhost"]):
        cases.append(
            {
                "op": "network.bypass",
                "args": {"host": host, "patterns": pattern.split(",") if pattern else []},
            }
        )
    for toml in CONFIGS:
        cases.append({"op": "config.parse", "args": {"toml": toml}})
    for text in MIXED:
        for strip in (False, True):
            cases.append({"op": "injector.sanitize", "args": {"text": text, "strip": strip}})
    envs = [
        {},
        {"XDG_SESSION_TYPE": "wayland"},
        {"XDG_SESSION_TYPE": "X11"},
        {"XDG_SESSION_TYPE": "tty", "WAYLAND_DISPLAY": "wayland-0"},
        {"DISPLAY": ":0"},
        {"WAYLAND_DISPLAY": "wayland-0", "DISPLAY": ":0"},
    ]
    for env in envs:
        cases.append({"op": "injector.detect_session", "args": {"env": env}})
    tool_sets = [
        {},
        {"wl_copy": True, "ydotool": True},
        {"wtype": True},
        {"ydotool": True},
        {"xdotool": True, "xclip": True},
        {"xdotool": True},
        {"xclip": True},
        {"kdotool": True},
    ]
    for session in ("wayland", "x11", "unknown"):
        for tools in tool_sets:
            for requested in ("auto", "paste", "wtype", "ydotool", "xdotool"):
                cases.append(
                    {
                        "op": "injector.choose_backend",
                        "args": {**tools, "session": session, "requested": requested},
                    }
                )
    for pairs in ([["a", "b"]], [["re:\\d+", "[\\1]"]], [["re:(a+)+", "x"]], []):
        cases.append({"op": "postprocess.compile_replacements", "args": {"pairs": pairs}})

    for timeout in (0.3, 1.0, 3.0):
        for levels in (
            [0.001] * 6 + [0.5, 0.0, 0.0, 0.0, 0.0],
            [0.001] * 6 + [0.5] * 3,
            [0.0] * 10,
            [0.5] * 10,
        ):
            cases.append(
                {
                    "op": "silence.detect",
                    "args": {"timeout_seconds": timeout, "levels": levels},
                }
            )
    for chunks in (
        [[0.5, 1600]],
        [[0.5, 800], [0.5, 800]],
        [[0.1, 100], [0.2, 2000]],
        [[0.5, 5000]],
    ):
        cases.append(
            {"op": "silence.accumulator", "args": {"samples_per_tick": 1600, "chunks": chunks}}
        )
    for line in ("toggle", "TOGGLE", "status\n", "profile", "profile work", "profile bad arg", "nope", ""):
        cases.append({"op": "control.parse_command", "args": {"line": line}})
    for text in ("super+alt+v", "ctrl+shift+v", "hyper+v", "ctrl", "", "esc", "space"):
        cases.append({"op": "hotkey.parse_combo", "args": {"text": text}})
    cases.append(
        {
            "op": "hotkey.tracker",
            "args": {
                "combo": "ctrl+v",
                "events": [
                    ["KEY_LEFTCTRL", True],
                    ["KEY_V", True],
                    ["KEY_LEFTCTRL", False],
                    ["KEY_V", False],
                ],
            },
        }
    )
    for name in ("nocturne", "dracula", "DRACULA", "dark", "light", "nope", "", "tokyo-night-light"):
        cases.append({"op": "theme.resolve_palette", "args": {"name": name}})
    cases.append({"op": "theme.palette_names", "args": {}})
    for value in ("#7aa2f7", "#fff", "#7aa2f77", "7aa2f7", "nope", "#12345"):
        cases.append({"op": "theme.hex_to_rgba", "args": {"value": value}})
    cases.append(
        {
            "op": "theme.parse_css_colors",
            "args": {
                "content": "@define-color background-color #1a1b26;\n"
                "@define-color accent-color #7aa2f7;\n"
                "@define-color broken-color #zzz;\n"
            },
        }
    )
    for fn in ("clamp", "lerp", "ease_out_cubic", "ease_in_out", "ease_out_quad", "ease_out_back", "progress"):
        for value in (-1.0, 0.0, 0.25, 0.5, 1.0, 2.0):
            cases.append(
                {
                    "op": "ui.easing",
                    "args": {
                        "fn": fn,
                        "value": value,
                        "min": 0.0,
                        "max": 1.0,
                        "a": 0.25,
                        "b": 0.75,
                        "duration": 0.2,
                        "delay": 0.05,
                    },
                }
            )
    for peaks in ([0.5, 0.1, 0.01], [0.001] * 5, [1.0, 0.9, 0.01, 0.02]):
        cases.append(
            {"op": "ui.auto_gain", "args": {"min_gain": 1.0, "noise_floor": 0.01, "peaks": peaks}}
        )
    cases.append({"op": "ui.fade", "args": {"duration_ms": 140, "steps": 6}})
    cases.append({"op": "ui.fade", "args": {"duration_ms": 0, "steps": 3}})
    cases.append(
        {
            "op": "ui.transcript_frame",
            "args": {
                "texts": ["hello world", "hello transcript", "سلام دنیا"],
                "times": [0.0, 0.1, 0.3],
                "cfg": {"word_limit": 4, "idle_timeout_seconds": 1.4},
            },
        }
    )
    cases.append(
        {
            "op": "sounds.render_wav",
            "args": {"frequency": 600.0, "durations_ms": [150], "gap_ms": 0},
        }
    )
    cases.append(
        {
            "op": "sounds.render_wav",
            "args": {"frequency": 400.0, "durations_ms": [145, 190], "gap_ms": 5},
        }
    )
    cases.append({"op": "models.list", "args": {}})
    cases.append({"op": "config.sample", "args": {}})

    for position in ("top", "center", "bottom", "nonsense", "", "TOP"):
        for horizontal in ("left", "center", "right", "nonsense", ""):
            for offset_x, offset_y in ((0, 12), (-5, -12), (30, 0)):
                cases.append(
                    {
                        "op": "overlay.resolve_anchors",
                        "args": {
                            "position": position,
                            "anchor_horizontal": horizontal,
                            "offset_x": offset_x,
                            "offset_y": offset_y,
                        },
                    }
                )
    for mode in (
        "listening",
        "processing",
        "translating",
        "success",
        "error",
        "warning",
        "hidden",
        "nonsense",
        "",
    ):
        cases.append({"op": "overlay.status_text_for", "args": {"mode": mode}})
        for previous in ("listening", "hidden", "error", ""):
            cases.append(
                {
                    "op": "overlay.mode_sound",
                    "args": {"previous": previous, "mode": mode},
                }
            )
    for enabled in (True, False):
        for level in (0.0, 0.5, 1.0):
            cases.append(
                {
                    "op": "overlay.meter_audio",
                    "args": {
                        "enabled": enabled,
                        "level": level,
                        "samples": [0.1, 0.4, 0.9],
                    },
                }
            )
    for current, target, factor in (
        (0.0, 1.0, 0.35),
        (1.0, 0.0, 0.35),
        (0.5, 0.5, 0.35),
        (0.0, 1.0, 1.0),
        (0.25, 0.75, 0.0),
    ):
        cases.append(
            {
                "op": "overlay.smooth",
                "args": {"current": current, "target": target, "factor": factor},
            }
        )
    for accent in ("", "#ff8800", "ff8800", "not a colour", "  #123456  "):
        for theme_name in ("nocturne", "nord"):
            cases.append(
                {
                    "op": "overlay.resolve_accent",
                    "args": {"theme": theme_name, "accent": accent},
                }
            )
            cases.append(
                {
                    "op": "overlay.style_palette",
                    "args": {
                        "theme": theme_name,
                        "accent": accent,
                        "opacity": 0.86,
                    },
                }
            )

    for state in ("listening", "transcribing", "translating", "translated", "done", "ready", "error", "notice"):
        cases.append({"op": "hud.state", "args": {"state": state}})
        cases.append({"op": "hud.color", "args": {"state": state}})
    cases.append({"op": "hud.inner_surface", "args": {}})
    for configured, system in ((0.0, 11.0), (20.0, 11.0), (0.0, 9.0), (12.5, 14.0)):
        cases.append(
            {"op": "hud.font_sizes", "args": {"configured": configured, "system_size": system}}
        )
    for state in ("listening", "ready", "error"):
        for width, height in ((360.0, 128.0), (360.0, 10.0), (100.0, 128.0)):
            cases.append(
                {
                    "op": "hud.layout",
                    "args": {
                        "state": state,
                        "primary": "سلام دنیا",
                        "secondary": "",
                        "language": "GERMAN",
                        "label": "",
                        "status_width": 60.0,
                        "status_height": 12.0,
                        "language_width": 40.0,
                        "width": width,
                        "height": height,
                        "line_height": 16.0,
                    },
                }
            )
    for values, count in (([0.0, 1.0], 5), ([0.5], 3), ([], 4), ([0.1, 0.2, 0.3, 0.4], 2)):
        cases.append({"op": "hud.resample", "args": {"values": values, "count": count}})
    cases.append(
        {
            "op": "hud.ticker",
            "args": {
                "steps": [
                    {"action": "set", "primary": "hello", "instant": False, "live": False},
                    {"action": "advance", "dt": 0.05},
                    {"action": "set_roll", "distance": 30.0},
                    {"action": "set_overflow", "overflow": 20.0},
                    {"action": "advance", "dt": 0.5},
                    {"action": "set", "primary": "hello world", "instant": False, "live": True},
                    {"action": "advance", "dt": 0.2},
                    {"action": "set", "primary": "hello world", "instant": True, "live": False},
                ]
            },
        }
    )
    cases.append(
        {
            "op": "hud.waveform",
            "args": {
                "steps": [
                    {"state": "listening", "level": 0.5, "history": [0.5, 0.2, 0.8], "dt": 0.05},
                    {"state": "listening", "level": 0.1, "history": [], "dt": 0.05},
                    {"state": "transcribing", "level": 0.0, "history": [], "dt": 0.05},
                    {"state": "translated", "level": 0.0, "history": [], "dt": 0.05},
                    {"state": "ready", "level": 0.0, "history": [], "dt": 0.05},
                ]
            },
        }
    )
    for value, allow_auto in (
        ("en", False),
        ("English", False),
        ("en-US", False),
        ("auto", True),
        ("auto", False),
        ("", True),
        ("", False),
        ("nope", False),
        ("zh-tw", False),
        ("zh-cn", False),
    ):
        cases.append(
            {
                "op": "translate.resolve_service_language",
                "args": {"value": value, "path": "translate.language", "allow_auto": allow_auto},
            }
        )
        cases.append(
            {
                "op": "translate.resolve_language",
                "args": {"value": value, "path": "translate.language", "allow_auto": allow_auto},
            }
        )
    for code in ("en", "de", "nope", "zh-CN", ""):
        cases.append({"op": "translate.service_language_label", "args": {"code": code}})
        cases.append({"op": "translate.language_label", "args": {"code": code}})
    cases.append(
        {
            "op": "translate.with_fallback",
            "args": {
                "text": "سلام",
                "from": "fa",
                "to": "en",
                "services": ["google", "bing", "yandex", "alibaba"],
                "timeout": 5.0,
                "failing_services": [],
            },
        }
    )
    cases.append(
        {
            "op": "translate.with_fallback",
            "args": {
                "text": "سلام",
                "from": "fa",
                "to": "en",
                "services": ["google", "bing", "yandex", "alibaba"],
                "timeout": 5.0,
                "failing_services": ["google", "bing"],
            },
        }
    )
    cases.append(
        {
            "op": "translate.with_fallback",
            "args": {
                "text": "سلام",
                "from": "fa",
                "to": "en",
                "services": ["google", "bing", "yandex", "alibaba"],
                "timeout": 5.0,
                "failing_services": ["google", "bing", "yandex", "alibaba"],
            },
        }
    )
    import binascii
    pcm = "".join("%04x" % (i * 37 % 65536) for i in range(2000))
    for max_seconds in (50.0, 0.5, 0.1):
        cases.append(
            {"op": "stt.split_pcm", "args": {"pcm_hex": pcm, "max_seconds": max_seconds}}
        )
    for kind, status, message in (
        ("unknown_value", None, "no words"),
        ("http", 429, "rate limited"),
        ("http", 500, "server error"),
        ("http", 403, "forbidden"),
        ("url_error", None, "connection refused"),
        ("timeout", None, "timed out"),
        ("connection", None, "connection reset"),
        ("os_error", None, "no route to host"),
        ("request", None, "quota exceeded"),
        ("request", None, "429 too many requests"),
        ("request", None, "something went wrong"),
        ("other", None, "boom"),
    ):
        cases.append(
            {"op": "stt.classify", "args": {"kind": kind, "status": status, "message": message}}
        )
    for argv in (
        ["run"],
        ["toggle"],
        ["start"],
        ["stop"],
        ["cancel"],
        ["status"],
        ["reload"],
        ["quit"],
        ["profile"],
        ["profile", "work"],
        ["doctor"],
        ["net-test"],
        ["net-test", "--url", "https://example.com"],
        ["net-test", "--proxy", "http://p:8080"],
        ["config", "path"],
        ["config", "init"],
        ["config", "check"],
        ["config", "init", "--repair"],
        ["models", "list"],
        ["models", "install", "fa-small"],
        ["models", "install", "fa", "--sha256", "abc"],
        ["translate", "سلام"],
    ):
        cases.append({"op": "cli.parse_args", "args": {"argv": argv}})
    for name, ok, detail, required in (
        ("Python ≥ 3.11", True, "3.13.1", True),
        ("config valid", False, "config: 'x' is broken", True),
        ("user in group 'input'", False, "needed only for hold-mode", False),
        ("overlay", True, "", True),
    ):
        cases.append(
            {
                "op": "doctor.check_line",
                "args": {"name": name, "ok": ok, "detail": detail, "required": required},
            }
        )

    rng = random.Random(20241213)
    for _ in range(300):
        text = "".join(rng.choice("abc 123،؟\n\t") for _ in range(rng.randint(0, 20)))
        cases.append({"op": "postprocess.normalize_zwnj", "args": {"text": text}})
        cases.append({"op": "postprocess.is_hallucination", "args": {"text": text}})
        cases.append({"op": "metrics.normalize", "args": {"text": text}})

    out = sys.argv[1] if len(sys.argv) > 1 else "tools/cases.jsonl"
    with open(out, "w", encoding="utf-8") as fh:
        for case in cases:
            fh.write(json.dumps(case, ensure_ascii=False) + "\n")
    print(f"wrote {len(cases)} cases to {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
