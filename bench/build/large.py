#!/usr/bin/env python3
"""What large programs cost to build with one or more compilers: the first build on a machine, the
same build again, and a build after an edit of one line (#7066).

    large.py <work dir> [--runs 5] [--release] [--warm] [--programs a,b] [--sigx <checkout>] <label>=<dir> ...

<dir> holds a compiler as an installed toolchain does: `velt`, `libvelt_support.a` and `std/`. The
first one is the base that the others are compared with; naming it twice (`base=X again=X`) shows the
noise. The programs:

    ui       scale/ui.py 100 --settled: a user interface of 19,300 lines, checked in few rounds
    rounds   scale/ui.py 24: 5,100 lines whose check starts over many times
    service  scale/app.py 10000: a service of 10,000 lines
    page     bench/sigx_page/page.tsx, with sigx's sources (needs --sigx, a checkout of signalxjs/core
             at the commit that sigx_page/check.sh names)
    hello    examples/http_hello.velt, a small server
    chat     bench/chat/velt/server.velt, a server with websockets and SQLite (fetches velt-lang/db)

The states, each from the one before, in a VELT_HOME of their own:

    first   nothing kept: std's objects and hooks are made as well
    second  the same command again, nothing changed (VELT_BUILD_STAMP=off, so it builds)
    edit    one line of one function's body changed

With --warm, the first build starts from what `velt cache warm` kept, which an installer starts (made
once per compiler). It needs the warm-up programs: VELT_SHARE=<checkout>/share/velt.

Compilers take turns within a run. Prints per program and state the median of the wall time and of
the CPU time, the instructions of all processes in user mode (the hardware counter, Linux; `?`
without one), the largest process's peak memory and the check's rounds; then a table in markdown.
Linux only. Every raw line is appended to <work dir>/raw.txt.
"""
import ctypes
import os
import re
import shutil
import statistics
import struct
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
SCALE = os.path.join(HERE, "..", "compile", "scale")
PAGE = os.path.join(HERE, "..", "sigx_page")
REPO = os.path.join(HERE, "..", "..")
STATES = ["first", "second", "edit"]
# program: (main file, the file edited, the text replaced there, by what)
PROGRAMS = {
    "ui": ("main.velt", "ui/c0.velt", 'q === "" ||', 'q === "%d" ||'),
    "rounds": ("main.velt", "ui/c0.velt", 'q === "" ||', 'q === "%d" ||'),
    "service": ("main.velt", "f0.velt", "let score = 0;", "let score = %d;"),
    "page": ("check/page.tsx", "check/page.tsx", "<p>error {", "<p>error %d {"),
    "hello": ("examples/http_hello.velt",) * 2 + ('Response("Hello', 'Response("%d Hello'),
    "chat": ("bench/chat/velt/server.velt",) * 2 + ("bad message", "bad message %d"),
}
PERF_EVENT_OPEN = {"x86_64": 298, "aarch64": 241}.get(os.uname().machine)


def counter(pid):
    """A file descriptor that counts the instructions of `pid` and its children from its exec on."""
    if PERF_EVENT_OPEN is None:
        return None
    disabled, inherit, no_kernel, no_hv, on_exec = 1, 1 << 1, 1 << 5, 1 << 6, 1 << 12
    flags = disabled | inherit | no_kernel | no_hv | on_exec
    # perf_event_attr, first version: hardware event 1 (instructions), with the times it was
    # enabled and running, which differ when counters are shared.
    attr = struct.pack("IIQQQQQIIQ", 0, 64, 1, 0, 0, 1 | 2, flags, 0, 0, 0)
    libc = ctypes.CDLL(None, use_errno=True)
    fd = libc.syscall(PERF_EVENT_OPEN, ctypes.create_string_buffer(attr), pid, -1, -1, 0)
    return fd if fd >= 0 else None


def run(cmd, cwd, env, err):
    """Runs `cmd`: (exit code, wall s, cpu s, instructions or None, peak MB)."""
    go_r, go_w = os.pipe()
    pid = os.fork()
    if pid == 0:
        os.close(go_w)
        os.read(go_r, 1)
        os.chdir(cwd)
        null = os.open(os.devnull, os.O_RDWR)
        out = os.open(err, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o644)
        os.dup2(null, 0)
        os.dup2(null, 1)
        os.dup2(out, 2)
        try:
            os.execve(cmd[0], cmd, env)
        finally:
            os._exit(127)
    os.close(go_r)
    fd = counter(pid)
    start = time.perf_counter()
    os.write(go_w, b"x")
    os.close(go_w)
    _, status, ru = os.wait4(pid, 0)
    wall = time.perf_counter() - start
    ins = None
    if fd is not None:
        value, enabled, running = struct.unpack("QQQ", os.read(fd, 24))
        ins = value * enabled / running if running else None
        os.close(fd)
    return os.waitstatus_to_exitcode(status), wall, ru.ru_utime + ru.ru_stime, ins, ru.ru_maxrss / 1024


def sources(program, to, sigx):
    """The program's sources in the new directory `to`."""
    if program == "page":
        ignore = shutil.ignore_patterns(".git", "node_modules")
        shutil.copytree(sigx, to, symlinks=True, ignore=ignore)
        scope = os.path.join(to, "node_modules", "@sigx")
        os.makedirs(scope)
        os.makedirs(os.path.join(to, "check"), exist_ok=True)
        for p in os.listdir(os.path.join(to, "packages")):
            os.symlink(os.path.join(to, "packages", p), os.path.join(scope, p))
        shutil.copy(os.path.join(PAGE, "package.velt"), to)
        shutil.copy(os.path.join(PAGE, "page.tsx"), os.path.join(to, "check"))
        return
    if program in ("hello", "chat"):
        ignore = shutil.ignore_patterns("node_modules", "target", ".velt")
        for part in ("packages", "examples", "bench/chat/velt"):
            shutil.copytree(os.path.join(REPO, part), os.path.join(to, part), ignore=ignore)
        return
    script, args = {
        "ui": ("ui.py", ["100", to, "--settled"]),
        "rounds": ("ui.py", ["24", to]),
        "service": ("app.py", ["10000", to]),
    }[program]
    cmd = [sys.executable, os.path.join(SCALE, script), *args]
    subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL)


def rounds(err):
    """How often the program was checked: the rounds of the last table (one before it is a generator's)."""
    n = 0
    for line in open(err, errors="replace"):
        if re.match(r"velt-sema:   check +[0-9.]+ ms  x1$", line):
            n = 0
        m = re.match(r"velt-sema:   round: .* x(\d+)$", line)
        n += int(m.group(1)) if m else 0
    return n


def main():
    args, opt, compilers = sys.argv[1:], {"runs": "5", "programs": ",".join(PROGRAMS)}, []
    if not args or args[0].startswith("-"):
        sys.exit(__doc__)
    work = os.path.abspath(args.pop(0))
    while args:
        a = args.pop(0)
        if a in ("--release", "--warm"):
            opt[a[2:]] = "1"
        elif a in ("--runs", "--programs", "--sigx"):
            opt[a[2:]] = args.pop(0)
        else:
            label, at = a.split("=", 1)
            compilers.append((label, os.path.realpath(at)))
    if not compilers:
        sys.exit("no compiler given: <label>=<dir>")
    programs = [p for p in opt["programs"].split(",") if p != "page" or "sigx" in opt]
    os.makedirs(work, exist_ok=True)
    got, warmed = {}, set()
    raw = open(os.path.join(work, "raw.txt"), "a")
    for program in programs:
        main_file, edited, old, new = PROGRAMS[program]
        for label, _ in compilers:
            src = os.path.join(work, program + "-" + label)
            shutil.rmtree(src, ignore_errors=True)
            sources(program, src, opt.get("sigx"))
        for i in range(int(opt["runs"])):
            for state in STATES:
                for label, at in compilers:
                    src = os.path.join(work, program + "-" + label)
                    home, err = src + ".home", src + "." + state + ".err"
                    if state == "first":
                        shutil.rmtree(home, ignore_errors=True)
                    path = os.path.join(src, edited)
                    text = open(path).read()
                    if state == "edit":
                        assert text.count(old) >= 1, (path, old)
                        open(path, "w").write(text.replace(old, new % (i + 1), 1))
                    env = {k: v for k, v in os.environ.items() if not k.startswith("VELT_BUILD")}
                    env.update(VELT_HOME=home, VELT_STD=at + "/std", VELT_BUILD_STAMP="off")
                    env.update(VELT_SEMA_TIMINGS="1", VELT_NATIVE_FROM_SOURCE="1")
                    if state == "first" and "warm" in opt:
                        warm = os.path.join(work, "warm-" + label + ".home")
                        if label not in warmed:
                            subprocess.run([at + "/velt", "cache", "warm"], check=True,
                                           env={**env, "VELT_HOME": warm}, stdout=subprocess.DEVNULL)
                            warmed.add(label)
                        shutil.copytree(warm, home, symlinks=True)
                    cmd = [at + "/velt", "build", main_file, "-o", src + ".exe"]
                    cmd[2:2] = ["--release"] if "release" in opt else []
                    code, wall, cpu, ins, peak = run(cmd, src, env, err)
                    open(path, "w").write(text)
                    n = rounds(err)
                    print(program, label, state, i, code, f"{wall:.3f} {cpu:.3f}", ins and int(ins), f"{peak:.0f}", n, file=raw, flush=True)
                    if code != 0:
                        said = [l for l in open(err, errors="replace") if not l.startswith("velt-sema")]
                        sys.exit(f"{program} {label} {state}: exit {code}\n" + "".join(said[:20]))
                    got.setdefault((program, state, label), []).append((wall, cpu, ins, peak, n))
    base = compilers[0][0]
    print("| Program | Build | Compiler | Time | CPU | Instructions | Peak memory | Rounds |")
    print("|---|---|---|---:|---:|---:|---:|---:|")
    for program in programs:
        for state in STATES:
            for label, _ in compilers:
                rows = [got[program, state, l] for l in (label, base)]
                cells = []
                for k, form in enumerate(["%.2f s", "%.2f s", "%.0f M", "%.0f MB"]):
                    values = [[r[k] for r in row if r[k] is not None] for row in rows]
                    if not values[0] or not values[1]:
                        cells.append("?")
                        continue
                    here, there = (statistics.median(v) for v in values)
                    cell = form % (here / 1e6 if k == 2 else here)
                    cells.append(cell if label == base else f"{cell} ({(here / there - 1) * 100:+.1f}%)")
                print(f"| {program} | {state} | {label} | {' | '.join(cells)} | {rows[0][-1][4]} |")


main()
