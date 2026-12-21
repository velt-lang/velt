#!/usr/bin/env python3
"""The goldens that failed in the nightly's `golden-units` job, one per line as JSON.

  scripts/golden-units-failures.py LOGDIR

LOGDIR holds one log per failed shard, `units-<shard>.log` (the shard `1/8` as `1of8`, `one
context` as `one-context`): the output of `cargo test --test golden` there. The harness
(crates/veltc/tests/golden.rs) starts each failure of a golden on a line of its own,
`tests/golden/<path>.velt [mode]: ...` or `tests/golden/<path>.velt: ...`, and a golden listed
`units` in golden_known_failing.txt that passes as `tests/golden/<path>.velt passes: take it off
golden_known_failing.txt`. Each golden is printed once per shard:

  {"golden": "tests/golden/<path>.velt", "shard": "1/8", "excerpt": "<its failures>"}

the excerpt being its failures' lines (each up to the next failure's line, at most 40 lines in
all). A failed log that names no golden (a build error, a crash of the harness) is printed with
`"golden": null` and the log's last 40 lines. The nightly's `golden-units-report` job opens or
updates one issue per printed line.
"""

import json
import os
import re
import sys

EXCERPT_LINES = 40
# The nightly sets CARGO_TERM_COLOR=always: its colours are not part of a line.
ANSI = re.compile(r"\x1b\[[0-9;]*[A-Za-z]")
FAILURE = re.compile(r"^(tests[\\/]golden[\\/]\S+?\.velt)(?: \[[^\]\n]*\])?(?::| passes:) ")


def shard_name(file_name):
    stem = file_name[len("units-"):-len(".log")]
    if re.fullmatch(r"\d+of\d+", stem):
        return stem.replace("of", "/")
    return stem.replace("-", " ")


def failures(text):
    """(golden, excerpt) per golden the log names, in the order of its first failure."""
    lines = text.splitlines()
    starts = [(i, m.group(1).replace("\\", "/")) for i, l in enumerate(lines) if (m := FAILURE.match(l))]
    found = {}
    for k, (at, golden) in enumerate(starts):
        end = starts[k + 1][0] if k + 1 < len(starts) else len(lines)
        part = lines[at:end]
        # The harness's own lines after the last failure (libtest's summary) are not the golden's.
        if k + 1 == len(starts):
            for j, l in enumerate(part):
                if j > 0 and (l.startswith("note: run with") or l.startswith("failures:") or l.startswith("test result:")):
                    part = part[:j]
                    break
        while part and not part[-1].strip():
            part.pop()
        found.setdefault(golden, []).extend(part)
    return [(g, "\n".join(p[:EXCERPT_LINES])) for g, p in found.items()]


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    log_dir = sys.argv[1]
    names = sorted(n for n in os.listdir(log_dir) if n.startswith("units-") and n.endswith(".log")) if os.path.isdir(log_dir) else []
    for name in names:
        with open(os.path.join(log_dir, name), encoding="utf-8", errors="replace") as f:
            text = ANSI.sub("", f.read())
        shard = shard_name(name)
        named = failures(text)
        for golden, excerpt in named:
            print(json.dumps({"golden": golden, "shard": shard, "excerpt": excerpt}))
        if not named:
            tail = [l for l in text.splitlines()][-EXCERPT_LINES:]
            print(json.dumps({"golden": None, "shard": shard, "excerpt": "\n".join(tail)}))


if __name__ == "__main__":
    main()
