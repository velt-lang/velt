"""Classify clang's input by the defining function. Repeated definitions in units count again."""
from collections import Counter
import csv
from pathlib import Path
import re
import sys


def owner(symbol):
    if symbol.startswith("_G"):
        return "glue"
    if symbol.startswith("_V"):
        rest = symbol[2:]
        parts = []
        while m := re.match(r"(\d+)", rest):
            end = m.end() + int(m[1])
            parts.append(rest[m.end():end].replace("__", "_"))
            if rest[end:end + 1] != "P":
                break
            rest = rest[end + 1:]
        if len(parts) > 1:
            return "/".join(parts)
    return "program/other"


def scan(folder):
    lines, definitions = Counter(), Counter()
    for path in folder.glob("*.ll"):
        if "-Wno-override-module" not in path.with_suffix(".args").read_text():
            continue
        key = "outside functions"
        with path.open() as f:
            for line in f:
                if line.startswith("define "):
                    match = re.match(r'^define [^@\n]+@"?([^"(]+)', line)
                    key = owner(match[1])
                    definitions[key] += 1
                lines[key] += 1
                if line.startswith("}"):
                    key = "outside functions"
    return lines, definitions


def summary(row):
    if row.startswith("std/lang/hooks/sched") or row == "std/lang/hooks/program_thread":
        return "std/lang/hooks/sched*"
    return "/".join(row.split("/")[:2])


if __name__ == "__main__":
    inputs = [Path(p) for p in sys.argv[1:]]
    counts = [scan(p) for p in inputs]
    out = csv.writer(sys.stdout)
    out.writerow(["module"] + [str(p) + label for p in inputs for label in (" lines", " definitions")])
    for key in (summary, lambda x: x):
        cols = []
        for pair in counts:
            for c in pair:
                totals = Counter()
                for row, n in c.items():
                    totals[key(row)] += n
                cols.append(totals)
        names = set().union(*cols)
        out.writerow(["total"] + [sum(c.values()) for c in cols])
        for name in sorted(names, key=lambda k: (cols[0][k] - cols[2][k], k)):
            out.writerow([name] + [c[name] for c in cols])
