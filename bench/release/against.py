#!/usr/bin/env python3
"""The compiler against the last release (#7816): checks, debug builds and release builds of a fixed set
of programs, each as a user runs it, by both compilers in turn. One table, and exit code 1 when a row is
worse than the release by more than the noise of that row, or when a row is missing.

    against.py --old PREFIX --new PREFIX --out DIR [--set small|all] [--programs a,b] [--commands check,...]
               [--states first,...] [--cores 1,4] [--measure clock|instructions] [--rounds N]
               [--accepted FILE] [--md FILE]

PREFIX is a toolchain as it is installed (what scripts/package.sh makes, or a release's archive unpacked):
`bin/`, `lib/`, `std/`. What the release's programs need of the repository (the http-server package) is
taken from the commit the release was made from (`--old-ref`, the tag of the version it says), for the new
one from this checkout.

Rows are program x command x state x cores:
- commands: `check`, `build`, `release` (`build --release`);
- states: `first`, the first command after the installation, with an empty home; and, in a home that has
  built the program before and has nothing left to do in the background, `text` (another text in a line),
  `line` (a line more in a function) and `function` (a function more). Every edit is new to its compiler;
- cores: what the compiler and all it starts may run on.

`clock` measures the wall time, the processor time, the peak memory and the size of what was built;
`instructions` counts those of the compiler and all it starts with cachegrind (slow, but the same on a busy
machine). Both sides build at the same path, take turns, and are followed by a turn of the release once
more, under another name: how far that lies from the release is the noise of the row. A row that looks
worse by the clock is measured again, twice as long, and that counts.

A program that is built is run, and has to print or answer what it should. A row that fails, a home that is
empty where it should be full, or a toolchain that lacks what its version ships is an error, never a row
left out (`Broken`).

`--accepted`: losses somebody took on: a line each, `row<TAB>most, in percent<TAB>until version<TAB>who<TAB>
why`; one whose version is out no longer counts.
"""
import argparse
import dataclasses
import json
import os
import random
import re
import resource
import shutil
import signal
import statistics
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
SCALE = REPO / "bench" / "compile" / "scale"
COMMANDS = ("check", "build", "release")
STATES = ("first", "text", "line", "function")
# What is measured, its unit, and the least difference that counts as one, in that unit.
MEASURES = {"clock": (("wall", "ms", 3), ("cpu", "ms", 5), ("peak", "MB", 4), ("size", "KB", 1)),
            "instructions": (("instructions", "M", 1),)}
# A row's noise is never taken as less than this, in percent.
LEAST_NOISE = {"wall": 1.0, "cpu": 1.0, "peak": 1.0, "size": 0.2, "instructions": 0.3}
# What a toolchain ships that its first commands start from, by the version that began to.
SHIPPED = (((0, 7), "lib/generate-host"), ((0, 7), "lib/hooks"), ((0, 7), "lib/std-snapshot"), ((0, 7), "lib/std-unit"))
LIMIT = 1800


class Broken(Exception):
    """A row that can't be measured as it says."""


@dataclasses.dataclass
class Program:
    name: str
    # Its file in the tree both compilers build in, and what makes it: a file of `programs/`, a path of
    # the repository, or a generator's arguments.
    file: str
    made: tuple
    small: bool = False
    port: int = 0
    # Asked of a server: a path and what it answers. Of any other: what it prints.
    says: str = ""
    path: str = "/"


PROGRAMS = [
    Program("hello", "small/hello.velt", ("file",), True, says="hello"),
    Program("readfile", "small/readfile.velt", ("file",), True, says="from 1999 to 2024, 7 times"),
    Program("wordfreq", "small/wordfreq.velt", ("file",), True, says="the: 4"),
    Program("regex", "small/regex.velt", ("file",), True, says="the year N and N"),
    Program("json", "small/json.velt", ("file",), True, says='{"name":"pen","price":2.5,"tags":["a","b"]}'),
    Program("http_hello", "examples/http_hello.velt", ("file",), True, 8080, "Hello, World!"),
    Program("regex_server", "examples/regex_server.velt", ("file",), True, 8070,
            '{"page":"12","years":["1999","2024"],"text":"from N to N, N times\\n"}', "/years/12"),
    Program("service_20k", "service_20k/main.velt", ("app.py", "20000")),
    Program("service_100k", "service_100k/main.velt", ("app.py", "100000")),
    Program("classes_20k", "classes_20k/main.velt", ("gen.py", "20000")),
    Program("classes_100k", "classes_100k/main.velt", ("gen.py", "100000")),
    Program("ui", "ui/main.velt", ("ui.py", "60")),
]


def fail(text):
    sys.exit(f"error: {text}")


def output(*cmd, **more):
    return subprocess.run([str(c) for c in cmd], check=True, capture_output=True, text=True, **more).stdout


class Side:
    """One compiler, its tree of programs and its homes."""

    def __init__(self, name, prefix, ref, out, programs):
        self.name, self.prefix, self.dir = name, Path(prefix).resolve(), out / name
        self.exe = self.prefix / "bin" / "velt"
        if not self.exe.exists():
            fail(f"{self.prefix}: no bin/velt")
        said = output(self.exe, "--version", env=self.env(out))
        number = re.search(r"\d+\.\d+\.\d+", said)
        if not number:
            fail(f"{self.exe} --version says no version: {said}")
        self.version = number[0]
        have = tuple(int(n) for n in self.version.split(".")[:2])
        for since, what in SHIPPED:
            if have >= since and not any((self.prefix / what).glob("*")):
                fail(f"{self.prefix} is of {self.version} and has no {what}: its first commands would be slower "
                     "than a user's")
        # A development version is the next one's.
        self.ref = ref or f"v{self.version}"
        self.tree = self.dir / "tree"
        self.put(programs)
        self.text = {p.name: (self.tree / p.file).read_text() for p in programs}
        self.edits = 0

    def put(self, programs):
        shutil.rmtree(self.tree, ignore_errors=True)
        self.tree.mkdir(parents=True)
        # The package, and the manifest of the programs that use it.
        what = ["packages/http-server", "examples/package.velt"]
        archive = subprocess.run(["git", "-C", REPO, "archive", self.ref, *what], capture_output=True)
        if archive.returncode:
            fail(f"no {what} at {self.ref}: {archive.stderr.decode()}")
        subprocess.run(["tar", "-x", "-C", self.tree], input=archive.stdout, check=True)
        for p in programs:
            to = self.tree / p.file
            to.parent.mkdir(parents=True, exist_ok=True)
            if p.made[0] == "file":
                own = HERE / "programs" / f"v{self.version}" / to.name
                shutil.copy(own if own.exists() else HERE / "programs" / to.name, to)
                shutil.copy(HERE / "programs" / "notes.txt", to.parent)
            else:
                output(sys.executable, SCALE / p.made[0], *p.made[1:], to.parent)

    def env(self, home):
        """A user's: nothing of the caller's but the tools and the way out."""
        kept = ("PATH", "LANG", "HTTPS_PROXY", "https_proxy", "SSL_CERT_FILE", "GIT_SSL_CAINFO", "CURL_CA_BUNDLE",
                "VELT_CLANG", "VELT_ZIG")
        env = {k: os.environ[k] for k in kept if k in os.environ}
        env.update(HOME=str(home), TMPDIR=str(self.dir.parent / "tmp"))
        return env


class Bench:
    def __init__(self, args, programs):
        self.args, self.out = args, Path(args.out).resolve()
        (self.out / "tmp").mkdir(parents=True, exist_ok=True)
        # The one path both build at, and the one home both have.
        self.at, self.home = self.out / "program", self.out / "home"
        for left in (self.at, self.home):
            if left.exists():
                fail(f"{left} is there: another run goes on, or one was stopped")
        old = Side("release", args.old, args.old_ref, self.out, programs)
        new = Side("new", args.new, args.new_ref or "HEAD", self.out, programs)
        # The release once more: the noise.
        again = Side("again", args.old, args.old_ref, self.out, programs)
        self.sides = [old, new, again]

    def left(self):
        """The processes of either compiler that go on: a maker of a unit, a warm-up."""
        found = []
        for pid in filter(str.isdigit, os.listdir("/proc")):
            try:
                exe = os.readlink(f"/proc/{pid}/exe")
            except OSError:
                continue
            if any(exe.startswith(f"{s.prefix}/") for s in self.sides):
                found.append(pid)
        return found

    def settle(self):
        end = time.time() + LIMIT
        while self.left():
            if time.time() > end:
                raise Broken(f"what it started in the background goes on after {LIMIT} s")
            time.sleep(0.1)

    def velt(self, side, program, command, cores, measured=None):
        """Runs one command in the shared home; what it took."""
        built = side.dir / "built"
        file = self.at / program.file
        cmd = [side.exe, "check", file] if command == "check" else [side.exe, "build", file, "-o", built]
        if command == "release":
            cmd.append("--release")
        if measured == "instructions":
            counts = side.dir / "counts"
            shutil.rmtree(counts, ignore_errors=True)
            counts.mkdir()
            cmd = ["valgrind", "--tool=cachegrind", "--cache-sim=no", "--trace-children=yes", "-q",
                   f"--cachegrind-out-file={counts}/%p", *cmd]
        cmd = ["taskset", "-c", ",".join(self.args.cpus[:cores]), *map(str, cmd)]
        before = resource.getrusage(resource.RUSAGE_CHILDREN)
        start = time.perf_counter()
        p = subprocess.Popen(cmd, cwd=file.parent, env=side.env(self.home), stdin=subprocess.DEVNULL,
                             stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        said = p.stdout.read()
        _, status, usage = os.wait4(p.pid, 0)
        p.returncode = os.waitstatus_to_exitcode(status)
        wall = time.perf_counter() - start
        after = resource.getrusage(resource.RUSAGE_CHILDREN)
        if p.returncode:
            raise Broken(f"{side.name}: velt {command} ended with {p.returncode}:\n{said[-1500:]}")
        if "uses the Cranelift backend" in said:
            raise Broken(f"{side.name}: --release was built without clang")
        if measured == "instructions":
            total = 0
            for f in counts.iterdir():
                found = re.search(r"^summary: (\d+)", f.read_text(), re.M)
                if not found:
                    raise Broken(f"{side.name}: no count in {f}")
                total += int(found[1])
            return {"instructions": total / 1e6}
        took = {"wall": wall * 1000, "peak": usage.ru_maxrss / 1024,
                "cpu": (after.ru_utime + after.ru_stime - before.ru_utime - before.ru_stime) * 1000}
        if command != "check":
            took["size"] = built.stat().st_size / 1024
        return took

    def runs_right(self, side, program, mark):
        """The program that was built does what it should, with the last edit in it."""
        built = side.dir / "built"
        cwd = (self.at / program.file).parent
        if not program.port:
            p = subprocess.run([built], cwd=cwd, capture_output=True, text=True, timeout=120)
            if p.returncode or program.says not in p.stdout or mark not in p.stdout:
                raise Broken(f"{side.name}: the program ended with {p.returncode} and printed {p.stdout[-300:]!r}")
            return
        p = subprocess.Popen([built], cwd=cwd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            url = f"http://127.0.0.1:{program.port}{program.path}"
            end = time.time() + 20
            while True:
                q = subprocess.run(["curl", "-s", "--noproxy", "*", "-m5", url], capture_output=True, text=True)
                if q.returncode == 0 or time.time() > end:
                    break
                time.sleep(0.05)
            if program.says not in q.stdout:
                raise Broken(f"{side.name}: the server answered {q.stdout[-300:]!r}")
        finally:
            p.send_signal(signal.SIGKILL)
            p.wait()

    def edit(self, side, program, state):
        """An edit of the program no run has seen; what the program prints because of it, or ''."""
        side.edits += 1
        text, mark = side.text[program.name], f"edit {side.edits} {self.stamp}"
        at = text.rindex("console.log(")
        line = text.rindex("\n", 0, at) + 1 if "\n" in text[:at] else 0
        if state == "function":
            text = f"function added{side.edits}{self.stamp}(n: number): number {{\n  return n + {side.edits};\n}}\n\n{text}" \
                if not re.search(r"^import ", text, re.M) else \
                f"{text}\nfunction added{side.edits}{self.stamp}(n: number): number {{\n  return n + {side.edits};\n}}\n"
            mark = ""
        elif state == "line":
            # A line more each time, so the ones below move.
            text = text[:line] + f'console.log("{mark}");\n' * (1 + side.edits % 3) + text[line:]
        else:
            text = text[:line] + f'console.log("{mark}"); ' + text[line:]
        (self.at / program.file).write_text(text)
        return mark

    def turn(self, side, program, command, state, cores, measured, home):
        """One command of one side in `home`, which is kept; what it took."""
        side.tree.rename(self.at)
        if state == "first":
            self.home.mkdir()
        else:
            home.rename(self.home)
        try:
            if state == "first":
                (self.at / program.file).write_text(side.text[program.name])
                mark = ""
            else:
                if not any(self.home.rglob("*")):
                    raise Broken(f"{side.name}: its home is empty where it should have built the program before")
                mark = self.edit(side, program, state)
            took = self.velt(side, program, command, cores, measured)
            if command != "check" and measured != "instructions":
                self.runs_right(side, program, "" if program.port else mark)
            self.settle()
            return took
        finally:
            (self.at / program.file).write_text(side.text[program.name])
            self.at.rename(side.tree)
            if state == "first":
                shutil.rmtree(self.home)
            else:
                self.home.rename(home)

    def full_home(self, side, program, command, cores):
        """A home in which the program was built before, with nothing left to do."""
        home = side.dir / "home"
        shutil.rmtree(home, ignore_errors=True)
        home.mkdir()
        (home / "made").write_text("")
        # Three times: the first may start a maker of a unit, and the next may take it or be told whole.
        for _ in range(3):
            self.turn(side, program, command, "text", cores, None, home)
        return home

    def row(self, program, command, state, cores, rounds):
        measured = self.args.measure
        self.stamp = f"{random.randrange(10**6):06}"
        homes = {s.name: self.full_home(s, program, command, cores) if state != "first" else None for s in self.sides}
        took = {s.name: [] for s in self.sides}
        # The first round fills the system's caches and isn't counted.
        for n in range(-1 if measured == "clock" else 0, rounds):
            order = self.sides[n % 3:] + self.sides[:n % 3]
            for s in order if n % 2 == 0 else reversed(order):
                t = self.turn(s, program, command, state, cores, measured, homes[s.name])
                if n >= 0:
                    took[s.name].append(t)
        return took


def compare(took, what, least):
    """The release's middle, the new one's, the change in percent and the noise of the row in percent."""
    values = {name: [t[what] for t in runs] for name, runs in took.items()}
    old = values["release"] + values["again"]
    middle = statistics.median(old)
    new = statistics.median(values["new"])

    def percent(a, b):
        return (a / b - 1) * 100 if b else 0.0

    # How far the middle of as many runs of the release may lie from its own: 19 of 20 drawings.
    draw = random.Random(1)
    n = len(values["new"])
    far = sorted(abs(percent(statistics.median(draw.choices(old, k=n)), middle)) for _ in range(400))
    apart = abs(percent(statistics.median(values["again"]), statistics.median(values["release"])))
    noise = max(far[379], apart, LEAST_NOISE[what], percent(middle + least, middle))
    change = percent(new, middle)
    # Worse in the best run too: a middle alone is moved by whatever else the machine did.
    best = percent(min(values["new"]), min(old))
    return middle, new, change, noise, change > noise and best > noise / 2


def accepted(path, version):
    """The losses taken on, by row: the most, in percent."""
    out = {}
    for n, line in enumerate(Path(path).read_text().splitlines() if path else [], 1):
        if not line.strip() or line.startswith("#"):
            continue
        parts = line.split("\t")
        if len(parts) != 5 or not all(p.strip() for p in parts):
            fail(f"{path}:{n}: a row, the most in percent, a version, who and why, with tabs between")
        row, most, until, _, _ = parts
        if tuple(map(int, version.split("."))) < tuple(map(int, until.lstrip("v").split("."))):
            out[row] = float(most)
    return out


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("--old", required=True)
    a.add_argument("--old-ref")
    a.add_argument("--new", required=True)
    a.add_argument("--new-ref")
    a.add_argument("--out", required=True)
    a.add_argument("--set", choices=("small", "all"), default="small")
    a.add_argument("--programs")
    a.add_argument("--commands", default=",".join(COMMANDS))
    a.add_argument("--states", default=",".join(STATES))
    a.add_argument("--cores", default="4")
    a.add_argument("--measure", choices=tuple(MEASURES), default="clock")
    a.add_argument("--rounds", type=int, default=0)
    a.add_argument("--accepted")
    a.add_argument("--md")
    args = a.parse_args()
    if sys.platform != "linux":
        fail("Linux only so far: it follows processes in /proc and pins them with taskset")
    args.rounds = args.rounds or (9 if args.measure == "clock" else 1)
    args.cpus = [str(c) for c in sorted(os.sched_getaffinity(0))]
    wanted = args.programs.split(",") if args.programs else [p.name for p in PROGRAMS if args.set == "all" or p.small]
    programs = [p for p in PROGRAMS if p.name in wanted]
    commands, states = args.commands.split(","), args.states.split(",")
    cores = [int(c) for c in args.cores.split(",")]
    for given, known in ((wanted, [p.name for p in PROGRAMS]), (commands, COMMANDS), (states, STATES)):
        unknown = [g for g in given if g not in known]
        if unknown:
            fail(f"unknown: {', '.join(unknown)} (known: {', '.join(known)})")
    if max(cores) > len(args.cpus):
        fail(f"{max(cores)} cores wanted, this machine gives {len(args.cpus)}")
    bench = Bench(args, programs)
    new_version = bench.sides[1].version
    taken = accepted(args.accepted, new_version)
    lines = ["| row | | release | new | change | noise | |", "|---|---|---:|---:|---:|---:|---|"]
    worse, broken, results = [], [], {}
    start = time.time()
    for program in programs:
        for command in commands:
            for state in states:
                for c in cores:
                    row = f"{program.name}, {command}, {state}, {c} core{'s' if c > 1 else ''}"
                    try:
                        took = bench.row(program, command, state, c, args.rounds)
                        # One that looks worse is measured again, longer, before it counts.
                        if args.measure == "clock" and any(
                                compare(took, w, least)[4] for w, _, least in MEASURES["clock"] if w in took["new"][0]):
                            print(f"again, longer: {row}", flush=True)
                            took = bench.row(program, command, state, c, args.rounds * 2)
                    except (Broken, subprocess.TimeoutExpired) as e:
                        broken.append(f"{row}: {e}")
                        lines.append(f"| {row} | | | | | | **missing** |")
                        print(f"MISSING {row}: {e}", flush=True)
                        continue
                    results[row] = took
                    for what, unit, least in MEASURES[args.measure]:
                        if what not in took["new"][0]:
                            continue
                        old, new, change, noise, is_worse = compare(took, what, least)
                        said = ""
                        if is_worse:
                            name = f"{row}, {what}"
                            if change <= taken.get(name, float("-inf")):
                                said = "accepted"
                            else:
                                said = "**worse**"
                                worse.append(f"{name}: {change:+.1f} % ({old:.0f} to {new:.0f} {unit}, noise {noise:.1f} %)")
                        elif change < -noise:
                            said = "better"
                        lines.append(f"| {row} | {what} | {old:,.0f} {unit} | {new:,.0f} {unit} | {change:+.1f} % "
                                     f"| {noise:.1f} % | {said} |")
                        print(lines[-1], flush=True)
                    (bench.out / "results.json").write_text(json.dumps(results))
    text = "\n".join(lines) + "\n"
    if args.md:
        Path(args.md).write_text(text)
    print(f"\n{len(results)} rows in {time.time() - start:.0f} s, {bench.sides[0].version} against {new_version}: "
          f"{len(worse)} worse, {len(broken)} missing")
    for w in worse + broken:
        print(f"- {w}")
    sys.exit(1 if worse or broken else 0)


if __name__ == "__main__":
    main()
