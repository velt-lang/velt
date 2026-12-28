"""Compare directories containing calls-release and calls-debug built from calls.velt.

python3 calls.py base head > calls.tsv    # Linux with valgrind, VELT_THREADS=1
For each directory, run the chosen compiler's build --release and build
respectively. Use the same pinned zig for both. Profiles stay in each directory.
For a breakdown, build with --release -g and run cg_annotate on a cg-* profile.
With one directory only the instruction and allocation counts are collected.
With --existing, time the other regex benchmarks in base and head. Each directory
must contain the binaries named below, plus fasta.txt from fasta 100000 in base.
Run under an outer timeout to avoid rounding individual times to polling intervals.
"""
import itertools
import json
import os
from pathlib import Path
import re
import shutil
import statistics
import subprocess
import sys
import time

env = dict(os.environ, VELT_THREADS="1")
existing = sys.argv[1:2] == ["--existing"]
sides = [Path(p).resolve() for p in sys.argv[2 if existing else 1:]]
if not sides or (existing and len(sides) < 2):
    sys.exit("usage: calls.py [--existing] base [head ...]")
methods = ["exec", "match", "search", "matchG", "matchAll"]
cases = [(m, 180, "issue", "two") for m in methods]
cases += list(itertools.product(methods, [20, 180, 10000, 100000],
                                ["early", "late", "miss"], ["none", "one", "four", "named"]))


def run(cmd, stats=False, stdin=None):
    p = subprocess.run(cmd, capture_output=True, text=True, stdin=stdin, env=(
        dict(env, VELT_RC_STATS="1", VELT_DEBUG_ALLOC="1") if stats else env))
    if p.returncode or "debug-alloc:" in p.stderr:
        raise RuntimeError((cmd, p.stderr))
    return p.stdout, p.stderr


def profile(side, args, count):
    name = side / ("cg-" + "-".join(args))
    cache = name.with_suffix(".json")
    if cache.exists() and cache.stat().st_mtime_ns > max(
            (side / ("calls-" + mode)).stat().st_mtime_ns for mode in ("debug", "release")):
        saved = json.loads(cache.read_text())
        if saved[0] == count:
            return saved[1:]
    cmd = ["valgrind", "--tool=cachegrind", "--cache-sim=no",
           "--cachegrind-out-file=" + str(name), side / "calls-release", *args, str(count)]
    result, log = run(cmd)
    ir = int(re.search(r"I +refs:\s*([\d,]+)", log)[1].replace(",", ""))
    blocks = []
    for n in (1, 101):
        _, stats = run([side / "calls-debug", *args, str(n)], True)
        a, b = map(int, re.search(r"blocks=(\d+)/(\d+)", stats).groups())
        if a != b:
            raise RuntimeError(stats)
        blocks.append(a)
    values = [result, ir, (blocks[1] - blocks[0]) / 100]
    cache.write_text(json.dumps([count, *values]))
    return values


def programs(name):
    control = sides[0] / (name + "-control")
    shutil.copyfile(sides[0] / name, control)
    control.chmod(0o755)
    return [side / name for side in sides] + [control]


def clock(bins, args, stdin=None):
    times = [[] for _ in bins]
    outputs = set()
    for r in range(-1, 15):
        for j in range(len(bins)):
            k = (j + r) % len(bins)
            cmd = [bins[k], *args]
            if stdin:
                stdin.seek(0)
            start = time.perf_counter_ns()
            output, _ = run(cmd, stdin=stdin)
            elapsed = (time.perf_counter_ns() - start) / 1e6
            outputs.add(output)
            if r >= 0:
                times[k].append(elapsed)
    if len(outputs) != 1:
        raise RuntimeError(("different outputs", bins, args))
    return [round(f(values), 3) for values in times for f in (min, statistics.median)]


def measure(row, bins):
    method, width, where, groups = row
    args = list(map(str, row))
    many = method in ("matchG", "matchAll")
    scan = where != "early" or many
    n = 500 if where == "issue" and many else 5000
    if scan and width >= 10000:
        n = 3000000 // width
    data = [profile(side, args, n) for side in sides]
    if len(set(d[0] for d in data)) != 1:
        raise RuntimeError((row, data))
    if len(sides) == 1:
        print(*args, n, *data[0][1:], sep="\t", flush=True)
        return
    loops = n * (8 if scan and width >= 10000 else 12)
    counts = [v for d in data for v in d[1:]]
    print(*args, n, loops, *counts, *clock(bins, [*args, str(loops)]), sep="\t", flush=True)


names = [s.name for s in sides]
clocks = [s + "-" + k for s in names + ["control"] for k in ["best", "median"]]
if existing:
    print("program", *clocks, sep="\t")
    with (sides[0] / "fasta.txt").open("rb") as fasta:
        for name in ("redux", "literal", "units", "deep_copy", "string_methods", "in_place",
                     "long", "lines"):
            bins = programs(name)
            n = {"long": 8, "lines": 10}.get(name, 1)
            for i in range(n):
                args = [str(i)] if n > 1 else []
                times = clock(bins, args, fasta if name == "redux" else None)
                print("-".join([name, *args]), *times, sep="\t", flush=True)
else:
    counts = [s + "-" + k for s in names for k in ["Ir", "blocks"]]
    header = ["method", "width", "position", "groups", "cgN"]
    print(*header, *(counts if len(sides) == 1 else ["clockN", *counts, *clocks]), sep="\t")
    bins = programs("calls-release") if len(sides) > 1 else []
    for case in cases:
        measure(case, bins)
