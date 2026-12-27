"""Replay actual clang inputs and charge only non-overlapping intervals to functions.
Passes on the whole module are left unassigned. Inlined bodies count at their caller.
"""
from collections import Counter
import json
import os
from pathlib import Path
import re
import statistics
import subprocess
import sys


def module(name):
    if name.startswith("_V3stdP"):
        rest = name[6:]
        parts = []
        while m := re.match(r"P(\d+)", rest):
            end = m.end() + int(m[1])
            parts.append(rest[m.end():end].replace("__", "_"))
            rest = rest[end:]
        return "/".join(parts)
    if name.startswith("_G"):
        return "glue"
    return "program/other"


def profile(path):
    args = path.with_suffix(".args").read_text().split()
    if "-Wno-override-module" not in args:
        return Counter()
    trace = path.with_suffix(".json")
    with path.open("rb") as src:
        subprocess.run(["timeout", "180", os.environ["VELT_ZIG"], "clang", *args,
                        "-ftime-trace=" + str(trace), "-ftime-trace-granularity=0"],
                       stdin=src, stdout=subprocess.DEVNULL, check=True)
    data = json.loads(trace.read_bytes())["traceEvents"]
    functions = set(re.findall(r'^define [^@\n]+@"?([^"(]+)', path.read_text(), re.M))
    total = max(d["dur"] for d in data if d.get("ph") == "X")
    spans = []
    for d in data:
        if d.get("ph") != "X" or not d["dur"]:
            continue
        name = d.get("args", {}).get("detail", "")
        if name in functions:
            spans.append((d["ts"], d["ts"] + d["dur"], module(name)))
    # Inner passes first on a shared end time. Sweep boundaries to avoid counting a pass twice.
    events = []
    for i, (start, end, name) in enumerate(spans):
        events.extend([(start, 1, -end, i), (end, 0, 0, i)])
    active = {}
    prev = 0
    sums = Counter()
    for t, add, _, i in sorted(events):
        if active:
            sums[next(reversed(active.values()))] += t - prev
        if add:
            active[i] = spans[i][2]
        else:
            del active[i]
        prev = t
    sums["whole module/unassigned"] = total - sum(sums.values())
    return sums


for directory in sys.argv[1:]:
    rounds = [sum((profile(src) for src in Path(directory).glob("*.ll")), Counter())
              for _ in range(3)]
    result = Counter({m: statistics.median(row[m] for row in rounds) / 1000 for m in rounds[0]})
    for key, ms in result.most_common():
        print(directory, key, round(ms, 2))
