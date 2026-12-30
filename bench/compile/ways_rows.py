#!/usr/bin/env python3
"""`velt check` and a debug build after an edit, of two compilers: which way each goes (whole, or by std's unit on disk), its
rounds, the time and the memory. For the rule that sends a program one way or the other (crates/veltc/src/driver/units_pay.rs).

usage: ways_rows.py <runs> <base velt>=<home> <head velt>=<home> <name>=<dir>:<main file> ...

<home>: a VELT_HOME of that compiler's own, warmed by it (`VELT_SHARE=share/velt velt cache warm`, with VELT_STD and VELT_ZIG as
here): without std's unit there every program goes whole. Each compiler saves each program <runs> + 3 times. The first three, in
which a program finds its way, are printed apart from the median of the others. The checks of the two go in turn; the builds go one
compiler after the other, as each save starts from the functions the last one compiled. The programs' files are put back.
"""
import os
import re
import subprocess
import sys
import tempfile
import time


def save(velt, home, where, main, command, out, n):
    path = os.path.join(where, main)
    with open(path) as f:
        text = re.sub(r"\n// save \d+\n$", "", f.read())
    with open(path, "w") as f:
        f.write(f"{text}\n// save {n}\n")
    args = [velt, "check", main] if command == "check" else [velt, "build", main, "-o", out]
    env = {**os.environ, "VELT_HOME": home, "VELT_UNITS_SAY": "1", "VELT_CACHE_WARM": "off"}
    start = time.time()
    p = subprocess.Popen(args, cwd=where, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
    said = p.stderr.read().decode(errors="replace")
    _, status, used = os.wait4(p.pid, 0)
    took = time.time() - start
    p.returncode = os.waitstatus_to_exitcode(status)
    if p.returncode:
        sys.exit(f"{velt} {command} {main} failed:\n{said[-2000:]}")
    rounds = re.search(r"the check took (\d+) rounds", said)
    way = "unit" if "loaded from disk" in said else "whole"
    kb = used.ru_maxrss / (1024 if sys.platform == "darwin" else 1)
    return took, kb / 1024, way + (rounds[1] if rounds else "?")


def main():
    if len(sys.argv) < 5:
        sys.exit(__doc__)
    runs = int(sys.argv[1]) + 3
    sides = {}
    for side, of in zip(("base", "head"), sys.argv[2:4]):
        velt, home = of.split("=")
        sides[side] = (os.path.abspath(velt), os.path.abspath(home))
    with tempfile.TemporaryDirectory() as out:
        measure(runs, sides, out)


def measure(runs, sides, out):
    n = int(time.time()) % 1_000_000
    for of in sys.argv[4:]:
        name, place = of.split("=")
        where, main_file = place.split(":")
        path = os.path.join(where, main_file)
        with open(path, "rb") as f:
            before = f.read()
        try:
            for command in ("check", "build"):
                got = {side: [] for side in sides}
                turns = [s for _ in range(runs) for s in sides]
                if command == "build":
                    turns.sort()
                for side in turns:
                    n += 1
                    to = os.path.join(out, side)
                    got[side].append(save(*sides[side], where, main_file, command, to, n))
                for side, rows in got.items():
                    took = sorted(r[0] for r in rows[3:])
                    most = sorted(r[1] for r in rows[3:])
                    mid = len(took) // 2
                    first = " ".join(f"{r[0]:.2f}" for r in rows[:3])
                    print(f"{name}\t{command}\t{side}\t{took[mid]:.2f} s (best {took[0]:.2f})\t{most[mid]:.0f} MB\t"
                          f"first three {first}\t{' '.join(r[2] for r in rows)}", flush=True)
        finally:
            with open(path, "wb") as f:
                f.write(before)


if __name__ == "__main__":
    main()
