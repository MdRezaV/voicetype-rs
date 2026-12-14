#!/usr/bin/env python3
"""Where the Python original of VoiceType lives.

This port is verified against the original, so the tools that need it have to
find it.  The order is:

1. `$VOICETYPE_PYTHON_ROOT` — the explicit answer;
2. a checkout of the original next to this repository (`../voicetype`);
3. the path this port was developed on.

Nothing here reaches the network and nothing is installed: the original is
plain Python and is imported as it is.
"""

from __future__ import annotations

import os
from pathlib import Path

# The path this port was developed on, kept as the last resort.
DEFAULT_ROOT = "/mnt/127/Projects/voicetype"

# The upstream repository of the original.
UPSTREAM_URL = "https://github.com/isalehgholami/voicetype"


def is_original(path: Path) -> bool:
    """Whether the directory holds the original package."""
    return (path / "voicetype" / "__init__.py").exists()


def find_original_root() -> str:
    """The directory to import the original from."""
    env = os.environ.get("VOICETYPE_PYTHON_ROOT")
    if env:
        return env

    here = Path(__file__).resolve().parent.parent
    for candidate in (here.parent / "voicetype", here / "voicetype-python"):
        if is_original(candidate):
            return str(candidate)

    return DEFAULT_ROOT


def require_original_root() -> str:
    """The directory of the original, or an error that says where to get it."""
    root = find_original_root()
    if not is_original(Path(root)):
        raise SystemExit(
            f"the Python original was not found at {root}\n"
            f"clone it and point VOICETYPE_PYTHON_ROOT at it:\n"
            f"    git clone {UPSTREAM_URL}\n"
            f"    export VOICETYPE_PYTHON_ROOT=/path/to/voicetype"
        )
    return root
