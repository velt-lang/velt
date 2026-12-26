#!/usr/bin/env python3
"""What a user waits for with a toolchain as it is downloaded: first check and build, later check,
build after an edit. Times and instructions, several toolchains taking turns. Linux x64.

usage: measure.py <work dir> <plan> --tool <name>=<toolchain dir>,sources=<dir>[,key=value]...
                                    --program <name>=<file below the sources>[,fetches] ...

plan: <state>:<runs>:<program>+<program>[:<tool>+<tool>],...
  first   check and build, nothing in the cache but the tool's `seed`
  second  a check after a check in the same cache
  edit    a build after a build and one more line in `main`
  warm    check and build in a copy of the tool's `warm` cache
keys of a tool:
  sources=<dir>    its own release's packages: an older compiler may refuse newer ones. The PROGRAM
                   has to be the same one for every tool: compare the files
  seed=<dir>       copied into the empty VELT_HOME (what a download brings); {program} is the program
  warm=<dir>       a VELT_HOME after `velt cache warm`
  env.<NAME>=<v>   set for its commands, e.g. env.VELT_UNITS=auto

A program marked `fetches` has a dependency that is fetched, or C that is built, outside the build
cache: that is done once per tool and given to every run.

Mistakes this script was written around:
- a line added at the top level of a file with `function main()` makes the file a script, and its
  main is not called: a nearly empty program is built. The line goes into main.
- a git checkout changed within the last 3 s is hashed whole at every check
  (crates/vpm/src/tree_stamp.rs): the copy is left to age first.
- 0.6.0 makes its generator program again when a warmed cache is used at another path (0.35 s):
  warm each cache at --home, keep it elsewhere, and every run gets a copy at --home;
- a cache copied with an old gc-stamp is walked whole by the next command: the copy's is new.
- a run cut off in the middle of an edit (a time limit's signal) leaves the edit in the sources:
  compare them with their release before the next run (`edited` refuses a second main, not a
  second edit).

Every run is in <work dir>/runs.tsv. Instructions are user mode's, of the command and all it
started (perf_event_open with inherit): work in the kernel is not in them.
"""
import argparse, ctypes, os, shutil, statistics, struct, subprocess, sys, time

libc = ctypes.CDLL(None, use_errno=True)
PERF_EVENT_OPEN = 298  # x86_64


def counter(pid):
    """An open counter of the user mode instructions of `pid` and its children, from its exec on."""
    flags = 1 | 1 << 1 | 1 << 5 | 1 << 6 | 1 << 12  # disabled, inherit, no kernel, no hv, on exec
    attr = bytearray(128)
    struct.pack_into("IIQQQQQ", attr, 0, 0, 128, 1, 0, 0, 0, flags)
    fd = libc.syscall(PERF_EVENT_OPEN, (ctypes.c_char * 128).from_buffer(attr), pid, -1, -1, 0)
    if fd < 0:
        raise OSError(ctypes.get_errno(), "perf_event_open")
    return fd


def run(cmd, env, cwd, log):
    """Milliseconds, instructions and exit code of one command, in a session of its own."""
    r, w = os.pipe()
    pid = os.fork()
    if pid == 0:
        os.setsid()
        os.close(w)
        os.read(r, 1)
        out = os.open(log, os.O_WRONLY | os.O_CREAT | os.O_TRUNC)
        os.dup2(out, 1)
        os.dup2(out, 2)
        os.chdir(cwd)
        os.execve(cmd[0], cmd, env)
    os.close(r)
    fd = counter(pid)
    start = time.perf_counter()
    os.write(w, b"x")
    os.close(w)
    _, status = os.waitpid(pid, 0)
    ms = (time.perf_counter() - start) * 1000
    n = struct.unpack("Q", os.read(fd, 8))[0]
    os.close(fd)
    return ms, n, os.waitstatus_to_exitcode(status)


class Tool:
    def __init__(self, text):
        self.name, rest = text.split("=", 1)
        self.root, *keys = rest.split(",")
        keys = dict(k.split("=", 1) for k in keys)
        self.sources, self.seed, self.warm = keys["sources"], keys.get("seed"), keys.get("warm")
        self.settles = "settles" in keys  # makes a unit in the background after a build
        self.env = {k[4:]: v for k, v in keys.items() if k.startswith("env.")}


def edited(text, i):
    at = "function main() {\n"
    if "function main" not in text:  # a script
        return text + f'console.log("edit {i}", {i} + 1);\n'
    assert text.count(at) == 1, "the program has one main"
    return text.replace(at, at + f'  console.log("edit {i}", {i} + 1);\n')


class Bench:
    def __init__(self, work, programs):
        self.work, self.programs = work, programs
        self.home, self.log = f"{work}/home", f"{work}/last.log"
        os.makedirs(work, exist_ok=True)

    def file(self, tool, prog):
        return f"{tool.sources}/{self.programs[prog][0]}"

    def command(self, tool, prog, what):
        f = self.file(tool, prog)
        out = ["-o", self.home + "/out"] if what == "build" else []
        return [f"{tool.root}/bin/velt", what, f, *out]

    def env(self, tool):
        env = {k: v for k, v in os.environ.items() if not k.startswith("VELT_") or k == "VELT_ZIG"}
        env.pop("CI", None)
        return {**env, "VELT_HOME": self.home, "HOME": self.home, "VELT_NATIVE_FROM_SOURCE": "1", **tool.env}

    def go(self, tool, prog, what, more={}):
        cwd = os.path.dirname(self.file(tool, prog))
        return run(self.command(tool, prog, what), {**self.env(tool), **more}, cwd, self.log)

    def settle(self, tool):
        """Wait until nothing is made in the background any more; the units there are then, in bytes."""
        d = self.home + "/build-cache/v5/std-unit/own"
        names = lambda end: [f for f in (os.listdir(d) if os.path.isdir(d) else []) if f.endswith(end)]
        for _ in range(1200 if tool.settles else 0):
            busy = [f for f in names(".mark") if not open(f"{d}/{f}", errors="replace").read().startswith("refused")]
            if not busy:
                break
            time.sleep(0.1)
        return "+".join(str(os.path.getsize(f"{d}/{f}")) for f in sorted(names(".unit"))) or "-"

    def fill(self, state, tool, prog):
        """The cache a run starts with."""
        shutil.rmtree(self.home, ignore_errors=True)
        os.makedirs(self.home)
        start = tool.warm if state == "warm" else tool.seed
        if start:
            shutil.copytree(start.replace("{program}", prog), self.home, symlinks=True, dirs_exist_ok=True)
        stamp = self.home + "/build-cache/v5/gc-stamp"
        if os.path.exists(stamp):
            os.utime(stamp)
        if self.programs[prog][1]:
            shutil.copytree(self.fetched(tool, prog), self.home + "/cache", symlinks=True, dirs_exist_ok=True)
            time.sleep(3.2)

    def fetched(self, tool, prog):
        return f"{self.work}/fetched-{tool.name}-{prog}"

    def fetch(self, tool, prog):
        if self.programs[prog][1] and not os.path.isdir(self.fetched(tool, prog)):
            shutil.rmtree(self.home, ignore_errors=True)
            os.makedirs(self.home)
            code = self.go(tool, prog, "build")[2]
            assert code == 0, open(self.log).read()[-2000:]
            shutil.copytree(self.home + "/cache", self.fetched(tool, prog), symlinks=True)

    def says(self, tool, prog):
        """What the compiler says it used, once per tool and program: a row without it is worth nothing."""
        self.fill("first", tool, prog)
        self.go(tool, prog, "build", {"VELT_UNITS_SAY": "1", "VELT_STD_OBJECT_STATS": "1"})
        said = open(self.log, errors="replace").read().splitlines()
        objects = [l for l in said if "object found" in l]
        keep = [l for l in said if "velt-units" in l or "no object" in l or "tls" in l]
        print(f"{tool.name} {prog}: {len(objects)} prebuilt objects", *[l[:160] for l in keep[:12]], sep="\n    ", flush=True)

    def measure(self, state, tool, prog, what, i):
        self.fill(state, tool, prog)
        if state == "second":
            before = self.go(tool, prog, "check")[2]
            ms, n, code = self.go(tool, prog, what)
            return ms, n, code or before
        if state != "edit":
            return self.go(tool, prog, what)
        file = self.file(tool, prog)
        kept = open(file).read()
        text = edited(kept, i)
        before = self.go(tool, prog, "build")[2]
        self.units = self.settle(tool)
        try:
            open(file, "w").write(text)
            ms, n, code = self.go(tool, prog, what)
        finally:
            open(file, "w").write(kept)
        return ms, n, code or before


WHAT = {"first": ("check", "build"), "warm": ("check", "build"), "second": ("check",), "edit": ("build",)}


def main():
    p = argparse.ArgumentParser(usage=__doc__)
    p.add_argument("work")
    p.add_argument("plan")
    p.add_argument("--tool", action="append", type=Tool, required=True)
    p.add_argument("--program", action="append", required=True)
    p.add_argument("--home", help="where the VELT_HOME of every run is: the path the `warm` caches were made at")
    a = p.parse_args()
    programs = {}
    for text in a.program:
        name, rest = text.split("=", 1)
        file, *marks = rest.split(",")
        programs[name] = (file, "fetches" in marks)
    b = Bench(os.path.abspath(a.work), programs)
    b.home = a.home or b.home
    plan = [(s.split(":") + [""])[:4] for s in a.plan.split(",")]
    for name in dict.fromkeys(n for part in plan for n in part[2].split("+")):
        for tool in a.tool:
            b.fetch(tool, name)
            if tool.env:
                b.says(tool, name)
    print("| state | program | command | compiler | ms, median | least | G instructions |\n" + "|---" * 7 + "|", flush=True)
    with open(f"{b.work}/runs.tsv", "a") as raw:
        for state, runs, names, only in plan:
            tools = [t for t in a.tool if not only or t.name in only.split("+")]
            for prog in names.split("+"):
                for what in WHAT[state]:
                    got = {t.name: [] for t in tools}
                    for i in range(int(runs)):
                        turn = i % len(tools)
                        for t in tools[turn:] + tools[:turn]:
                            b.units = "?"
                            ms, n, code = b.measure(state, t, prog, what, i)
                            load, units = os.getloadavg()[0], b.units
                            b.settle(t)
                            if code:
                                shutil.copy(b.log, f"{b.work}/failed-{state}-{t.name}-{prog}-{what}.log")
                            got[t.name].append((ms, n, code))
                            raw.write(f"{state}\t{prog}\t{what}\t{t.name}\t{i}\t{ms:.1f}\t{n}\t{code}\t{load:.1f}\t{units}\n")
                            raw.flush()
                    for name, rows in got.items():
                        bad = " FAILED" if any(r[2] for r in rows) else ""
                        ms = [r[0] for r in rows]
                        print(f"| {state} | {prog} | {what} | {name}{bad} | {statistics.median(ms):,.0f} | {min(ms):,.0f} | {statistics.median(r[1] for r in rows) / 1e9:.2f} |", flush=True)


if __name__ == "__main__":
    main()
