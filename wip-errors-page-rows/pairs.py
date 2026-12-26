#!/usr/bin/env python3
"""pairs.py <pairs> <base hot> <other hot>...: CPU time of `table` and `deep` against the base.

Each run of a program has a run of the base beside it, the order turned every time; printed is the
median of the ratios, with the range 95 % of resampled medians lie in. A copy of the base is measured
too: its line says what the machine's noise is."""
import os, random, resource, shutil, subprocess, sys

pairs, base = int(sys.argv[1]), os.path.abspath(sys.argv[2])
copy = base + "-copy"
shutil.copy(base, copy)
sides = [("copy", copy)] + [(p, os.path.abspath(p)) for p in sys.argv[3:]]
hard = resource.getrlimit(resource.RLIMIT_STACK)[1]
want = 1 << 28 if hard == resource.RLIM_INFINITY else min(1 << 28, hard)
resource.setrlimit(resource.RLIMIT_STACK, (want, hard))
env = {**os.environ, "VELT_THREADS": "1"}


def run(program, scenario, rounds):
    a = resource.getrusage(resource.RUSAGE_CHILDREN)
    subprocess.run([program, scenario, rounds], stdout=subprocess.DEVNULL, env=env, check=True)
    b = resource.getrusage(resource.RUSAGE_CHILDREN)
    return b.ru_utime + b.ru_stime - a.ru_utime - a.ru_stime


def median(v):
    return sorted(v)[len(v) // 2]


random.seed(1)
for scenario, rounds in (("table", "400"), ("deep", "400")):
    ratios = {name: [] for name, _ in sides}
    for i in range(pairs):
        for name, program in sides:
            if i % 2:
                b = run(base, scenario, rounds)
                t = run(program, scenario, rounds)
            else:
                t = run(program, scenario, rounds)
                b = run(base, scenario, rounds)
            ratios[name].append(t / b)
    for name, v in ratios.items():
        again = sorted(median([random.choice(v) for _ in v]) for _ in range(400))
        low, high = again[10] - 1, again[389] - 1
        print(f"{scenario:6} {median(v) - 1:+7.1%}  95 %: {low:+.1%} to {high:+.1%}  {name}", flush=True)
