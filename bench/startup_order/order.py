# The functions a valgrind lackey trace (`--trace-mem=yes`) ran in an unstripped position-independent
# program, in the order they first ran, one name a line: lld's `--symbol-ordering-file`.
# valgrind loads such a program at 0x4000000. Usage: order.py <program> <lackey log> <out>
import bisect
import subprocess
import sys

program, log, out = sys.argv[1:4]
BASE = 0x4000000
nm = subprocess.run(
    ["nm", "-S", "-n", "--defined-only", program], capture_output=True, text=True, check=True
).stdout
functions = []
for line in nm.splitlines():
    parts = line.split()
    if len(parts) == 4 and parts[2] in "tTwW":
        functions.append((int(parts[0], 16), int(parts[1], 16), parts[3]))
starts = [f[0] for f in functions]
end = max(a + s for a, s, _ in functions)
ran = {}
for line in open(log, errors="replace"):
    if not line.startswith("I "):
        continue
    at = int(line[2:].split(",")[0], 16) - BASE
    if not 0 <= at < end:
        continue
    i = bisect.bisect_right(starts, at) - 1
    if i >= 0 and at < functions[i][0] + max(functions[i][1], 1):
        ran.setdefault(functions[i][2], len(ran))
with open(out, "w") as f:
    f.writelines(f"{name}\n" for name in ran)
size = {name: s for _, s, name in functions}
print(f"{len(ran)} functions, {sum(size[n] for n in ran) // 1024} KB, written to {out}")
