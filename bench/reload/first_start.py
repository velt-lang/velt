"""First start in a new project with one large source file, or the HTTP example.

Run on Linux from the checkout with a separate warmed build cache per compiler.
  WORK=<new directory> python3 bench/reload/first_start.py <velt> 4000
Repeat at 8000, 16000 and http_hello. Use --check to measure velt check alone.
Use --opens separately to check the package cache reads with strace.
Use a new WORK path each time so that no run can use the previous program's types.
"""
import argparse
import os
from pathlib import Path
import shutil
import signal
import subprocess as sp
import time


def write_program(root, case):
    if case == "http_hello":
        src = Path("examples/http_hello.velt")
        (root / "examples").mkdir()
        shutil.copy("examples/package.velt", root / "examples")
        package = Path("packages/http-server")
        shutil.copytree(package / "src", root / package / "src")
        shutil.copy(package / "package.velt", root / package)
        (root / src).write_text(src.read_text().replace("port: 8080", "port: 0"))
        return src
    n = int(case)
    src = Path("src/heavy.velt")
    (root / "src").mkdir()
    with (root / src).open("w") as out:
        print("type T = { a: f64 };", file=out)
        for i in range(n):
            print(f"function f{i}(t: T): f64 {{", file=out)
            print(f"  return [t.a, {i}.0].map((x) => x * t.a).length;", file=out)
            print("}", file=out)
        print('import { writeFileSync } from "velt/fs";', file=out)
        print("async function main() {", file=out)
        print("  const t: T = { a: 1.0 };", file=out)
        print('  writeFileSync("first", `${f' + str(n - 1) + '(t)}`);', file=out)
        print("  await sleep(600000);\n}", file=out)
    return src


def run(root, command, case, check):
    log = root / "output"
    with log.open("w") as out:
        p = sp.Popen(command, cwd=root, stdin=sp.PIPE, stdout=out,
                     stderr=sp.STDOUT, start_new_session=True)
        try:
            if check:
                if p.wait(timeout=240):
                    raise RuntimeError(log.read_text())
                return
            deadline = time.monotonic() + 240
            while time.monotonic() < deadline and p.poll() is None:
                text = log.read_text(errors="replace")
                if "velt dev: build failed" in text:
                    break
                if "velt dev: started" in text:
                    if case == "http_hello":
                        if "listening on http" in text:
                            return
                    elif (root / "first").is_file() and (root / "first").read_text() == "2":
                        return
                time.sleep(0.01)
            raise RuntimeError(log.read_text())
        finally:
            if p.poll() is None and p.pid > 1:
                os.killpg(p.pid, signal.SIGINT)
                try:
                    p.wait(timeout=15)
                except sp.TimeoutExpired:
                    os.killpg(p.pid, signal.SIGKILL)
                    p.wait()
                    raise
            print(log.read_text())


parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("velt", type=Path)
parser.add_argument("case")
mode = parser.add_mutually_exclusive_group()
mode.add_argument("--check", action="store_true")
mode.add_argument("--opens", action="store_true")
args = parser.parse_args()
root = Path(os.environ["WORK"]).resolve()
root.mkdir()
src = write_program(root, args.case)
action = ["check"] if args.check else ["dev", "--timings"]
command = [args.velt.resolve(), *action, src]
if args.opens:
    trace = root / "trace"
    command = ["strace", "-f", "-qq", "-e", "trace=openat", "-s", "512", "-o", trace, *command]
run(root, command, args.case, args.check)
if args.opens:
    opened = trace.read_text(errors="replace").splitlines()
    if not any("/counted/" in line for line in opened):
        raise RuntimeError("no lookups in the build cache")
    reads = sum("/counted-start/" in line for line in opened)
    print(f"{args.case}: {reads} package starter opens")
    if (reads > 0) != (args.case == "http_hello"):
        raise RuntimeError("expected package lookups only for http_hello")
