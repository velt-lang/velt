#!/usr/bin/env python3
"""The compiler's memory by stage in a first debug build (#7066): the largest resident set in each
stage, and what is still resident at its end.

    mem_stages.py --velt VELT --std DIR [--runs 3] [--cores N] [--release] [--md FILE] [--obj FILE]
                  <name>=<main.velt> ...

Every run is a first build: a fresh VELT_HOME, VELT_BUILD_CACHE=off. The stages, their times and the
resident set at their ends come from `velt build --timings`. The largest in a stage is from /proc,
read every 2 ms: a sample belongs to the stage whose time it falls in, which is off by the few ms
between stages, so a stage shorter than a few samples shows its neighbour's. The table is of the run
with the smallest peak, the times are the best of the runs. `--obj` writes the object's SHA-256 per
program, to compare two compilers. Linux only.
"""
import argparse
import hashlib
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time

RSS = re.compile(r"rss (\d+) MB")
LINE = re.compile(r"^velt: (\S.*?)\s+([0-9.]+) ms(.*)$")
STEP = re.compile(r"^velt:   (\S.*?)\s+([0-9.]+) ms$")
PAGE = os.sysconf("SC_PAGESIZE")
MB = 1024 * 1024


def once(a, src, work):
    """One build: ([(stage, ms, peak MB, MB at the end)], peak MB, seconds, sha of the object)."""
    home = tempfile.mkdtemp(prefix="home.", dir=work)
    env = dict(os.environ, VELT_HOME=home, VELT_STD=a.std, VELT_BUILD_CACHE="off")
    out = os.path.join(home, "app")
    err = os.path.join(home, "err")
    cmd = [a.velt, "build", "--timings", "-o", out]
    cmd += ["--release"] * a.release + [src]
    if a.cores:
        cmd = ["taskset", "-c", f"0-{a.cores - 1}"] + cmd
    samples, start = [], time.monotonic()
    with open(err, "w") as e:
        p = subprocess.Popen(cmd, env=env, stdout=e, stderr=e)
        with open(f"/proc/{p.pid}/statm") as f:
            while True:
                f.seek(0)
                try:
                    text = f.read()
                except ProcessLookupError:
                    break
                resident = int(text.split()[1]) if text else 0
                if not resident:
                    break
                samples.append((time.monotonic(), resident * PAGE / MB))
                time.sleep(0.002)
        _, status, use = os.wait4(p.pid, 0)
    wall = time.monotonic() - start
    text = open(err, errors="replace").read()
    if status:
        sys.exit(f"{' '.join(cmd)}: failed\n{text[-3000:]}")
    sha = hashlib.sha256(open(out + ".o", "rb").read()).hexdigest()
    shutil.rmtree(home, ignore_errors=True)
    stages, steps = [], {}
    for line in text.splitlines():
        if m := STEP.match(line):
            steps[f"{stages[-1][0]}: {m[1]}"] = float(m[2])
        elif (m := LINE.match(line)) and m[1] != "total":
            rss = RSS.search(m[3])
            stages.append((m[1], float(m[2]), int(rss[1]) if rss else 0))
    # The stages follow each other from the first one's start; what comes before them is the
    # process's start (a few ms).
    at, rows = samples[0][0], []
    for name, ms, resident in stages:
        end = at + ms / 1e3
        inside = [r for t, r in samples if at <= t <= end] or [0]
        rows.append((name, ms, max(inside + [resident]), resident))
        at = end
    return rows, use.ru_maxrss / 1024, wall, sha, steps


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--velt", required=True)
    ap.add_argument("--std", required=True)
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--cores", type=int)
    ap.add_argument("--release", action="store_true")
    ap.add_argument("--md")
    ap.add_argument("--obj")
    ap.add_argument("programs", nargs="+")
    a = ap.parse_args()
    a.velt, a.std = os.path.abspath(a.velt), os.path.abspath(a.std)
    text, shas = "", ""
    with tempfile.TemporaryDirectory(prefix="mem_stages.") as work:
        for spec in a.programs:
            name, src = spec.split("=", 1)
            runs = [once(a, os.path.abspath(src), work) for _ in range(a.runs)]
            rows, peak, _, sha, steps = min(runs, key=lambda r: r[1])
            wall = min(r[2] for r in runs)
            text += f"\n**{name}**: peak {peak:.0f} MB, {wall:.2f} s\n\n"
            text += "| stage | ms | peak MB | MB at its end |\n|---|---:|---:|---:|\n"
            for i, (stage, _, top, end) in enumerate(rows):
                ms = min(r[0][i][1] for r in runs)
                text += f"| {stage} | {ms:.0f} | {top:.0f} | {end:.0f} |\n"
            text += "\n" + ", ".join(f"{k} {v:.0f} ms" for k, v in steps.items()) + "\n"
            shas += f"{name} {sha}\n"
    print(text)
    for path, content in ((a.md, text), (a.obj, shas)):
        if path:
            open(path, "w").write(content)


if __name__ == "__main__":
    main()
