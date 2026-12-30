"""Count swaps and restarts on ten ordinary edits and their reversals.
WORK=<new folder> python3 save_mix.py <compiler> <http_hello.velt or app src folder>
For the HTTP example, run in a checkout with examples and packages. For the
UI example use an independent copy of the public app, including dependencies.
"""
import os
from pathlib import Path
import queue
import shutil
import signal
import subprocess as sp
import sys
import threading
import time

root = Path(os.environ["WORK"]).resolve()
root.mkdir()
src = Path(sys.argv[2]).resolve()
if src.is_file():
    entry = root / "examples" / src.name
    entry.parent.mkdir()
    shutil.copy(src.with_name("package.velt"), entry.parent)
    server = src.parents[1] / "packages/http-server"
    shutil.copytree(server / "src", root / "packages/http-server/src")
    shutil.copy(server / "package.velt", root / "packages/http-server")
    entry.write_text(src.read_text().replace("port: 8080", "port: 0"))
    edited = entry
    needle = 'return new Response("Hello, World!");'
    place = lambda expr: f"return new Response({expr});"
else:
    entry = src / "main.velt"
    # Keep the application alive without a display.
    entry.write_text(entry.read_text().replace("  await run(", "  await sleep(3600000);\n  await run("))
    edited = src / "hello.velt"
    needle = ">Hello from TSX</text>"
    place = lambda expr: ">{" + expr + "}</text>"

original = edited.read_text()
assert original.count(needle) == 1
cases = [("original", original)]
for name, expr, extra in [
    ("literal", '"Welcome!"', ""),
    ("body", '"Welcome" + " back!"', ""),
    ("call", '"Welcome back!".slice(1)', ""),
    ("helper", 'greeting()', 'function greeting(): string { return "Welcome"; }'),
    ("helper body", 'greeting()', 'function greeting(): string { return "Welcome back"; }'),
    ("closure", 'greeting()', 'function greeting(): string { const get = () => "Welcome"; return get(); }'),
    ("closure body", 'greeting()', 'function greeting(): string { const get = () => "Hello"; return get(); }'),
    ("std call", 'greeting()', 'function greeting(): string { const get = () => " Hello ".trim(); return get(); }'),
    ("call added", 'greeting().toUpperCase()', 'function greeting(): string { const get = () => " Hello ".trim(); return get(); }'),
    ("new literal", 'greeting().toUpperCase() + "!"', 'function greeting(): string { const get = () => " Hello ".trim(); return get(); }'),
]:
    cases.append((name, original.replace(needle, place(expr)) + extra + "\n"))

p = sp.Popen([Path(sys.argv[1]).resolve(), "dev", "--timings", entry.name],
             cwd=entry.parent, stdin=sp.PIPE, stdout=sp.PIPE, stderr=sp.STDOUT,
             text=True, start_new_session=True)
assert p.pid > 1
(root / "pid").write_text(str(p.pid))
q = queue.Queue()


def collect():
    with (root / "log").open("w") as log:
        for line in p.stdout:
            print(line.rstrip(), file=log, flush=True)
            q.put(line)
        q.put(None)


def wait(start=False):
    end = time.monotonic() + 230
    while True:
        line = q.get(timeout=max(0, end - time.monotonic()))
        assert line is not None, p.poll()
        assert "velt debug-alloc:" not in line and "velt dev: build failed" not in line, line
        if start and "velt dev: started in" in line:
            return line
        if not start and line.startswith(("velt dev: hot-swapped", "velt dev: restarted")):
            return line


def interrupt(*args):
    raise SystemExit(1)


signal.signal(signal.SIGTERM, interrupt)
threading.Thread(target=collect, daemon=True).start()
try:
    print(wait(True).strip(), flush=True)
    for i, (name, body) in enumerate(cases[1:] + cases[-2::-1], 1):
        tmp = edited.with_suffix(".tmp")
        tmp.write_text(body)
        tmp.replace(edited)
        print(i, name, wait().strip(), flush=True)
finally:
    if p.poll() is None:
        os.killpg(p.pid, signal.SIGINT)
        try:
            p.wait(timeout=15)
        except sp.TimeoutExpired:
            os.killpg(p.pid, signal.SIGKILL)
            p.wait()
