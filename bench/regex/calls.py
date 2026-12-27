"""Compare directories containing calls-release and calls-debug built from calls.velt.

python3 calls.py base head > calls.tsv    # Linux with valgrind, VELT_THREADS=1
For each directory, run the chosen compiler's build --release and build
respectively. Use the same pinned zig for both. Profiles stay in each directory.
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
sides = [Path(p).resolve() for p in sys.argv[1:]]
control = sides[0] / "calls-control"
shutil.copyfile(sides[0] / "calls-release", control)
control.chmod(0o755)
bins = [side / "calls-release" for side in sides] + [control]
methods = ["exec", "match", "search", "matchG", "matchAll"]
cases = [(m, 180, "issue", "two") for m in methods]
cases += list(itertools.product(methods, [20, 180, 10000, 100000],
                                ["early", "late", "miss"], ["none", "one", "four", "named"]))


def run(cmd, stats=False):
    p = subprocess.run(cmd, capture_output=True, text=True, env=(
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


def measure(row):
    method, width, where, groups = row
    args = list(map(str, row))
    many = method in ("matchG", "matchAll")
    scan = where != "early" or many
    n = 500 if where == "issue" and many else 5000
    if scan and width >= 10000:
        n = 3000000 // width
    data = [profile(side, args, n) for side in sides]
    assert len(set(d[0] for d in data)) == 1, (row, data)
    if len(sides) == 1:
        print(*args, n, *data[0][1:], sep="\t", flush=True)
        return
    times = [[] for _ in bins]
    loops = n * (8 if scan and width >= 10000 else 12)
    outputs = set()
    for r in range(-1, 15):
        for j in range(len(bins)):
            k = (j + r) % len(bins)
            cmd = [bins[k], *args, str(loops)]
            start = time.perf_counter_ns()
            output, _ = run(cmd)
            elapsed = (time.perf_counter_ns() - start) / 1e6
            outputs.add(output)
            if r >= 0:
                times[k].append(elapsed)
    assert len(outputs) == 1, (row, outputs)
    cells = [*args, n, loops]
    for i, (_, ir, blocks) in enumerate(data):
        cells += [ir, blocks]
    for values in times:
        cells += [round(min(values), 3), round(statistics.median(values), 3)]
    print(*cells, sep="\t", flush=True)


names = [s.name for s in sides]
print("method", "width", "position", "groups", "cgN", "clockN",
      *(s + "-" + k for s in names for k in ["Ir", "blocks"]),
      *(s + "-" + k for s in names + ["control"] for k in ["best", "median"]), sep="\t")
for case in cases:
    measure(case)
