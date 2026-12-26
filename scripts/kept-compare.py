#!/usr/bin/env python3
"""Reads the rows debug builds left with VELT_KEPT_COMPARE=<directory>
(crates/veltc/src/driver/one_go/compare.rs): a function's parts of its key, then its code spelled
another way and what was made.

    scripts/kept-compare.py <directory>... [--leave-out] [--show N]

Two rows with the same parts and another result: a part is missing. They are shown, and the exit
code is 1. --leave-out: for each part, how many keys would hold more than one result without it.
"""

import sys
from collections import defaultdict
from pathlib import Path


def rows_of(directories):
    """The parts' names, the results' names and the distinct rows with a file each is from."""
    head, rows, total = None, {}, 0
    for directory in directories:
        for file in sorted(Path(directory).glob("*.rows")):
            with open(file, encoding="utf-8") as lines:
                first = next(lines).split()
                if head not in (None, first):
                    sys.exit(f"{file}: other columns than the files before it")
                head = first
                for line in lines:
                    total += 1
                    rows.setdefault(line.rstrip("\n"), file.name)
    if head is None:
        sys.exit("no rows")
    at = head.index("|")
    return head[1:at], head[at + 1 :], rows, total


def conflicts(rows, parts, without=None):
    """The keys with more than one result: a list of (results, files) each."""
    made = defaultdict(dict)
    for key, result, file in rows:
        if without is not None:
            key = key[:without] + key[without + 1 :]
            # Without a part its code may differ as it likes: only what is made of it counts.
            result = (result[0], *result[2:])
        made[key].setdefault(result, file)
    return [(key, found) for key, found in made.items() if len(found) > 1]


def main():
    args = sys.argv[1:]
    show = int(args.pop(args.index("--show") + 1)) if "--show" in args else 10
    leave_out = "--leave-out" in args
    parts, results, text, total = rows_of(a for a in args if not a.startswith("--"))
    rows = []
    for line, file in text.items():
        fields = line.split(" ")
        # The function's name is shown, and is no part by itself: its hash is one.
        rows.append((tuple(fields[1 : 1 + len(parts)]), (fields[0], *fields[1 + len(parts) :]), file))
    found = conflicts(rows, parts)
    print(f"{total} functions, {len(rows)} distinct, {len(found)} keys with more than one result")
    for _, made in found[:show]:
        (a, a_file), (b, b_file) = list(made.items())[:2]
        other = [n for n, x, y in zip(results, a[1:], b[1:]) if x != y]
        print(f"  {a[0]}: {' '.join(other)}: {a_file} {b_file}")
    if leave_out:
        for i, part in enumerate(parts):
            without = conflicts(rows, parts, i)
            names = [next(iter(made))[0] for _, made in without[:2]]
            print(f"without {part}: {len(without)} {' '.join(names)}")
    sys.exit(1 if found else 0)


main()
