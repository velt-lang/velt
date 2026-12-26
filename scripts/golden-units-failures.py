#!/usr/bin/env python3
"""The goldens that failed in the nightly's `golden-units` jobs, one per line as JSON.

  scripts/golden-units-failures.py LOGDIR

LOGDIR holds one log per failed shard, `units-<shard>.log` (`one context` as `one-context`,
`installed-1/2` as `installed-1of2`, a shard of every golden with its OS as `ubuntu-latest-1of4`): the output of the
golden test there. The harness
(crates/veltc/tests/golden.rs) starts each failure of a golden on a line of its own,
`tests/golden/<path>.velt [mode]: ...` or `tests/golden/<path>.velt: ...`, and a golden listed
`units` in golden_known_failing.txt that passes as `tests/golden/<path>.velt passes: take it off
golden_known_failing.txt`. Each golden is printed once per shard:

  {"golden": "tests/golden/<path>.velt", "shard": "ubuntu latest 1/4", "excerpt": "<its failures>", "passes": false}

the excerpt being its failures' lines (each up to the next failure's line, at most 15 lines a
failure and 40 in all), `passes` true when every one of them is a `passes:` line (the golden is
to come off golden_known_failing.txt rather than be fixed). A failed log that names no golden (a
build error, a crash of the harness, a leg that failed before its goldens ran) is printed with
`"golden": null` and the log's last 40 lines. The nightly's `golden-units-report` job opens or
updates one issue per printed line.
"""

import json
import os
import re
import sys

EXCERPT_LINES = 40
# A failure's own cap, so that one long stderr dump leaves room for the golden's other failures.
FAILURE_LINES = 15
# The nightly sets CARGO_TERM_COLOR=always: its colours are not part of a line.
ANSI = re.compile(r"\x1b\[[0-9;]*[A-Za-z]")
FAILURE = re.compile(r"^(tests[\\/]golden[\\/]\S+?\.velt)(?: \[[^\]\n]*\])?(:| passes:) ")


def shard_name(file_name):
    stem = file_name[len("units-"):-len(".log")]
    return re.sub(r"\b(\d+)of(\d+)$", r"\1/\2", stem.replace("-", " "))


def failures(text):
    """(golden, excerpt, passes) per golden the log names, in the order of its first failure."""
    lines = text.splitlines()
    starts = [
        (i, m.group(1).replace("\\", "/"), m.group(2) == " passes:")
        for i, l in enumerate(lines)
        if (m := FAILURE.match(l))
    ]
    found = {}
    passes = {}
    for k, (at, golden, passed) in enumerate(starts):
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
        found.setdefault(golden, []).extend(part[:FAILURE_LINES])
        passes[golden] = passes.get(golden, True) and passed
    return [(g, "\n".join(p[:EXCERPT_LINES]), passes[g]) for g, p in found.items()]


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
        for golden, excerpt, passed in named:
            print(json.dumps({"golden": golden, "shard": shard, "excerpt": excerpt, "passes": passed}))
        if not named:
            tail = text.splitlines()[-EXCERPT_LINES:]
            print(json.dumps({"golden": None, "shard": shard, "excerpt": "\n".join(tail), "passes": False}))


if __name__ == "__main__":
    main()
