"""Count executor calls in the speed build. One file per bench/async input."""
from collections import Counter
import os
from pathlib import Path
import re
import signal
import subprocess
import sys
import traceback

import runs

work = runs.work


def profile(name, path):
    out = work / (name + ".calls")
    log = work / (name + ".call-log")
    if out.exists() and "totals:" in out.read_text() and "panic:" not in log.read_text():
        return
    sym = work / (path.name + ".sym")
    objects = [Path(str(path) + ".entry.o"), *sorted(work.glob(path.name + ".cgu*.o")),
               *sorted(Path(str(path) + ".std").glob("hook*.o"))]
    body = Path(str(path) + ".o")
    if body.exists():
        objects.append(body)
    subprocess.run(["cc", "-pie", "-Wl,--gc-sections", *objects,
                    runs.root / "install/lib/libvelt_support.a", "-lm", "-pthread", "-ldl",
                    "-o", sym], check=True)
    with log.open("wb") as stream:
        subprocess.run(["timeout", "-k5", "600", "valgrind", "--tool=callgrind",
                        "--callgrind-out-file=" + str(out), str(sym)],
                       env=runs.run_env(name), cwd=work, stdout=stream, stderr=stream, check=True)


def aggregate():
    total = Counter()
    for path in sorted(work.glob("*.calls")):
        data = path.read_text()
        if "totals:" not in data or "panic:" in path.with_suffix(".call-log").read_text():
            continue
        symbols = {}
        callee = ""
        for line in data.splitlines():
            match = re.match(r"(c?)fn=\((\d+)\)(?: (.*))?", line)
            if match:
                c, i, name = match.groups()
                if name:
                    symbols[i] = name
                if c:
                    callee = symbols[i]
            elif line.startswith("calls="):
                if re.search(r"sched|velt\.heap|P4syncP.*channel", callee):
                    total[re.sub(r"'\d+$", "", callee)] += int(line.split()[0].split("=")[1])
    count = 0
    for i, (name, calls) in enumerate(total.most_common(), 1):
        count += calls
        print(i, calls, round(100 * count / total.total(), 3), name)
        if count >= total.total() * .95:
            break


if __name__ == "__main__":
    signal.signal(signal.SIGALRM, runs.expired)
    if sys.argv[1:] == ["report"]:
        aggregate()
        sys.exit()
    for name in sys.argv[1:] or runs.rows:
        try:
            path = runs.build(name, "full")
            profile(name, path)
            print("done", name, flush=True)
        except Exception:
            traceback.print_exc()
    aggregate()
