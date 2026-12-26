#!/usr/bin/env python3
"""Compares the lowered code of programs built whole and over std's unit, function by function.

A check by units decides much of std's code, and of the packages in std's unit, before there is a
program. This shows what comes out different: the functions whose parameters promise more by units
than whole (`noalias`, `readonly`, `frozen`), each of which has to be right for the program, and how
many differ otherwise. Numbers (of functions, layouts, constants) are replaced by what they name.

    scripts/vir-by-units.py --velt target/debug/velt --work /tmp/vir [--packages all] a.velt b.velt

Exits with 1 when some function promises more by units.
"""

import argparse
import os
import pathlib
import re
import subprocess
import sys

PROMISES = {"noalias", "readonly", "frozen", "nonnull"}


def functions(text):
    """Each function's lines by its name, with numbers replaced."""
    layouts, statics, found, name = {}, {}, {}, None
    for line in text.splitlines():
        if name is None:
            if m := re.match(r"agg#(\d+) (.*)", line):
                layouts[m[1]] = m[2]
            elif m := re.match(r"static#(\d+) (.*)", line):
                statics[m[1]] = m[2]
            elif m := re.match(r"fn#\d+ (?:\w+ )?(\S+?)\(", line):
                name = m[1]
                found[name] = [line]
        else:
            found[name].append(line)
            if line == "}":
                name = None

    def layout(n, depth=0):
        inner = lambda m: layout(m[1], depth + 1) if depth < 2 else "agg"
        return "<" + re.sub(r"agg#(\d+)", inner, layouts.get(n, "?")) + ">"

    known = {}

    def named(line):
        line = re.sub(r"\b(fn|extern)#\d+ ?", r"\1 ", line)
        line = re.sub(r"agg#(\d+)", lambda m: known.setdefault(m[1], layout(m[1])), line)
        constant = lambda m: re.sub(r"(static|agg|fn)#\d+", r"\1", statics.get(m[1], "?"))
        return re.sub(r"static#(\d+)", constant, line)

    return {k: [named(line) for line in v] for k, v in found.items()}


def params(lines):
    """The parameters of a function: its text without the promises, and those."""
    out = []
    for line in lines:
        if line.startswith("  param"):
            m = re.search(r"\[([^\]]*)\]", line)
            out.append((line.strip(), set(m[1].split()) & PROMISES if m else set()))
    return out


def main():
    args = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    args.add_argument("--velt", required=True)
    args.add_argument("--work", required=True, help="a directory for the unit and the caches")
    args.add_argument("--packages", default="0", help="VELT_UNITS_PACKAGES: 0, 1 or all")
    args.add_argument("--show", type=int, default=5)
    args.add_argument("programs", nargs="+")
    args = args.parse_args()
    velt, work = os.path.abspath(args.velt), pathlib.Path(args.work).absolute()
    work.mkdir(parents=True, exist_ok=True)
    env = {k: v for k, v in os.environ.items() if not k.startswith("VELT_UNITS")}
    env |= {"VELT_BUILD_CACHE": str(work / "cache"), "VELT_BUILD_STAMP": "off"}
    by_units = env | {
        "VELT_UNITS": "2",
        "VELT_UNITS_MAKE": "1",
        "VELT_UNITS_DISK": str(work / "units"),
        "VELT_UNITS_PACKAGES": args.packages,
        "VELT_UNITS_SAY": "1",
    }

    def lowered(program, env):
        p = pathlib.Path(program).absolute()
        cmd = [velt, "build", str(p), "--emit", "vir"]
        ran = subprocess.run(cmd, cwd=p.parent, env=env, capture_output=True, text=True, errors="replace")
        return (functions(ran.stdout) if ran.returncode == 0 else None), ran.stderr

    more_in_all = 0
    for program in args.programs:
        whole, said = lowered(program, env)
        if whole is None:
            print(f"{program}: refused whole")
            continue
        units, said = lowered(program, by_units)
        if units is None:
            print(f"{program}: refused by units\n{said}")
            more_in_all += 1
            continue
        both = sorted(whole.keys() & units.keys())
        differ = [f for f in both if whole[f] != units[f]]
        more = []
        for f in differ:
            a, b = params(whole[f]), params(units[f])
            if len(a) == len(b):
                more += [(f, x, y) for (x, p), (y, q) in zip(a, b) if q - p]
        apart = "" if "are checked with the program" not in said else " (its packages apart)"
        print(f"{program}: {len(both)} functions, {len(differ)} differ, {len(more)} promise more{apart}")
        for f, x, y in more[: args.show]:
            print(f"  {f}\n    whole {x}\n    units {y}")
        more_in_all += len(more)
    return 1 if more_in_all else 0


if __name__ == "__main__":
    sys.exit(main())
