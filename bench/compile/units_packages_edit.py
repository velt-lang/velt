#!/usr/bin/env python3
"""What an edit of a server costs with its package in std's unit (#7066 part B).

    bench/compile/units_packages_edit.py VELT WORK [ROUNDS]

Times `velt check` and a debug `velt build` of examples/http_hello.velt and examples/apps/chat after a
one-line edit of the program, three ways, taking turns: checked whole (`VELT_UNITS=off`), from std's
unit, and from the unit with http-server in it too. Prints the best and the median of ROUNDS (9) in
ms. VELT is a release build of velt, whose home (`VELT_HOME`) `velt cache warm` has filled; WORK
gets a copy of the programs and the units. Only comparable on an idle machine.

Each way is made sure of: std's unit has to be loaded from disk, and with the package in it the check
must not have left it out. The units are made with `VELT_UNITS=2`, but timed with `always`: a build
with `2` links none of std's prebuilt objects, and so costs more than any user's.
"""

import os
import shutil
import statistics
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PROGRAMS = {
    "http_hello": ("examples", "http_hello.velt", "http_hello.velt"),
    "chat": ("examples/apps/chat", "demo.velt", "src/server.velt"),
}
WAYS = {
    "whole": {"VELT_UNITS": "off"},
    "std's unit": {"VELT_UNITS": "always", "VELT_UNITS_PACKAGES": "0"},
    "with http-server": {"VELT_UNITS": "always", "VELT_UNITS_PACKAGES": "all"},
}
LOADED = "std's unit loaded from disk"
LEFT_OUT = (
    "built whole-program",
    "checked whole",
    "checked over std's unit",
    "are checked with the program",
)


def run(velt, work, args, at, env, make=False):
    full = {k: v for k, v in os.environ.items() if not k.startswith("VELT_UNITS")}
    full |= env | {"VELT_BUILD_STAMP": "off", "VELT_UNITS_SAY": "1", "VELT_UNITS_DISK": str(work / "units")}
    if make:
        full |= {"VELT_UNITS": "2", "VELT_UNITS_MAKE": "1"}
    began = time.perf_counter()
    ran = subprocess.run([velt, *args], cwd=at, env=full, capture_output=True, text=True)
    took = (time.perf_counter() - began) * 1000
    if ran.returncode:
        sys.exit(f"{args} in {at} failed:\n{ran.stderr}")
    return took, ran.stderr


def main():
    velt, work = str(Path(sys.argv[1]).resolve()), Path(sys.argv[2]).resolve()
    rounds = int(sys.argv[3]) if len(sys.argv) > 3 else 9
    work.mkdir(parents=True, exist_ok=True)
    for tree in ("examples", "packages/http-server"):
        if not (work / tree).exists():
            shutil.copytree(ROOT / tree, work / tree)
    print(f"{'program':12}{'command':9}" + "".join(f"{w:>24}" for w in WAYS) + "   (best / median, ms)")
    for name, (folder, root, edited) in PROGRAMS.items():
        at = work / folder
        source = (ROOT / folder / edited).read_text()
        for command in ("check", "build"):
            args = [command, root] + (["-o", str(work / "out")] if command == "build" else [])
            times = {way: [] for way in WAYS}
            for way, env in WAYS.items():
                run(velt, work, args, at, env, make=way != "whole")
            for n in range(rounds):
                for i, way in enumerate(WAYS):
                    edit = f'\nfunction edited(): string {{\n  return "edit {n} {i}";\n}}\nif (edited() === "") {{\n  console.log(edited());\n}}\n'
                    (at / edited).write_text(source + edit)
                    took, said = run(velt, work, args, at, WAYS[way])
                    if way != "whole" and (LOADED not in said or any(l in said for l in LEFT_OUT)):
                        sys.exit(f"{name}, {command}: not checked from {way}:\n{said}")
                    times[way].append(took)
            (at / edited).write_text(source)
            row = "".join(f"{min(t):>15.0f} /{statistics.median(t):>7.0f}" for t in times.values())
            print(f"{name:12}{command:9}{row}", flush=True)


main()
