#!/usr/bin/env python3
"""Run the differential harness: the Python original and the Rust port on the
same inputs, and report every difference.

Usage:  python3 tools/run_conformance.py [cases.jsonl]
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def run(cmd, stdin_data: str) -> list[dict]:
    proc = subprocess.run(
        cmd,
        input=stdin_data,
        capture_output=True,
        text=True,
        cwd=ROOT,
    )
    if proc.returncode != 0:
        print(f"command failed: {' '.join(cmd)}", file=sys.stderr)
        print(proc.stderr[-4000:], file=sys.stderr)
        sys.exit(3)
    return [json.loads(line) for line in proc.stdout.splitlines() if line.strip()]


def main() -> int:
    cases_path = sys.argv[1] if len(sys.argv) > 1 else str(ROOT / "tools" / "cases.jsonl")
    cases = Path(cases_path).read_text(encoding="utf-8")
    python = os.environ.get("VOICETYPE_PYTHON", sys.executable)
    expected = run([python, str(ROOT / "tools" / "conformance_python.py")], cases)
    actual = run(
        [str(ROOT / "target" / "debug" / "voicetype-conformance")],
        cases,
    )
    if len(expected) != len(actual):
        print(f"line count differs: python={len(expected)} rust={len(actual)}")
        return 3

    mismatches = []
    for index, (want, got) in enumerate(zip(expected, actual)):
        if want == got:
            continue
        mismatches.append((index, want, got))

    print(f"cases: {len(expected)}   matching: {len(expected) - len(mismatches)}   differing: {len(mismatches)}")
    by_op: dict[str, int] = {}
    for _, want, got in mismatches:
        op = want.get("op", "?")
        by_op[op] = by_op.get(op, 0) + 1
    if by_op:
        print("differences per op:")
        for op, count in sorted(by_op.items(), key=lambda kv: -kv[1]):
            print(f"  {op}: {count}")
    for index, want, got in mismatches[:25]:
        print("-" * 70)
        print(f"case {index}: {json.dumps(cases.splitlines()[index], ensure_ascii=False)}")
        print(f"  python: {json.dumps(want, ensure_ascii=False)[:600]}")
        print(f"  rust  : {json.dumps(got, ensure_ascii=False)[:600]}")
    return 1 if mismatches else 0


if __name__ == "__main__":
    sys.exit(main())
