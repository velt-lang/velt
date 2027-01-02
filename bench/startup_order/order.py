# The functions valgrind's lackey (`--trace-mem=yes`) saw run in unstripped position-independent
# programs, in the order they first ran, one name a line: lld's `--symbol-ordering-file`. Those that
# only a later program ran come after the first one's.
# valgrind loads such a program at 0x4000000, some versions at 0x108000. Usage: order.py <out> [<program> <lackey log>]...
import bisect
import subprocess
import sys

out = sys.argv[1]
BASES = (0x4000000, 0x108000)


def functions_of(program):
    """Address, size and name of each function of `program`, by address."""
    nm = subprocess.run(
        ["nm", "-S", "-n", "--defined-only", program], capture_output=True, text=True, check=True
    ).stdout
    parts = (line.split() for line in nm.splitlines())
    return [
        (int(p[0], 16), int(p[1], 16), p[3]) for p in parts if len(p) == 4 and p[2] in "tTwW"
    ]


def order(functions, log, base):
    """The functions that ran, for a program at `base`."""
    starts = [f[0] for f in functions]
    end = max(a + s for a, s, _ in functions)
    ran = {}
    for line in open(log, errors="replace"):
        if not line.startswith("I "):
            continue
        at = int(line[2:].split(",")[0], 16) - base
        if not 0 <= at < end:
            continue
        i = bisect.bisect_right(starts, at) - 1
        if i >= 0 and at < functions[i][0] + max(functions[i][1], 1):
            ran.setdefault(functions[i][2], functions[i][1])
    return ran


all_ran = {}
for program, log in zip(sys.argv[2::2], sys.argv[3::2]):
    functions = functions_of(program)
    # At the wrong one, instructions of the dynamic loader fall on a function here and there, or none.
    ran = next((r for r in (order(functions, log, b) for b in BASES) if "main" in r), None)
    if ran is None:
        sys.exit(f"{log} has no `main`: where did valgrind load the program?")
    all_ran |= {name: size for name, size in ran.items() if name not in all_ran}
try:
    before = set(open(out).read().split())
except FileNotFoundError:
    before = set()
missed = [size for name, size in all_ran.items() if name not in before]
with open(out, "w") as f:
    f.writelines(f"{name}\n" for name in all_ran)
print(f"{len(all_ran)} functions, {sum(all_ran.values()) // 1024} KB, written to {out}")
print(f"the list before had not {len(missed)} of them, {sum(missed) // 1024} KB")
