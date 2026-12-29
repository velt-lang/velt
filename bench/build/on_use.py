#!/usr/bin/env python3
"""How much std a warm check and debug build load after an edit, on Linux (#7066).

    python3 bench/build/on_use.py WORK BASE NEW [--icount PATH] [--rounds 5]

BASE and NEW are isolated installs, each with a default toolchain and a cache
warmed by its own bin/velt cache warm. WORK must be a new directory. Use the
same VELT_ZIG for both. Optional icount counts user instructions including
children and writes "icount N instructions" to stderr. RSS is in KiB.
"""
import argparse
import csv
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[2]


def sources(work):
    for name in ("hello", "sync_fs", "async_fs"):
        yield name, work / (name + ".velt"), (ROOT / f"bench/build/programs/{name}.velt").read_text()
    yield "regex", work / "regex.velt", 'console.log(/ab+c/.test("abbbc"));\n'
    for name in ("wordfreq", "order", "order_root"):
        src = ("examples/wordfreq.velt" if name == "wordfreq" else
               f"tests/golden/std/promise_combinators_{name}.velt")
        yield name, work / (name + ".velt"), (ROOT / src).read_text()
    examples = work / "examples"
    examples.mkdir()
    shutil.copyfile(ROOT / "examples/package.velt", examples / "package.velt")
    shutil.copytree(ROOT / "packages/http-server", work / "packages/http-server",
                    ignore=shutil.ignore_patterns("target"))
    yield "http_hello", examples / "http_hello.velt", (ROOT / "examples/http_hello.velt").read_text()


def buffer_controls(work):
    """Controls with no Buffer, including dynamic array calls (#7885)."""
    yield "hello", work / "hello.velt", 'console.log("hello");\n'
    parts = "".join(f"""class Part{i} {{ n: number = {i}; name: string; constructor(name: string) {{ this.name = name; }}
  area(k: number): number {{ return this.n * k + {i}; }}
  text(): string {{ return `${{this.name}}-${{this.n}}`; }} }}
function use{i}(xs: number[]): number {{
  const p = new Part{i}("p{i}");
  let sum = 0;
  for (const x of xs) {{
    if (x > {i}) {{ sum += p.area(x); }} else {{ sum -= x; }}
  }}
  return sum + p.text().length;
}}
""" for i in range(15))
    parts += "const xs = [1, 5, 9, 14, 20];\nlet all = 0;\n"
    parts += "".join(f"all += use{i}(xs);\n" for i in range(15))
    yield "plain200", work / "plain200.velt", parts + "console.log(all);\n"
    name = "any_array_methods.velt"
    yield "any", work / name, (ROOT / "tests/golden/lang" / name).read_text()
    yield "arraytext", work / "arraytext.velt", """const b: any = [1, 2, 3, 4];
let n = 0;
for (let i = 0; i < 5000; i++) n += String(b).length;
console.log(n);
"""


def binary_size(path):
    sections = subprocess.check_output(["size", "-A", path], text=True)
    text = next(line.split()[1] for line in sections.splitlines() if line.startswith(".text "))
    return text, path.stat().st_size


def wait_for_unit(tool):
    """Wait for this install's package unit before counting an edit."""
    deadline = time.monotonic() + 330
    while True:
        for exe in Path("/proc").glob("[0-9]*/exe"):
            try:
                running = exe.readlink().is_relative_to(tool)
            except OSError:
                continue
            if running:
                break
        else:
            return
        if time.monotonic() > deadline:
            raise TimeoutError(tool)
        time.sleep(0.1)


def measure(args, name, path, mode, side, index, report):
    tool = getattr(args, side)
    env = dict(os.environ, HOME=str(args.work / side), VELT_HOME=str(tool), VELT_LINKER="bundled")
    command = [tool / "bin/velt", mode, "-v", path]
    if mode == "build":
        command.extend(["-o", args.work / side / name])
    if report:
        env["VELT_UNITS_SAY"] = "1"
    elif args.icount:
        command.insert(0, args.icount)
    log = args.work / side / f"{name}-{mode}-{index}.log"
    with log.open("wb") as stream:
        child = subprocess.Popen(command, env=env, cwd=args.work, stdout=stream, stderr=stream)
        _, status, usage = os.wait4(child.pid, 0)
        child.returncode = os.waitstatus_to_exitcode(status)
    text = log.read_text()
    if child.returncode or re.search("pinned zig|not counted|not running|warning:", text, re.I):
        raise RuntimeError(f"check {log}")
    lines = re.search(r"(\d+) std lines loaded", text)
    count = re.search(r"icount (\d+) instructions", text)
    if not lines or (not report and args.icount and not count):
        raise RuntimeError(f"missing measurement in {log}")
    if report:
        if "making the unit in the background" in text:
            wait_for_unit(tool)
        if "std's unit loaded from disk" in text:
            return "unit"
        if "checked whole" in text:
            return "whole"
        raise RuntimeError(f"unknown route in {log}")
    return lines[1], count[1] if count else "", usage.ru_maxrss


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("work", "base", "new"):
        parser.add_argument(key, type=Path)
    parser.add_argument("--rounds", default=5, type=int)
    parser.add_argument("--buffer-controls", action="store_true",
                        help="measure hello, plain200, any_array_methods and arraytext with ELF sizes")
    parser.add_argument("--icount", type=Path)
    args = parser.parse_args()
    args.work = args.work.resolve()
    args.work.mkdir()
    sides = ["base", "new"]
    for side in sides:
        setattr(args, side, getattr(args, side).resolve())
        (args.work / side).mkdir()
    writer = csv.writer(sys.stdout)
    extra = ["text_bytes", "file_bytes"] if args.buffer_controls else []
    writer.writerow(["program", "action", "side", "round", "route", "std_lines", "instructions", "rss_kib", *extra])
    programs = buffer_controls if args.buffer_controls else sources
    for name, path, src in programs(args.work):
        for mode in ("check", "build"):
            routes = {}
            for i in range(-3, args.rounds):
                at = src.index("console.log(")
                path.write_text(src[:at] + f'console.log("edit {i}"); ' + src[at:])
                for side in sides if i % 2 else reversed(sides):
                    if i < 0:
                        routes[side] = measure(args, name, path, mode, side, i, True)
                    else:
                        row = measure(args, name, path, mode, side, i, False)
                        if args.buffer_controls:
                            row += binary_size(args.work / side / name) if mode == "build" else ("", "")
                        writer.writerow([name, mode, side, i, routes[side], *row])
                        sys.stdout.flush()


if __name__ == "__main__":
    main()
