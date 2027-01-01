"""Rotate two warm release programs and a copy on one logical CPU."""
import os
import pathlib
import shutil
import signal
import statistics
import subprocess
import sys
import time

root = pathlib.Path(os.environ["D"]) / "words1230/keep/final46"
os.chdir(root)
os.sched_setaffinity(0, {3})
os.environ["VELT_THREADS"] = "1"

def stop(signum, frame):
    raise TimeoutError("program exceeded 30 seconds")

signal.signal(signal.SIGALRM, stop)

def time_run(path, want):
    start = time.perf_counter_ns()
    proc = subprocess.Popen([path], stdout=subprocess.PIPE, stderr=subprocess.PIPE, start_new_session=True)
    signal.alarm(30)
    try:
        out, err = proc.communicate()
    except TimeoutError:
        if proc.pid > 1 and proc.poll() is None:
            os.killpg(proc.pid, signal.SIGKILL)
        proc.wait()
        raise
    finally:
        signal.alarm(0)
    end = time.perf_counter_ns()
    if proc.returncode or err or out != want:
        raise ValueError([path, proc.returncode, err, out[:200]])
    return (end-start)/1000000

for name in sys.argv[1:]:
    assert name in {"visit", "arrows", "page","visitnum","visitboth","visitused","visitopt"}
    want = (root / f"{name}.want").read_bytes()
    values = {}
    for side in (["ec5d", "head", "v060", "base", "copy"] if name == "visit" else ["base", "head", "copy"]):
        source = "base" if side == "copy" else side
        path = root / f"clock-{side}-{name}"
        shutil.copy(root/f"{source}-{name}", path)
        values[path] = []
    order = list(values)
    print("before", os.getloadavg(), flush=True)
    for turn in range(16):
        for path in order:
            if name == 'visitused' and 'head-' not in path.name:
                dt = time_run(path, b"0\n")
            else:
                dt = time_run(path, want)
            if turn:
                values[path].append(dt)
        order = order[1:] + order[:1]
    for path, xs in values.items():
        print(path.name, "best", min(xs), "median", statistics.median(xs), "ms", xs)
    print("after", os.getloadavg(), flush=True)
