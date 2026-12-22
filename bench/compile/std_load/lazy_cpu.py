#!/usr/bin/env python3
"""One compiler's `velt check` with std's lazy bodies on and off (VELT_LAZY_STD_BODIES), runs
interleaved: per side the median wall, user and sys seconds, peak MB, minor faults and context
switches; with --cache, cachegrind's cache simulation of one run per side (instructions, data
references, D1 and last-level misses).

    lazy_cpu.py VELT STD DIR [--runs 7] [--cache]

DIR holds the program's main.velt (bench/compile/scale/app.py makes one). Every run has a fresh
VELT_HOME, the build cache and stamp off and VELT_PREBUILT_HOOKS=0.
"""
import argparse
import os
import statistics
import subprocess
import tempfile
import time


def env(work, std, lazy):
    e = {k: v for k, v in os.environ.items() if not k.startswith("VELT_") or k == "VELT_ZIG"}
    e.update(VELT_HOME=tempfile.mkdtemp(dir=work), VELT_STD=std, VELT_BUILD_CACHE="off",
             VELT_BUILD_STAMP="off", VELT_PREBUILT_HOOKS="0", VELT_LAZY_STD_BODIES=lazy)
    return e


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("velt")
    ap.add_argument("std")
    ap.add_argument("dir")
    ap.add_argument("--runs", type=int, default=7)
    ap.add_argument("--cache", action="store_true")
    a = ap.parse_args()
    velt = os.path.abspath(a.velt)
    work = tempfile.mkdtemp(prefix="lazy_cpu.")
    res = {"1": [], "0": []}
    for _ in range(a.runs):
        for lazy in res:
            t0 = time.perf_counter()
            p = subprocess.Popen([velt, "check", "main.velt"], cwd=a.dir,
                                 env=env(work, a.std, lazy), stdout=subprocess.DEVNULL,
                                 stderr=subprocess.DEVNULL)
            _, _, ru = os.wait4(p.pid, 0)
            res[lazy].append((time.perf_counter() - t0, ru.ru_utime, ru.ru_stime,
                              ru.ru_maxrss / 1024, ru.ru_minflt, ru.ru_nvcsw, ru.ru_nivcsw))
    for lazy, r in res.items():
        m = lambda k: statistics.median(x[k] for x in r)  # noqa: E731
        print(f"lazy={lazy}: wall {m(0):.2f} user {m(1):.2f} sys {m(2):.2f} peak {m(3):.0f} MB "
              f"minflt {m(4):.0f} vcsw {m(5):.0f} ivcsw {m(6):.0f}")
    if a.cache:
        for lazy in res:
            p = subprocess.run(["valgrind", "--tool=cachegrind", "--cache-sim=yes",
                                "--cachegrind-out-file=/dev/null", velt, "check", "main.velt"],
                               cwd=a.dir, env=env(work, a.std, lazy), capture_output=True,
                               text=True)
            keep = ("I refs", "D refs", "D1  misses", "LL misses")
            lines = [ln.split("== ", 1)[-1] for ln in p.stderr.splitlines()
                     if any(k in ln for k in keep)]
            print(f"lazy={lazy} cache: " + "; ".join(" ".join(ln.split()) for ln in lines))


if __name__ == "__main__":
    main()
