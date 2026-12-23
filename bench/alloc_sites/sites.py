#!/usr/bin/env python3
"""The allocations per round of a counting build (README.md), by call site or by size.

usage: sites.py <program> <counts of A rounds> <A> <counts of B rounds> <B> [--depth N] [--by-size] [--top N]"""
import argparse
import bisect
import collections
import re
import subprocess
import sys

p = argparse.ArgumentParser()
p.add_argument("program")
p.add_argument("few")
p.add_argument("few_rounds", type=int)
p.add_argument("many")
p.add_argument("many_rounds", type=int)
p.add_argument("--depth", type=int, default=1, help="frames named per site")
p.add_argument("--by-size", action="store_true")
p.add_argument("--top", type=int, default=40)
args = p.parse_args()
rounds = args.many_rounds - args.few_rounds

symbols = []
for line in subprocess.run(["nm", "-n", args.program], capture_output=True, text=True, check=True).stdout.splitlines():
    parts = line.split(None, 2)
    if len(parts) == 3 and parts[1] in "tT":
        symbols.append((int(parts[0], 16), parts[2]))
addresses = [a for a, _ in symbols]


def name(pc):
    """The function holding the call before `pc`, its mangled name made readable."""
    s = symbols[bisect.bisect_right(addresses, pc - 1) - 1][1].lstrip("_")
    s = re.sub(r"_([0-9a-f]{2})", lambda m: chr(int(m[1], 16)) if 32 <= int(m[1], 16) < 127 else m[0], s)
    return re.sub(r"[PNM]\d+", "/", s)[:110]


def load(path):
    """{(is realloc, size, frames in the program): count}. System frames aren't moved with the
    program, so they are left out: they would differ between two runs."""
    sites = collections.Counter()
    with open(path) as f:
        head = f.readline().split()
        slide, lost = int(head[1], 16), int(head[5])
        if lost:
            sys.exit(f"{path}: {lost} allocations weren't counted (more sites than SLOTS / 2 in shim.c)")
        for line in f:
            kind, n, bytes_each, *pcs = line.split()
            frames = tuple(int(pc, 16) - slide for pc in pcs if int(pc, 16) < 0x180000000)
            sites[kind, int(bytes_each), frames] += int(n)
    return sites


few, many = load(args.few), load(args.many)
count, size, where = collections.Counter(), collections.Counter(), collections.defaultdict(collections.Counter)
for key in many.keys() | few.keys():
    kind, bytes_each, pcs = key
    n = (many[key] - few[key]) / rounds
    if n == 0:
        continue
    frames = [name(pc) for pc in pcs]
    while frames and re.search("heap|zi_", frames[0]):
        frames.pop(0)
    site = ("realloc " if kind == "1" else "") + " < ".join(frames[: args.depth])
    group = bytes_each if args.by_size else site
    count[group] += n
    size[group] += n * bytes_each
    where[group][site] += n
total = sum(count.values())
print(f"{total:.4g} allocations, {sum(size.values()):.0f} bytes per round")
for group, n in count.most_common(args.top):
    label = f"{n:10.2f} {100 * n / total:5.1f}% {size[group] / n:8.0f} B  "
    print(label + ("; ".join(f"{s} {c:.3g}" for s, c in where[group].most_common(5)) if args.by_size else group))
