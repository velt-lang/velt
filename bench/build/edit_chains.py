#!/usr/bin/env python3
"""Edits as a user makes them: does a debug build over a used cache give what one from nothing gives?

    bench/build/edit_chains.py VELT WORK [--jobs N] [--list FILE] PROGRAM[:EDITED][@first|@last]...

For each program, in one place and over one build cache: a build, then five edits, each on top of
the one before: a string, a function's body, a new import from std, an error put in, the error
taken out. After each step the user's build (no VELT_ variable set but the cache's) is compared
with one from nothing (`VELT_UNITS=off`, no build cache): the exit code and whole text of the
build, then the exit code, output and error output of the program under the checking allocator.

PROGRAM is a path in this checkout, whose packages, examples and goldens are copied to WORK/repo and
edited there; EDITED is the file of the program to edit, when it is not PROGRAM itself. The function
edited is `main`, else the file's first; with `@first` or `@last` the file's first or last, for a
program whose check depends on the order of its functions. The build
cache is `VELT_BUILD_CACHE` and `VELT_HOME` as they are set: fill it with `velt cache warm` first,
after the last build of VELT. `VELT_ZIG` is passed on.

A row per step goes to WORK/steps.tsv: program, step, result, how the user's build went (`unit`:
from std's unit; `whole`), its exit code, the milliseconds of both builds, whether the output
changed since the step before, and a note. Results: `same`; `DIFF BUILD` and `DIFF RUN`; `ALLOC` (an
allocator report); `varies` (the program's output differs from run to run). Texts and outputs that
differ are kept in WORK/w/<program>. The exit code is 1 when a step differs.

An edit that a run doesn't reach shows only in the error steps: see how many rows of `string` and
`body` say `changed`.
"""

import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
COPIED = ["packages", "examples", "tests/golden"]
# Servers that stop after a time: their port and variable, and the requests each run answers. They
# run one at a time, and no other program given may listen on their ports.
SERVERS = {
    "examples/http_hello.velt": (8080, "VELT_HELLO_SECONDS", [["/"], ["/json"]]),
    "examples/todo_api.velt": (
        8090,
        "VELT_TODO_SECONDS",
        [["/todos", "-d", '{"title":"x"}'], ["/todos"], ["/nothing"]],
    ),
}
FUNCTION = r"^(?:export )?(?:async )?function\*? {}(?:<[^\n>]*>)?\([^\n]*\{{\n"
IMPORT = 'import { timingSafeEqual as editedEqual } from "velt/crypto";\n'
BODY = '  console.log("edited body");\n'
USE = "  console.log(editedEqual([1 as u8], [1 as u8]));\n"
WRONG = '  const editedWrong: number = "text";\n'

server_lock = threading.Lock()
rows_lock = threading.Lock()


def edits(text, which=""):
    """The steps: each one's name and the edited file's text."""
    m = re.search(r'console\.log\(\s*(["`])', text)
    if m:
        string = text[: m.end()] + "edited " + text[m.end() :]
    else:
        string = text.rstrip("\n") + '\nconst editedText = "edited";\n'
    functions = list(re.finditer(FUNCTION.format(r"\w+"), string, re.M))
    main = re.search(FUNCTION.format("main"), string, re.M)
    f = functions[-1 if which == "last" else 0] if functions else None
    f = main if main and not which else f

    def with_lines(lines):
        if f:
            return string[: f.end()] + lines + string[f.end() :]
        # A program without functions: one of its own, called last.
        return string.rstrip("\n") + "\nfunction editedFn(): void {\n" + lines + "}\neditedFn();\n"

    imported = IMPORT + with_lines(BODY + USE)
    return [
        ("build", text),
        ("string", string),
        ("body", with_lines(BODY)),
        ("import", imported),
        ("error", IMPORT + with_lines(BODY + USE + WRONG)),
        ("error out", imported),
    ]


class Chains:
    def __init__(self, velt, work):
        self.velt, self.work, self.repo = velt, work, work / "repo"
        kept = ("VELT_BUILD_CACHE", "VELT_HOME", "VELT_ZIG")
        self.env = {k: v for k, v in os.environ.items() if k in kept or not k.startswith("VELT_")}
        self.rows = open(work / "steps.tsv", "w")
        self.failed = False

    def row(self, *cells):
        with rows_lock:
            line = "\t".join(str(c) for c in cells)
            print(line, file=self.rows, flush=True)
            print(line, flush=True)

    def build(self, program, exe, env):
        start = time.monotonic()
        try:
            p = subprocess.run(
                [self.velt, "build", self.repo / program, "-o", exe],
                env={**self.env, **env},
                cwd=exe.parent,
                stdin=subprocess.DEVNULL,
                capture_output=True,
                text=True,
                errors="replace",
                timeout=300,
            )
            code, text = p.returncode, p.stderr
        except subprocess.TimeoutExpired:
            code, text = "timeout", ""
        said = [line for line in text.split("\n") if line.startswith("velt-units:")]
        # What differs between any two builds: the output's name, and a line said once per machine.
        rest = [
            line.replace(str(exe), "<exe>")
            for line in text.split("\n")
            if not line.startswith("velt-units:") and "Building the C runtime" not in line
        ]
        return code, "\n".join(rest), said, int((time.monotonic() - start) * 1000)

    def run(self, program, exe):
        """The program's exit code, what it wrote, and whether the allocator reported something."""
        env = {**self.env, "VELT_DEBUG_ALLOC": "1", "VELT_SCRIPT": str(self.repo / program)}
        if program in SERVERS:
            return self.serve(exe, env, *SERVERS[program])
        try:
            p = subprocess.run(
                [exe],
                env=env,
                cwd=(self.repo / program).parent,
                stdin=subprocess.DEVNULL,
                capture_output=True,
                text=True,
                errors="replace",
                timeout=30,
            )
            wrote = p.stdout + "\n-- stderr\n" + p.stderr.replace(str(exe), "<exe>")
            return p.returncode, wrote, "velt debug-alloc:" in p.stderr
        except subprocess.TimeoutExpired:
            return "runs on", "", False

    def serve(self, exe, env, port, seconds, requests):
        # A directory of its own: a server that keeps a file would find the other build's. What it
        # writes goes to files there: lines read from a pipe before `communicate` can be lost.
        with server_lock, tempfile.TemporaryDirectory(dir=exe.parent) as directory:
            out, err = Path(directory, "server.out"), Path(directory, "server.err")
            with open(out, "w") as o, open(err, "w") as e:
                p = subprocess.Popen(
                    [exe], env={**env, seconds: "2"}, cwd=directory, stdout=o, stderr=e
                )
                end = time.monotonic() + 10
                while "http://" not in out.read_text() and p.poll() is None and time.monotonic() < end:
                    time.sleep(0.01)
                got = []
                for path, *more in requests:
                    url = f"http://127.0.0.1:{port}{path}"
                    curl = ["curl", "-s", "--noproxy", "*", "-m", "5", "-w", " %{http_code}\n"]
                    answer = subprocess.run([*curl, url, *more], capture_output=True, text=True)
                    got.append(answer.stdout)
                try:
                    code = p.wait(timeout=20)
                except subprocess.TimeoutExpired:
                    p.kill()
                    code = p.wait()
            return code, out.read_text() + "".join(got), "velt debug-alloc:" in err.read_text()

    def compare(self, program, user, fresh, directory, step):
        """The result of running both builds, and the user's output."""
        a, b = self.run(program, user), self.run(program, fresh)
        if a[2] or b[2]:
            return "ALLOC", f"user {a[2]}, from nothing {b[2]}", a[1]
        if a == b:
            return "same", "runs on" if a[0] == "runs on" else "", a[1]
        more = [{self.run(program, exe)[:2] for _ in range(3)} for exe in (user, fresh)]
        (directory / f"{step}.user.out").write_text(a[1])
        (directory / f"{step}.fresh.out").write_text(b[1])
        if (more[0] | {a[:2]}) & (more[1] | {b[:2]}) or min(map(len, more)) > 1:
            return "varies", f"exit {a[0]} and {b[0]}", a[1]
        return "DIFF RUN", f"exit {a[0]} and {b[0]}", a[1]

    def chain(self, arg):
        files, _, which = arg.partition("@")
        program, _, edited = files.partition(":")
        path = self.repo / (edited or program)
        original = path.read_text()
        directory = self.work / "w" / re.sub(r"\W", "_", arg)
        directory.mkdir(parents=True, exist_ok=True)
        user, fresh = directory / "user", directory / "fresh"
        nothing = {"VELT_UNITS": "off", "VELT_BUILD_CACHE": "off"}
        last = None
        try:
            for i, (step, text) in enumerate(edits(original, which)):
                path.write_text(text)
                code, said, units, ms = self.build(program, user, {"VELT_UNITS_SAY": "1"})
                code0, said0, _, ms0 = self.build(program, fresh, nothing)
                whole = any("whole" in u or "can't serve" in u for u in units)
                unit = any("loaded from disk" in u for u in units) and not whole
                result, note, seen = "same", "", ""
                if (code, said) != (code0, said0):
                    result, note = "DIFF BUILD", f"exit {code} and {code0}"
                    (directory / f"{i}.user.txt").write_text(said)
                    (directory / f"{i}.fresh.txt").write_text(said0)
                elif code == 0:
                    result, note, out = self.compare(program, user, fresh, directory, i)
                    seen = "" if last is None else "changed" if out != last else "as before"
                    last = out
                if result in ("DIFF BUILD", "DIFF RUN", "ALLOC"):
                    self.failed = True
                side = "unit" if unit else "whole"
                self.row(arg, step, result, side, code, ms, ms0, seen, note)
                if step == "build" and code != 0:
                    self.row(arg, "does not build here, no edits", said.strip().split("\n")[0][:200])
                    break
        except Exception as e:  # one program's trouble must not end the others' chains
            self.failed = True
            self.row(arg, "SCRIPT ERROR", repr(e)[:300])
        finally:
            path.write_text(original)


def copied(work):
    """The directory `work`, with a copy of the checkout's programs in it."""
    work.mkdir(parents=True, exist_ok=True)
    work = work.resolve()
    for d in COPIED:
        if not (work / "repo" / d).exists():
            shutil.copytree(ROOT / d, work / "repo" / d, symlinks=True)
    return work


def together(repo, programs):
    """The programs in groups, each group's one after another: a chain that edits a module would
    change the program of another chain that builds it, so those of a package with such an edit are
    one group."""

    def package(program):
        dirs = (repo / program).parents
        return next((d for d in dirs if (d / "package.velt").exists() or d == repo), repo)

    programs = [(arg, arg.partition("@")[0].partition(":")) for arg in programs]
    modules = {package(program) for _, (program, colon, _) in programs if colon}
    groups = {}
    for arg, (program, _, _) in programs:
        key = package(program) if package(program) in modules else program
        groups.setdefault(key, []).append(arg)
    return list(groups.values())


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    p.add_argument("velt", type=Path)
    p.add_argument("work", type=Path)
    p.add_argument("--jobs", type=int, default=4)
    p.add_argument("--list", type=Path, help="a file of programs, one a line")
    p.add_argument("programs", nargs="*")
    a = p.parse_args()
    programs = a.programs + (a.list.read_text().split() if a.list else [])
    work = copied(a.work)
    chains = Chains(a.velt.resolve(), work)
    with ThreadPoolExecutor(a.jobs) as pool:
        list(pool.map(lambda args: [chains.chain(x) for x in args], together(work / "repo", programs)))
    sys.exit(1 if chains.failed else 0)


if __name__ == "__main__":
    main()
