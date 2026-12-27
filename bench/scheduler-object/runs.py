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
arms = ["base", "copy", "B", "full"]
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
    e = env("B" if arm == "full" else arm, root / ("full-home" if arm == "full" else "run-home"))
    e.update(VELT_STD_OBJECT_STATS="1")
    exe = root / "fast/bin/veltc" if arm == "full" else new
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


def run_env(name):
    if name == "timers_churn_yield":
        return dict(os.environ, VELT_THREADS="4")
    return os.environ


def sample(name, path, cg=False, count=1100):
    tag = f"{path.name}-{count}" if name in servers else path.name
    capture = work / (tag + ".cg")
    cmd = ["valgrind", "--tool=cachegrind", "--cache-sim=no",
           "--cachegrind-out-file=" + str(capture)] if cg else []
    cmd.append(str(path))
    if name == "chat":
        cmd.append("0")
    log = work / (tag + (".cg.txt" if cg else ".txt"))
    with log.open("wb") as stream:
        start = time.perf_counter()
        p = subprocess.Popen(cmd, start_new_session=True, cwd=work, stdout=stream, stderr=stream,
                             env=run_env(name))
        assert p.pid > 1
        try:
            if name in servers:
                ms = requests(p, name, count, log)
                os.killpg(p.pid, signal.SIGTERM)
                p.wait(timeout=10)
                assert p.returncode in (0, -signal.SIGTERM), p.returncode
            else:
                # wait(timeout=...) polls in steps up to 50 ms, rounding short rows.
                signal.alarm(600 if cg else 90)
                try:
                    p.wait()
                    ms = (time.perf_counter() - start) * 1000
                finally:
                    signal.alarm(0)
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
    record = work / f"{name}.ir.json"
    reuse = os.getenv("CLOCK_ONLY") or os.getenv("RESUME_IR")
    ir = json.loads(record.read_text()) if reuse and record.exists() else {}
    for a in ("base", "B", "full"):
        if a in ir:
            continue
        assert not os.getenv("CLOCK_ONLY"), (name, a)
        path = paths[a]
        value = sample(name, path, True)
        if name in servers:
            value = (value - sample(name, path, True, 200)) / 900
        ir[a] = value
    ir = {a: ir[a] for a in ("base", "B", "full")}
    print(name, "Ir", ir, flush=True)
    record.write_text(json.dumps(ir))
    if os.getenv("IR_ONLY"):
        return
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


def expired(signum, frame):
    raise TimeoutError("program exceeded the run limit")


if __name__ == "__main__":
    signal.signal(signal.SIGALRM, expired)
    for home in ("run-home", "full-home"):
        if not (root / home).exists():
            shutil.copytree(root / "warm", root / home, symlinks=True)
    first = ["await_chain", "await_deep", "fanout_all", "channel_pipeline", "chan_wake", "hot_loop"]
    first.extend(k for k in rows if k.startswith("inline_all"))
    failed = []
    for name in sys.argv[1:] or [*first, *(k for k in rows if k not in first), *servers]:
        try:
            if (work / f"{name}.json").exists() and len(sys.argv) == 1 and not (
                os.getenv("CLOCK_ONLY") or os.getenv("RESUME_IR")
            ):
                continue
            compare(name)
        except Exception:
            import traceback
            traceback.print_exc()
            print(name, "FAILED", flush=True)
            failed.append(name)
    if failed:
        sys.exit(f"failed: {failed}")
