#!/usr/bin/env python3
"""Stripped sizes of release programs built by two compilers, each over an empty build cache.

    sizes.py --base TREE --head TREE --work DIR NAME=PROGRAM...

TREE holds `target/release/velt` and `std`; `{tree}` in PROGRAM is the side's tree. A size depends on
what the build cache holds (#7417), so every build gets a VELT_HOME and VELT_BUILD_CACHE of its own.
"""
import argparse, os, subprocess, tempfile
ap = argparse.ArgumentParser()
for x in ("base", "head", "work"): ap.add_argument("--" + x, required=True)
ap.add_argument("programs", nargs="+")
a = ap.parse_args(); trees = {"base": os.path.abspath(a.base), "head": os.path.abspath(a.head)}
os.makedirs(a.work, exist_ok=True); work = os.path.abspath(a.work)
for spec in a.programs:
    name, prog = spec.split("=", 1); sizes = []
    for side, t in trees.items():
        f = prog.replace("{tree}", t); d = tempfile.mkdtemp(prefix=side + "-", dir=work); out = os.path.join(d, "app")
        e = {k: v for k, v in os.environ.items() if not k.startswith("VELT_") or k == "VELT_ZIG"}
        e.update(VELT_HOME=d + "/home", VELT_BUILD_CACHE=d + "/cache", VELT_STD=t + "/std", NO_COLOR="1")
        b = subprocess.run([t + "/target/release/velt", "build", f, "--release", "-o", out], cwd=os.path.dirname(f), env=e, capture_output=True, text=True)
        if b.returncode: print(name, side, "FAILED", b.returncode, b.stderr[-300:], flush=True); break
        subprocess.run(["strip", out], check=True); sizes.append(os.path.getsize(out))
    if len(sizes) == 2: print(f"{name} | {sizes[0]:,} | {sizes[1]:,} | {100 * (sizes[1] / sizes[0] - 1):+.1f} %", flush=True)
