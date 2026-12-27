"""Run from D after build.py warm and speed.sh. Arguments are rows, default all.
VELT_THREADS defaults to 1. ROUNDS defaults to 15. Use a fresh D for a new build.
"""
import http.client
import json
import os
from pathlib import Path
import re
import shutil
import signal
import statistics
import subprocess
import sys
import time

from build import env, inputs, new, root, run

source = Path(os.environ["S"]) / "bench/async"
rows = {p.stem: p for p in sorted(source.rglob("*.velt"))}
servers = ("http_hello", "chat")
arms = ["base", "copy", "B", "O3"]
timed_output = {"timers_fire_phases", "spawn_start", "timers_churn_yield", "contended_echo"}
os.environ.setdefault("VELT_THREADS", "1")
work = root / "runs"
work.mkdir(exist_ok=True)


def build(name, arm):
    path = work / f"{name}-{arm}"
    if path.exists():
        return path
    if arm == "copy":
        shutil.copy2(work / f"{name}-base", path)
        return path
    e = env("B" if arm == "O3" else arm, root / "warm")
    e.update(VELT_STD_OBJECT_STATS="1")
    exe = root / "speed/bin/veltc" if arm == "O3" else new
    log = work / f"{path.name}.log"
    src = root / "new" / inputs[name] if name in servers else rows[name]
    if name == "http_hello":
        src = src.parent / "port.velt"
        src.write_text((src.parent / "http_hello.velt").read_text().replace("port: 8080", "port: 0"))
    run([exe, "build", "--release", src, "-o", path], e, src.parent, log)
    found = re.search(r"hooks/(sched\w*|program_thread): object found", log.read_text())
    print(path.name, "found" if found else "absent", path.stat().st_size, flush=True)
    return path


def requests(p, name, count, log):
    deadline = time.monotonic() + 60
    while True:
        match = re.search(r"listening on http://127.0.0.1:(\d+)", log.read_text())
        if match:
            break
        assert p.poll() is None and time.monotonic() < deadline, log
        time.sleep(0.01)
    conn = http.client.HTTPConnection("127.0.0.1", int(match[1]), timeout=10)
    for i in range(count):
        if i == 100:
            start = time.perf_counter()
        conn.request("GET", "/" if name == "http_hello" else "/stats")
        r = conn.getresponse()
        data = r.read()
        assert r.status == 200
        if name == "http_hello":
            assert data == b"Hello, World!", data
        else:
            assert json.loads(data) == dict(connections=0, rooms=0, messages=0)
    elapsed = time.perf_counter() - start
    conn.close()
    return elapsed * 1e6 / (count - 100)


def sample(name, path, cg=False, count=1100):
    tag = f"{path.name}-{count}" if name in servers else path.name
    capture = work / (tag + ".cg")
    cmd = ["valgrind", "--tool=cachegrind", "--cache-sim=no",
           "--cachegrind-out-file=" + str(capture)] if cg else []
    cmd.append(str(path))
    if name == "chat":
        cmd.append("0")
    log = work / (tag + ".txt")
    with log.open("wb") as stream:
        start = time.perf_counter()
        p = subprocess.Popen(cmd, start_new_session=True, cwd=work, stdout=stream, stderr=stream)
        assert p.pid > 1
        try:
            if name in servers:
                ms = requests(p, name, count, log)
                os.killpg(p.pid, signal.SIGTERM)
                p.wait(timeout=10)
                assert p.returncode in (0, -signal.SIGTERM), p.returncode
            else:
                p.communicate(timeout=600 if cg else 90)
                ms = (time.perf_counter() - start) * 1000
                assert not p.returncode, (tag, p.returncode)
        finally:
            if p.poll() is None:
                os.killpg(p.pid, signal.SIGKILL)
                p.wait()
    data = log.read_text()
    assert "debug-alloc:" not in data, log
    if cg:
        value = int(re.search(r"I\s+refs:\s+([0-9,]+)", data)[1].replace(",", ""))
        print("Ir", tag, value, flush=True)
        return value
    return ms, data


def compare(name):
    paths = {a: build(name, a) for a in arms}
    ir = {}
    for a in ("base", "B", "O3"):
        path = paths[a]
        value = sample(name, path, True)
        if name in servers:
            value = (value - sample(name, path, True, 200)) / 900
        ir[a] = value
    print(name, "Ir", ir, flush=True)
    times = {a: [] for a in arms}
    expected = None
    for i in range(int(os.getenv("ROUNDS", 15))):
        for a in arms[i % 4:] + arms[:i % 4]:
            ms, data = sample(name, paths[a])
            if name not in timed_output and name not in servers:
                if expected is None:
                    expected = data
                assert expected == data, (name, a, expected[:100], data[:100])
            times[a].append(ms)
    print(name, "us/req" if name in servers else "ms",
          *[f"{a} {min(t):.3f}/{statistics.median(t):.3f}" for a, t in times.items()], flush=True)
    (work / f"{name}.json").write_text(json.dumps(dict(ir=ir, times=times)))


if __name__ == "__main__":
    for name in sys.argv[1:] or [*rows, *servers]:
        try:
            compare(name)
        except Exception:
            import traceback
            traceback.print_exc()
            print(name, "FAILED", flush=True)
