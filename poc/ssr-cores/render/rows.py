#!/usr/bin/env python3
"""Rows of renders per second at 1..4 threads, runs interleaved: the best run (the median).

The best counts here: a virtual machine's cores are not always real ones. The host now and then
gives two of them one real core, and both then run at half speed with all their CPU time; the row
`machine/wide` shows how often (its median against its best). Runs are short and many, so that each
row has some in which every thread had a core of its own.

rows.py <dir with scale, machine, ssr-cores> <rounds> <ms> <row>...
A row is `page/data/way` of render/scale.velt, `store/kind/reads per write` of store/store.velt,
`rust/page` or `machine/kind`. Every round runs each
row at each thread count once. Reads the CPU time the host took away (steal) over the whole run.
"""
import os
import statistics
import subprocess
import sys

where, rounds, ms, rows = sys.argv[1], int(sys.argv[2]), sys.argv[3], sys.argv[4:]
THREADS = [1, 2, 3, 4]


def command(row, n):
    p = row.split("/")
    if p[0] == "rust":
        return [f"{where}/ssr-cores", "scale", p[1], str(n), ms], {}
    if p[0] == "machine":
        return [f"{where}/machine", p[1], str(n), ms], {}
    if p[0] == "store":
        return [f"{where}/store", p[1], p[2], ms], {"VELT_THREADS": str(n)}
    exe = p[3] if len(p) > 3 else "scale"
    return [f"{where}/{exe}", p[0], p[1], p[2], ms], {"VELT_THREADS": str(n)}


def steal():
    return [int(x) for x in open("/proc/stat").readline().split()[1:]]


got = {}
before = steal()
for r in range(rounds):
    for n in THREADS if r % 2 == 0 else THREADS[::-1]:
        for row in rows:
            cmd, env = command(row, n)
            done = subprocess.run(cmd, env={**os.environ, **env}, capture_output=True, text=True)
            if done.returncode != 0:
                sys.exit(f"{row} at {n}: exit {done.returncode}: {done.stderr}")
            got.setdefault((row, n), []).append(float(done.stdout))
spent = [b - a for a, b in zip(before, steal())]
print(f"| row | {' | '.join(f'{n} thr' for n in THREADS)} | 4 thr / 1 |")
print("|---|" + "---:|" * (len(THREADS) + 1))
for row in rows:
    best = {n: max(got[row, n]) for n in THREADS}
    cells = [f"{best[n]:,.0f} ({statistics.median(got[row, n]):,.0f})" for n in THREADS]
    print(f"| {row} | {' | '.join(cells)} | {best[4] / best[1]:.2f} |")
print(f"steal: {100 * spent[7] / max(1, sum(spent)):.2f}% of the machine's time")
