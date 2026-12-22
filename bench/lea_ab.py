#!/usr/bin/env python3
"""Time and instructions of programs with and without LLVM's split of three-part `lea`s (the
generic x86-64 levels' `slow-3ops-lea` tuning):

    lea_ab.py REPO VELT ZIG WORK [ROUNDS]

REPO: a checkout of main (its std/ and bench/ are used); VELT: a release velt with its release
runtime library beside it; ZIG: the pinned zig. Builds each program twice in WORK, then runs split,
split again (the noise) and whole, interleaved, ROUNDS rounds (default 15), and prints the best and
the median change against split, of wall time and of user CPU time. Instructions are cachegrind's,
when valgrind is there. ONLY="closures loops" names other programs of bench/."""
import os
import re
import shutil
import statistics
import subprocess
import sys
import time

repo, velt, zig, work = map(os.path.abspath, sys.argv[1:5])
rounds = int(sys.argv[5]) if len(sys.argv) > 5 else 15
CHANGED = ["iter/gen_loop", "iter/hand_loop", "iter/iterable_class", "loops", "closures",
           "stdport/error_code_name"]
SAME = ["nbody", "sort", "edit_distance", "fib"]
NAMES = os.environ["ONLY"].split() if os.environ.get("ONLY") else CHANGED + SAME
# After velt's own options, which may turn the tuning off: the last one counts.
FLAGS = {side: f"-Xclang -target-feature -Xclang {sign}slow-3ops-lea"
         for side, sign in (("split", "+"), ("whole", "-"))}


def run(exe):
    """Wall and user CPU milliseconds of one run."""
    start = time.perf_counter()
    p = subprocess.Popen([exe], env=base, stdout=subprocess.DEVNULL)
    _, status, usage = os.wait4(p.pid, 0)
    if status:
        sys.exit(f"{exe}: status {status}")
    return (time.perf_counter() - start) * 1e3, usage.ru_utime * 1e3


os.makedirs(work, exist_ok=True)
for side, flags in FLAGS.items():
    os.makedirs(f"{work}/{side}", exist_ok=True)
    with open(f"{work}/{side}/clang", "w") as f:
        f.write(f'#!/bin/sh\ncase " $* " in *" -c -x ir "*) exec "{zig}" clang "$@" {flags};; esac\n'
                f'exec "{zig}" clang "$@"\n')
    os.chmod(f"{work}/{side}/clang", 0o755)
base = dict(os.environ, VELT_THREADS="1")
print("cpu:", next((l.split(":")[1].strip() for l in open("/proc/cpuinfo") if "model name" in l), "?"),
      " load:", os.getloadavg()[0])
print(f"{'program':24} {'wall ms':>9} {'again':>14} {'whole':>14} "
      f"{'user ms':>9} {'again':>14} {'whole':>14}  instructions")
for name in NAMES:
    exe = {}
    for side in FLAGS:
        exe[side] = f"{work}/{side}/{name.replace('/', '_')}"
        env = dict(base, VELT_STD=f"{repo}/std", VELT_CLANG=f"{work}/{side}/clang",
                   VELT_HOME=f"{work}/{side}/home", VELT_BUILD_CACHE=f"{work}/{side}/cache")
        r = subprocess.run([velt, "build", "--release", "--backend", "llvm",
                            f"{repo}/bench/{name}.velt", "-o", exe[side]],
                           env=env, capture_output=True, text=True)
        if r.returncode or "debug build" in r.stdout + r.stderr:
            sys.exit(f"{name} ({side}): {r.stdout}{r.stderr}")
    shutil.copy(exe["split"], exe["split"] + ".again")
    runs = [exe["split"], exe["split"] + ".again", exe["whole"]]
    t = [[], [], []]
    for i in range(rounds):
        for k in range(3):
            k = (k + i) % 3
            t[k].append(run(runs[k]))
    cells = []
    for clock in (0, 1):
        best = [min(x[clock] for x in side) for side in t]
        mid = [statistics.median(x[clock] for x in side) for side in t]
        cells.append(f"{best[0]:9.1f}")
        cells += [f"{100 * (best[k] / best[0] - 1):+.1f}%/{100 * (mid[k] / mid[0] - 1):+.1f}%".rjust(14)
                  for k in (1, 2)]
    n = []
    for x in (runs[0], runs[2]) if shutil.which("valgrind") else ():
        e = subprocess.run(["valgrind", "--tool=cachegrind", "--cache-sim=no",
                            "--cachegrind-out-file=/dev/null", x], env=base,
                           stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True).stderr
        n.append(int(re.search(r"refs:\s+([\d,]+)", e)[1].replace(",", "")))
    counts = f"{n[0] / 1e6:.1f} M -> {n[1] / 1e6:.1f} M ({100 * (n[1] / n[0] - 1):+.1f}%)" if n else ""
    print(f"{name:24}", *cells, "", counts, flush=True)
