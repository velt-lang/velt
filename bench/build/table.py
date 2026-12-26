#!/usr/bin/env python3
"""A markdown table of bench/build/measure.sh's results.

usage: table.py <results.txt> [label]

Per program and mode: each state's wall clock (best of the runs) and instructions (cachegrind, all
processes), then the stages of the `body` edit, where an edit build's time goes.
"""

import sys
from collections import OrderedDict

STATES = ["cold", "warm", "body", "let"]
STAGES = ["parse", "sema", "lower", "optimize", "std_cache", "compile", "codegen", "link"]


def parse(path):
    rows = OrderedDict()
    for line in open(path):
        f = line.split()
        if len(f) < 4:
            continue
        name, mode, state = f[:3]
        vals = dict(kv.split("=", 1) for kv in f[3:] if "=" in kv)
        # A later pass (timed or counting) fills what an earlier one left empty, or replaces it.
        row = rows.setdefault((name, mode, state), {})
        row.update({k: v for k, v in vals.items() if v != ""})
    return rows


def ms(v):
    return f"{float(v):,.0f}" if v not in (None, "") else ""


def mins(v):
    return f"{int(v) / 1e6:,.0f}M" if v not in (None, "") else ""


def main():
    rows = parse(sys.argv[1])
    label = sys.argv[2] if len(sys.argv) > 2 else ""
    if label:
        print(f"_{label}_\n")
    head = " | ".join(f"{s} ms (ins)" for s in STATES)
    print(f"| program | mode | {head} | body edit: " + ", ".join(STAGES) + " (ms) |")
    print("|---|---|" + "---:|" * len(STATES) + "---|")
    keys = OrderedDict(((n, m), None) for (n, m, _) in rows)
    for name, mode in keys:
        cells = []
        for s in STATES:
            v = rows.get((name, mode, s), {})
            cells.append(f"{ms(v.get('wall'))} ({mins(v.get('ins'))})" if v else "")
        body = rows.get((name, mode, "body"), {})
        stages = ", ".join(ms(body.get(s)) or "-" for s in STAGES)
        print(f"| {name} | {mode} | " + " | ".join(cells) + f" | {stages} |")
    cores(rows)


CORES_STAGES = ["parse", "sema", "generate", "lower", "optimize", "compile", "codegen", "link", "total"]


def cores(rows):
    """Cores in use per stage (CPU time over wall clock), where the runs recorded CPU time."""
    have = [(k, v) for k, v in rows.items() if any(s.endswith("_cpu") for s in v)]
    if not have:
        return
    print()
    print("Cores in use per stage (CPU time / wall clock; CPU time includes waited children):\n")
    print("| program | mode | state | " + " | ".join(CORES_STAGES) + " |")
    print("|---|---|---|" + "---:|" * len(CORES_STAGES))
    for (name, mode, state), v in have:
        cells = []
        for s in CORES_STAGES:
            wall, cpu = v.get(s), v.get(s + "_cpu")
            ok = wall not in (None, "") and cpu not in (None, "") and float(wall) >= 1
            cells.append(f"{float(cpu) / float(wall):.2f} ({float(wall):,.0f} ms)" if ok else "")
        print(f"| {name} | {mode} | {state} | " + " | ".join(cells) + " |")


if __name__ == "__main__":
    main()
