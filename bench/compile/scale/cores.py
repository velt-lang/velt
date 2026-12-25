#!/usr/bin/env python3
"""How the stages of a first build use the machine's cores (#7066, part D): `velt check`, a debug
and a release build of programs, on 1, 2, 4 ... cores, by wall and CPU time per stage.

    cores.py --velt VELT --std DIR --out DIR [--cores 1,2,4] [--runs 3] [--modes debug,release]
             [--md FILE] [--reuse] <name>=<main.velt> ...

VELT runs from a prefix laid out as its release installs it (vs_release.py), with every cache the
release ships. Every run is a first build: a fresh VELT_HOME, VELT_BUILD_CACHE=off. The cores are
those of `taskset`, which every stage's thread count follows.

For each stage, the fastest of the runs on each number of cores, and what it gained: the time on
one core divided by the time on the most. A stage that gains nothing runs on one core. `peak` is the
largest resident set of the compiler or of one of its children (clang, the linker). Compare
numbers only from a machine without other work. Linux only.
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import vs_release as R  # noqa: E402
import yardstick as Y  # noqa: E402

LINE = re.compile(r"^velt: (\S.*?)\s+([0-9.]+) ms(.*)$")
STEP = re.compile(r"^velt:   (\S.*?)\s+([0-9.]+) ms$")


def once(exe, std, mode, src, cores, work):
    """One build: ({stage: ms}, peak MB)."""
    home = tempfile.mkdtemp(prefix="home.", dir=work)
    env = Y.env_for(home, std)
    err = os.path.join(work, "err")
    cmd = [exe, "check", "-v"] if mode == "check" else [exe, "build", "--timings"]
    if mode == "release":
        cmd.append("--release")
    if mode != "check":
        # In a directory of its own: a link whose output is there already is skipped.
        cmd += ["-o", os.path.join(home, "out", "app")]
    cmd = ["/usr/bin/taskset", "-c", f"0-{cores - 1}"] + cmd + [src]
    t = time.monotonic()
    with open(err, "w") as e:
        p = subprocess.Popen(cmd, env=env, stdout=e, stderr=e)
        _, status, use = os.wait4(p.pid, 0)
    wall = (time.monotonic() - t) * 1e3
    text = open(err, errors="replace").read()
    shutil.rmtree(home, ignore_errors=True)
    if status != 0 or "uses the Cranelift backend" in text:
        sys.exit(f"{' '.join(cmd)}: failed or not the build asked for\n{text[-3000:]}")
    stages, stage = {}, ""
    for line in text.splitlines():
        if m := STEP.match(line):
            stages[f"{stage}: {m[1]}"] = float(m[2])
        elif m := LINE.match(line):
            stage = m[1]
            stages[stage] = stages.get(stage, 0) + float(m[2])
    # What no stage has: the process's start and its end.
    stages["wall"] = wall
    stages["cpu (all processes)"] = (use.ru_utime + use.ru_stime) * 1e3
    return stages, use.ru_maxrss / 1024


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    for o in ("velt", "std", "out"):
        ap.add_argument(f"--{o}", required=True)
    ap.add_argument("--cores", default="1,2,4")
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--modes", default="debug,release")
    ap.add_argument("--reuse", action="store_true", help="the prefix an earlier run left in --out")
    ap.add_argument("--md")
    ap.add_argument("programs", nargs="+")
    a = ap.parse_args()
    out = os.path.abspath(a.out)
    os.makedirs(out, exist_ok=True)
    exe, std = (os.path.join(out, "prefix", d) for d in ("bin/velt", "std"))
    if not (a.reuse and os.path.exists(exe)):
        exe, std = R.prefix_of(os.path.abspath(a.velt), os.path.abspath(a.std), out, "prefix",
                               "cold", True)
    counts = [int(c) for c in a.cores.split(",")]
    text = []
    for prog in a.programs:
        name, src = prog.split("=", 1)
        for mode in a.modes.split(","):
            work = os.path.join(out, f"{name}-{mode}")
            os.makedirs(work, exist_ok=True)
            best, peak = {}, {}
            for _ in range(a.runs):
                for c in counts:
                    stages, mb = once(exe, std, mode, os.path.abspath(src), c, work)
                    peak[c] = max(peak.get(c, 0), mb)
                    for s, ms in stages.items():
                        best.setdefault(s, {})[c] = min(ms, best.get(s, {}).get(c, ms))
            start = len(text)
            head = " | ".join(f"{c} core{'s' * (c > 1)}" for c in counts)
            text += [f"\n**{name}, {mode}** (ms)\n", f"| stage | {head} | gain |",
                     "|---|" + "---:|" * (len(counts) + 1)]
            for s, row in best.items():
                if max(row.values()) < 5:
                    continue
                cells = " | ".join(f"{row.get(c, 0):,.0f}" for c in counts)
                gain = row.get(counts[0], 0) / max(row.get(counts[-1], 0), 0.001)
                text.append(f"| {s} | {cells} | {gain:.1f} |")
            cells = " | ".join(f"{peak[c]:,.0f}" for c in counts)
            text.append(f"| peak MB | {cells} | |")
            print("\n".join(text[start:]), flush=True)
            if a.md:
                with open(a.md, "w") as f:
                    f.write("\n".join(text) + "\n")


if __name__ == "__main__":
    main()
