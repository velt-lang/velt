#!/usr/bin/env python3
"""What `velt check` and a debug build of small programs cost after a one-line edit, by toolchain.

    bench/build/small.py count <name>=<toolchain dir>...   instructions (cachegrind), the lower of two
    bench/build/small.py time <name>=<toolchain dir>...    ms, 21 rounds in random order
    bench/build/small.py io <name>=<toolchain dir>...      Linux strace, one edit after two builds

A toolchain is what `scripts/package.sh` makes, or an installed one. Each gets a home of its own under
$WORK (default /tmp/velt-small) and `velt cache warm`; each program is built twice before what counts.
`time` measures the first toolchain a second time, as the control, and gives the median of each
round's difference to the two with its 95 % range (bootstrap): a difference counts when 0 is outside.
ONLY=order,regex and COMMANDS=build choose rows; UNITS=always or off (`VELT_UNITS`) the way.

A row says how the check went: `unit` from std's checked unit, `whole` without. Compare two rows only
where it is the same, or where the way is what is asked about.
"""
import glob
import os
import random
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
WORK = os.environ.get("WORK", "/tmp/velt-small")
SMALL = HERE + "/programs/small/"
GOLDEN = ROOT + "/tests/golden/std/promise_combinators_order"
PROGRAMS = {
    "readFile": SMALL + "read_file.velt",
    "order": GOLDEN + ".velt",
    "order_root": GOLDEN + "_root.velt",
    "wordfreq": ROOT + "/examples/wordfreq.velt",
    "regex": SMALL + "regex.velt",
    "hello": SMALL + "hello.velt",
    "plain": SMALL + "plain.velt",
}


def env(side):
    home = f"{WORK}/home-{side}"
    keep = {k: os.environ[k] for k in ("PATH", "VELT_ZIG", "SystemRoot") if k in os.environ}
    units = {"VELT_UNITS": os.environ["UNITS"]} if "UNITS" in os.environ else {}
    # A toolchain whose linker is of another build would fall back to the system's, and say nothing.
    return {**keep, **units, "HOME": home, "VELT_HOME": home + "/velt", "LANG": "C.UTF-8",
            "VELT_LINKER": "bundled"}


def edited(side, name, n):
    """The program with one line changed: before the last top-level `console.log`."""
    text = open(PROGRAMS[name]).read()
    at = text.rfind("\nconsole.log(") + 1 or text.index("console.log(")
    path = f"{WORK}/{name}-{side}.velt"
    with open(path, "w") as out:
        out.write(f'{text[:at]}console.log("edit {n:06d}"); {text[at:]}')
    return path


def run(sides, side, command, name, n, wrap=()):
    path = edited(side, name, n)
    out = ["-o", path[:-5] + ".out"] if command == "build" else []
    start = time.perf_counter()
    ran = subprocess.run([*wrap, sides[side] + "/bin/velt", command, path, *out], cwd=WORK,
                         env={**env(side), "VELT_UNITS_SAY": "1"}, capture_output=True, text=True)
    ms = (time.perf_counter() - start) * 1000
    if ran.returncode:
        sys.exit(f"{side}: velt {command} {name}: {ran.stderr[-1000:]}")
    return ms, "unit" if "unit loaded from disk" in ran.stderr else "whole"


def count(sides, side, command, name, n):
    logs = f"{WORK}/counts"
    shutil.rmtree(logs, ignore_errors=True)
    os.makedirs(logs)
    _, way = run(sides, side, command, name, n, ["valgrind", "--tool=cachegrind", "--cache-sim=no",
                 "--trace-children=yes", f"--cachegrind-out-file={logs}/%p"])
    sums = [re.search(r"^summary: (\d+)", open(f).read(), re.M) for f in glob.glob(logs + "/*")]
    return sum(int(s[1]) for s in sums) / 1e6, way


def trace(sides, side, command, name):
    """Count lookups of std files (including misses), snapshot reads and bytes read from hooks."""
    for n in range(2):
        run(sides, side, command, name, n)
    with tempfile.TemporaryDirectory(dir=WORK) as tmp:
        wrap = ["strace", "-ff", "-y", "-e", "trace=statx,pread64,read", "-o", tmp + "/log"]
        _, way = run(sides, side, command, name, 2, wrap)
        stats = reads = size = hooks = 0
        for path in glob.glob(tmp + "/log.*"):
            with open(path, errors="replace") as log:
                for line in log:
                    if line.startswith("statx(") and "/std/" in line:
                        stats += 1
                    if line.startswith(("pread64(", "read(")):
                        file = line.partition(">")[0]
                        length = re.search(r" = (\d+)$", line)
                        if length and "/std-snapshot/" in file:
                            reads += 1
                            size += int(length[1])
                        if length and "/lib/hooks/" in file:
                            hooks += int(length[1])
        print(f"{command} {name} {side} {way}: std statx {stats}, snapshot {reads} reads"
              f" ({size} bytes), shipped hooks {hooks} bytes read", flush=True)


def spread(diffs):
    medians = sorted(statistics.median(random.choices(diffs, k=len(diffs))) for _ in range(2000))
    return f"{statistics.median(diffs):+.1f} [{medians[50]:+.1f} .. {medians[1949]:+.1f}]"


def main():
    if len(sys.argv) < 3 or sys.argv[1] not in ("count", "time", "io"):
        sys.exit(__doc__)
    what = sys.argv[1]
    sides = {n: os.path.abspath(d) for n, d in (a.split("=", 1) for a in sys.argv[2:])}
    first = next(iter(sides))
    if what == "time":
        sides[first + "2"] = sides[first]
    os.makedirs(WORK, exist_ok=True)
    with open(WORK + "/a.txt", "w") as out:
        out.write("a line\nanother\n")
    for side, root in sides.items():
        if not os.path.isdir(f"{WORK}/home-{side}"):
            os.makedirs(f"{WORK}/home-{side}")
            subprocess.run([root + "/bin/velt", "cache", "warm"], env=env(side), check=True)
    names = os.environ["ONLY"].split(",") if "ONLY" in os.environ else list(PROGRAMS)
    for command in os.environ.get("COMMANDS", "build,check").split(","):
        for name in names:
            if what == "io":
                for side in sides:
                    trace(sides, side, command, name)
                continue
            rows, ways = {side: [] for side in sides}, {}
            for n in range(-2, 2 if what == "count" else 21):
                order = list(sides)
                random.shuffle(order)
                for side in order:
                    counts = what == "count" and n >= 0
                    value, ways[side] = (count if counts else run)(sides, side, command, name, n + 2)
                    if n >= 0:
                        rows[side].append(value)
            least = min if what == "count" else statistics.median
            line = " | ".join(f"{s} {least(v):.1f} {ways[s]}" for s, v in rows.items())
            base = rows[first]
            if what == "count":
                more = [f"{s} {(min(v) / min(base) - 1) * 100:+.2f} %" for s, v in rows.items() if s != first]
            else:
                again = rows.pop(first + "2")
                more = ["control " + spread([b - a for a, b in zip(base, again)])]
                both = [(a + b) / 2 for a, b in zip(base, again)]
                more += [f"{s} {spread([y - x for x, y in zip(both, v)])}" for s, v in rows.items() if s != first]
            print(f"{command:5} {name:10} {line} || {' | '.join(more)}", flush=True)


main()
