#!/usr/bin/env python3
"""Which code of the compiler reads the definitions of std's checked unit.

    scripts/decode-sites.py <velt> <main.velt> [sites]

A build from std's unit (`VELT_UNITS=2`, `VELT_UNITS_DISK`) decodes a definition when a pass first
reads it, and a pass that looks at every definition makes each program pay for all of std.
`VELT_UNITS_DECODE_TRACE=count` says how many were decoded; this says from where: it makes the
unit, builds the program once, then builds it again under gdb with a breakpoint on
`decoded::trace`, takes every 40th hit and prints the nearest five places in velt_sema's sources,
most definitions first. `<velt>` needs debug info (a plain `cargo build -p veltc --bin velt`);
std is the one `VELT_STD` names, or the compiler's own.

A definition counts for the pass that reads it first. So the pass behind the one at the top shows
only once that one is mended: mend, build, run again. How passes ask for the std code a program
has: `body::lazy_std::walked`, `defs_of` (after `prepare_walk`), `Ctx::defs_past_std_unit`, or a
list in the unit's summary (`units::Summaries`).
"""

import os
import subprocess
import sys
import tempfile

EVERY = 40

# Run inside gdb.
INSIDE = r"""
import collections, gdb, subprocess
EVERY, SITES, VELT = %d, %d, %r
found, hits = collections.Counter(), [0]
class Decoded(gdb.Breakpoint):
    def stop(self):
        hits[0] += 1
        if hits[0] %% EVERY:
            return False
        frame, places = gdb.newest_frame(), []
        while frame and len(places) < 5:
            sal = frame.find_sal()
            file = sal.symtab.filename if sal and sal.symtab else ""
            if "velt_sema/src/" in file and "def_table" not in file and "visit" not in file:
                places.append(file.split("velt_sema/src/")[-1] + ":" + str(sal.line))
            frame = frame.older()
        found[" <- ".join(places)] += 1
        return False
gdb.execute("set pagination off")
gdb.execute("set confirm off")
names = subprocess.run(["nm", VELT], capture_output=True, text=True).stdout.split("\n")
for parts in map(str.split, names):
    if len(parts) != 3 or parts[1] not in "tT" or "7decoded5trace" not in parts[2]:
        continue
    # The function itself, for each table: none of its closures and adapters.
    if any(x in parts[2] for x in ("LocalKey", "closure", "drop_glue", "s_0")):
        continue
    Decoded(parts[2])
gdb.execute("run")
print("DECODED", hits[0])
for places, n in found.most_common(SITES):
    print("DECODED", "%%7d" %% (n * EVERY), places)
"""


def main():
    if len(sys.argv) not in (3, 4):
        sys.exit(__doc__)
    velt, program = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
    sites = int(sys.argv[3]) if len(sys.argv) == 4 else 12
    with tempfile.TemporaryDirectory() as at:
        env = dict(os.environ, VELT_HOME=at + "/home", VELT_UNITS="2", VELT_UNITS_DISK=at + "/units")
        unit = dict(env, VELT_UNITS_MAKE="1", VELT_BUILD_CACHE="off")
        build = dict(env, VELT_BUILD_CACHE=at + "/cache", VELT_UNITS_DECODE_TRACE="count")
        command = [velt, "build", program, "--emit", "vir"]
        for args, e in ((["check", program], unit), (command[1:], build)):
            out = subprocess.run([velt, *args], cwd=at, env=e, capture_output=True, text=True)
            if out.returncode:
                sys.exit(out.stderr)
        inside = at + "/inside.py"
        with open(inside, "w", encoding="utf-8") as f:
            f.write(INSIDE % (EVERY, sites, velt))
        gdb = ["gdb", "-q", "-batch", "-x", inside, "--args", *command]
        out = subprocess.run(gdb, cwd=at, env=build, capture_output=True, text=True, errors="replace")
        lines = [x for x in out.stdout.split("\n") if x.startswith("DECODED")]
        if len(lines) == 2 and len(lines[1].split()) == 2:
            sys.exit(f"{velt} has no debug info: build it without CARGO_PROFILE_DEV_DEBUG=0")
        print("\n".join(x[len("DECODED ") :] for x in lines) if lines else out.stderr)


if __name__ == "__main__":
    main()
