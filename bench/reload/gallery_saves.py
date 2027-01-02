"""Resident memory over ten saves on Linux, removing and restoring 64 functions.
Run in a fresh copy of the public Gallery app at 18b92c96. Delay opening the
window so that the program can run on a builder without a display.
WORK=<new folder> python3 gallery_saves.py <compiler> <entry>
Set DIFFERENT=1 to remove ten different groups of 64 functions.
"""
import os
from pathlib import Path
import signal
import statistics
import subprocess as sp
import sys
import time

root = Path(os.environ["WORK"]).resolve()
root.mkdir()
entry = Path(sys.argv[2]).resolve()
entry.write_text(entry.read_text().replace("  await run(", "  await sleep(3600000);\n  await run("))


def sizes(pid):
    fields = {}
    for line in Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines()[1:]:
        key, value, *_ = line.split()
        fields[key.rstrip(":")] = int(value)
    return fields["Rss"], fields["Anonymous"], fields["AnonHugePages"]


def end(*args):
    raise SystemExit(1)


edited = entry.with_name("gallery.velt")
source = edited.read_text()
assert source.count("width: 220.0,") == 1
count = 64
different = os.environ.get("DIFFERENT") == "1"
groups = 10 if different else 1


def write(turn):
    # The grouping keeps the largest expression at 64 calls. Each group
    # returns the same width, whether or not its helpers are present.
    helpers = []
    for group in range(groups):
        present = group >= turn if different else turn % 2 == 0
        value = 220 / groups
        width = str(value)
        if present:
            calls = []
            for i in range(count):
                key = f"column{group}part{i}"
                helpers.append(f"function {key}(): f64 {{ return {value / count}; }}")
                calls.append(f"{key}()")
            width = " + ".join(calls)
        if different:
            helpers.append(f"function section{group}(): f64 {{ return {width}; }}")
    total = " + ".join(f"section{i}()" for i in range(groups)) if different else width
    program = source.replace("width: 220.0,", f"width: {total},") if helpers else source
    tmp = edited.with_suffix(".tmp")
    extra = ("\n" + "\n\n".join(helpers) + "\n") if helpers else ""
    tmp.write_text(program + extra)
    tmp.replace(edited)


def sample(turn):
    # Sample the compiler and running program separately. Both can keep
    # a copy of some data, and shared code pages count in both figures.
    seen = []
    for _ in range(10):
        time.sleep(0.5)
        todo = [p.pid]
        sizes_now = []
        while todo:
            pid = todo.pop()
            try:
                for children in Path(f"/proc/{pid}/task").glob("*/children"):
                    todo.extend(map(int, children.read_text().split()))
                sizes_now.append(sizes(pid))
            except ProcessLookupError:
                continue
            except FileNotFoundError:
                continue
        seen.append(sorted(sizes_now, reverse=True))
        print("sample KiB", seen[-1])
    assert p.poll() is None
    for i, process in enumerate(zip(*seen)):
        print("turn", turn, "rank", i, "median MiB RSS, anonymous, huge",
              *(round(statistics.median(col)/1024, 1) for col in zip(*process)))


write(0)
signal.signal(signal.SIGTERM, end)
signal.signal(signal.SIGALRM, end)
signal.alarm(1500)
p = sp.Popen([Path(sys.argv[1]).resolve(), "dev", "--timings", entry.name],
             cwd=entry.parent, stdin=sp.PIPE, stdout=sp.PIPE,
             stderr=sp.STDOUT, text=True, start_new_session=True)
assert p.pid > 1
(root / "pid").write_text(str(p.pid))
try:
    with (root / "log").open("w") as log:
        def wait_for(needle):
            for line in p.stdout:
                print(line.rstrip(), file=log, flush=True)
                if needle in line:
                    return line.strip()
                if "build failed" in line or "velt debug-alloc:" in line or "velt dev: restarted" in line:
                    raise RuntimeError(line)
            raise RuntimeError("no response")

        print(wait_for("velt dev: started in"))
        sample(0)
        for turn in range(1, 11):
            write(turn)
            print(turn, wait_for("velt dev: hot-swapped"))
            sample(turn)
finally:
    signal.alarm(0)
    if p.poll() is None:
        os.killpg(p.pid, signal.SIGINT)
        try:
            p.wait(timeout=15)
        except sp.TimeoutExpired:
            os.killpg(p.pid, signal.SIGKILL)
            p.wait()
