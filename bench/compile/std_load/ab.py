#!/usr/bin/env python3
"""What std's loading costs `velt check` and a debug build, from two compilers (#5249): the peak
resident set (MB) and wall seconds of each, the median of RUNS runs interleaved, and the
instructions velt retires (cachegrind, Linux) at the sizes up to --instr-max.

    ab.py BASE_VELT BASE_STD HEAD_VELT HEAD_STD [--runs 5] [--sizes 0,10000,100000]
          [--instr-max 10000] [--modes check,debug] [--out DIR]

Size 0 is hello world; the others are the yardstick's application of about that many lines
(bench/compile/scale/app.py). Every run has a fresh VELT_HOME, the build cache and stamp off and
VELT_PREBUILT_HOOKS=0 (yardstick.env_for), so std is parsed and checked in each, as the
yardstick's cold modes measure it. Each velt needs its runtime beside it
(`cargo build --release -p velt_support`).
"""
import argparse
import os
import shutil
import statistics
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "scale"))
import yardstick as Y  # noqa: E402

HELLO = 'function main() {\n  console.log("hello");\n}\n'


def app(size, out):
    os.makedirs(out, exist_ok=True)
    if size == 0:
        with open(os.path.join(out, "main.velt"), "w") as f:
            f.write(HELLO)
    else:
        subprocess.run([sys.executable, os.path.join(HERE, "..", "scale", "app.py"), str(size),
                        out], check=True, stdout=subprocess.DEVNULL)
    return out


def env(work, std):
    e = Y.env_for(tempfile.mkdtemp(prefix="home.", dir=work), std)
    e["VELT_PREBUILT_HOOKS"] = "0"
    return e


def native(velt, std, mode, src, work):
    err = os.path.join(work, "err")
    rc, wall, _, rss = Y.run(Y.velt_cmd(velt, mode, os.path.join(work, "app.out")), src,
                             env(work, std), err)
    if rc != 0:
        sys.exit(f"{velt} {mode} {src}: exit {rc}\n" + open(err, errors="replace").read()[-2000:])
    return rss, wall


def instructions(velt, std, mode, src, work):
    cmd = ["valgrind", "--tool=cachegrind", "--cache-sim=no", "--cachegrind-out-file=/dev/null",
           *Y.velt_cmd(velt, mode, os.path.join(work, "app.out"))]
    p = subprocess.run(cmd, cwd=src, env=env(work, std), capture_output=True, text=True)
    for line in p.stderr.splitlines():
        if "I" in line and "refs:" in line:
            return int(line.split("refs:")[1].replace(",", "").strip())
    sys.exit(f"{velt} {mode} {src}: no count\n{p.stderr[-2000:]}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("base_velt")
    ap.add_argument("base_std")
    ap.add_argument("head_velt")
    ap.add_argument("head_std")
    ap.add_argument("--runs", type=int, default=5)
    ap.add_argument("--sizes", default="0,10000,100000")
    ap.add_argument("--instr-max", type=int, default=10000)
    ap.add_argument("--modes", default="check,debug")
    ap.add_argument("--out")
    a = ap.parse_args()
    work = a.out or tempfile.mkdtemp(prefix="std_load.")
    os.makedirs(work, exist_ok=True)
    sides = {"base": (a.base_velt, a.base_std), "head": (a.head_velt, a.head_std)}
    counts = shutil.which("valgrind") is not None
    print("| size | mode | base peak MB | head peak MB | peak | base s | head s | base instr | "
          "head instr | instr |")
    print("|---|---|---|---|---|---|---|---|---|---|")
    for size in [int(s) for s in a.sizes.split(",")]:
        src = app(size, os.path.join(work, f"app{size}"))
        for mode in a.modes.split(","):
            got = {s: [] for s in sides}
            for _ in range(a.runs):
                for s, (velt, std) in sides.items():
                    got[s].append(native(velt, std, mode, src, work))
            peak = {s: statistics.median(r[0] for r in got[s]) for s in sides}
            wall = {s: statistics.median(r[1] for r in got[s]) for s in sides}
            ins = {s: None for s in sides}
            if counts and size <= a.instr_max:
                ins = {s: instructions(*sides[s], mode, src, work) for s in sides}
            pct = lambda b, h: f"{(h - b) / b * 100:+.2f}%"  # noqa: E731
            row = [("hello" if size == 0 else str(size)), mode, f"{peak['base']:.0f}",
                   f"{peak['head']:.0f}", pct(peak["base"], peak["head"]),
                   f"{wall['base']:.2f}", f"{wall['head']:.2f}"]
            if ins["base"]:
                row += [f"{ins['base']:,}", f"{ins['head']:,}", pct(ins["base"], ins["head"])]
            else:
                row += ["", "", ""]
            print("| " + " | ".join(row) + " |", flush=True)


if __name__ == "__main__":
    main()
