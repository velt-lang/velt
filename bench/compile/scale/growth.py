#!/usr/bin/env python3
"""growth.py: does a line of a large program cost `velt check` more than a line of a small one?

    growth.py [--velt PATH] [--sizes 5000,15000,25000] [--limit 1.12] [--out DIR] [--values FILE]

Runs `velt check` of the generated application (app.py) at three sizes under cachegrind, which
counts instructions exactly, and compares what a line added between the first two sizes costs with
one added between the last two. In a check whose cost is linear they cost the same. Work that is
done over the whole program for each of its functions costs a line more the more lines there are:
#6982 walked every module at each call of a `toString`, which took a check of 100,000 lines from
156,000 to 463,000 instructions per line and one of 10,000 only from 266,000 to 320,000. Every
merge runs this; the yardstick (yardstick.py), which has the budgets, runs 100,000 lines at night.

It compares the lines added, not all of them: what std costs is the same at every size, and spread
over a small program it hides the growth. Nothing here is a budget: no number depends on the
machine, the profile velt was built with or how dear a line is.

Exits 1 when a line of the last step costs more than `--limit` times one of the first. `--values`
(JSON: [[lines, instructions], ...]) judges a saved measurement. Linux only when it measures;
needs python3 and valgrind."""
import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
# No __pycache__ left in the checkout by the import.
sys.dont_write_bytecode = True
import yardstick  # noqa: E402

SIZES = "5000,15000,25000"
LIMIT = 1.12


def steps(points):
    """(from, to, instructions per added line) between the measured sizes, in order."""
    points = sorted(points)
    if len(points) != 3 or len({n for n, _ in points}) != 3:
        sys.exit(f"three sizes that differ, not {[n for n, _ in points]}")
    return [(a, b, (y - x) / (b - a)) for (a, x), (b, y) in zip(points, points[1:])]


def judge(points, limit):
    """The report on `points` ([(lines, instructions)]), and whether the growth is over `limit`."""
    text = [f"velt check, {n:,} lines: {i / 1e6:,.0f} M instructions, {i / n:,.0f} per line"
            for n, i in sorted(points)]
    (a, b, first), (c, d, last) = steps(points)
    if first <= 0:
        sys.exit("\n".join(text + ["the lines of the first step cost nothing: measured wrongly"]))
    ratio = last / first
    text.append(f"a line added from {a:,} to {b:,} costs {first:,.0f}, from {c:,} to {d:,} "
                f"{last:,.0f}: {ratio:.3f} times (limit {limit:g})")
    over = ratio > limit
    if over:
        text.append("The check does work that grows faster than the program. VELT_SEMA_TIMINGS=1 "
                    "names the pass, callgrind at two sizes the function.")
    return "\n".join(text), over


def measure(velt, sizes, out):
    """[(lines, instructions)] of `velt check` at each of `sizes`."""
    if shutil.which("valgrind") is None:
        sys.exit("measuring needs valgrind (and Linux); --values judges a saved measurement")
    home = os.path.join(out, "home")
    os.makedirs(home, exist_ok=True)
    env = yardstick.env_for(home, cache=True)
    programs = []
    for n in sizes:
        src = os.path.join(out, f"app-{n}")
        said = subprocess.check_output([sys.executable, os.path.join(HERE, "app.py"), str(n), src],
                                       text=True)
        programs.append((int(re.search(r"(\d+) lines", said).group(1)), src))

    def check(src, tool, name):
        log = os.path.join(src, f"{name}.err")
        with open(log, "w") as err:
            rc = subprocess.run([*tool, velt, "check", "main.velt"], cwd=src, env=env,
                                stdout=err, stderr=err).returncode
        if rc != 0:
            sys.exit(f"velt check of {src} failed ({rc}):\n"
                     + open(log, errors="replace").read()[-3000:])

    # What the first run of a VELT_HOME makes once (the generators' host) is none of the count.
    check(programs[0][1], [], "first")

    def count(program):
        lines, src = program
        file = os.path.join(src, "cachegrind.out")
        check(src, ["valgrind", "--tool=cachegrind", "--cache-sim=no",
                    f"--cachegrind-out-file={file}"], "counted")
        with open(file, errors="replace") as f:
            total = next(line for line in f if line.startswith("summary:"))
        return lines, int(total.split()[1].replace(",", ""))

    with ThreadPoolExecutor(len(programs)) as pool:
        return list(pool.map(count, programs))


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--velt", default=os.path.join(yardstick.ROOT, "target", "debug", "velt"))
    ap.add_argument("--sizes", default=SIZES)
    ap.add_argument("--limit", type=float, default=LIMIT)
    ap.add_argument("--out")
    ap.add_argument("--values")
    a = ap.parse_args()
    if a.values:
        with open(a.values) as f:
            points = [(int(n), int(i)) for n, i in json.load(f)]
    else:
        sizes = [int(n) for n in a.sizes.split(",")]
        with tempfile.TemporaryDirectory(prefix="velt-growth-") as tmp:
            points = measure(os.path.abspath(a.velt), sizes, os.path.abspath(a.out or tmp))
    text, over = judge(points, a.limit)
    print(text)
    if over:
        sys.exit(1)


if __name__ == "__main__":
    main()
