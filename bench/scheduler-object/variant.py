"""Measure the linked object with inlinable hooks supplied to LLVM on three hot rows."""
import json
from pathlib import Path
import shutil
import signal
import sys

from build import compiler, env, root, run
import runs
import facts

signal.signal(signal.SIGALRM, runs.expired)
arm = sys.argv[1]
home = root / (arm + "-runtime")
if not home.exists():
    shutil.copytree(root / "warm", home, symlinks=True)
pair = next((root / arm / "lib/hooks").glob("*/lang_hooks_sched.o")).read_bytes()
assert pair.startswith(b"veltpair")
plain = pair[16:16 + int.from_bytes(pair[8:16], "little")]
for name in sys.argv[2:] or ("await_deep", "fanout_all", "chan_wake"):
    if arm == "solo":
        facts.verify(name)
    src = runs.rows[name]
    path = runs.work / (name + "-" + arm)
    e = env(arm, home, root / ("ir-" + path.name))
    log = runs.work / (path.name + ".log")
    run([compiler(arm), "build", "--release", src, "-o", path], e, src.parent, log)
    assert "program_thread: object found" in log.read_text()
    assert any(p.read_bytes() == plain for p in Path(str(path) + ".std").glob("hook*.o"))
    print(name, "size", path.stat().st_size, flush=True)
    value = runs.sample(name, path, True)
    base = json.loads((runs.work / (name + ".ir.json")).read_text())["base"]
    assert runs.sample(name, path)[1] == (runs.work / (name + "-base.txt")).read_text()
    print(name, arm, base, value, round(100 * (value / base - 1), 2), flush=True)
