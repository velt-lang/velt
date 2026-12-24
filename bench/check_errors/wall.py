"""Wall time of each `<name>.base` against `<name>.on` and `<name>.copy` (rows.sh)."""

import statistics
import subprocess
import sys
import time

KINDS = ["base", "copy", "on"]
for base in sys.argv[1:]:
    path = base.removesuffix("base")
    times = {k: [] for k in KINDS}
    for i in range(15):
        for k in KINDS if i % 2 else reversed(KINDS):
            start = time.perf_counter()
            subprocess.run([path + k], stdout=subprocess.DEVNULL, check=True)
            times[k].append(time.perf_counter() - start)
    row = [f"{path.split('/')[-1]:24} base {min(times['base']) * 1e3:7.1f} ms"]
    for k in KINDS[1:]:
        best = min(times[k]) / min(times["base"]) - 1
        median = statistics.median(times[k]) / statistics.median(times["base"]) - 1
        row.append(f"{k} best {best:+.1%} median {median:+.1%}")
    print("  ".join(row))
