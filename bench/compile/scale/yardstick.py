#!/usr/bin/env python3
"""The build-speed yardstick (#2707): what `velt check`, a debug build and a release build of
the generated application (app.py) cost per stage, and whether that cost grows linearly with
the program.

    yardstick.py [--velt PATH] [--sizes 10000,100000]
                 [--modes check,debug,release,host,check-warm,debug-warm,
                          ui-check,ui-warm,ui-edit,ui-rounds]
                 [--ui-sizes 8,48] [--release-sizes 10000] [--children] [--jobs N] [--budgets FILE] [--check]
                 [--write-budgets] [--targets FILE] [--out DIR] [--reuse] [--md FILE]

The modes check, debug and release run velt from a prefix under --out laid out as an installed
toolchain (`prefix/bin/velt`, its runtime library in `prefix/lib`, the std it is measured with
in `prefix/std`) with one of the caches a release ships: the host of std's generators
(`prefix/lib/generate-host`, made once by `velt cache generator-host`), so the stage `generator
host` is what running the generators costs. The prefix is not a full release layout: it leaves
out the prebuilt hook objects (`lib/hooks`, `velt cache hooks`) and std's parsed files
(`lib/std-snapshot`, `velt cache std-snapshot`), which scripts/package.sh also ships. Without
them std is parsed and its hook modules compiled in every run, as before: compiler work the
yardstick keeps measuring on purpose, where those caches would hide it as they hide the host's
build. The mode `host` is the generator host's own build,
which a build pays where no shipped or cached host exists (an edited std, an uninstalled
compiler): `velt check` of the smallest size with velt where it is, the host compiled and run by
`velt __generate-host`; its only stage is `generator host` (#5161).

The modes `check-warm` and `debug-warm` are `velt check` and a debug build as a user's second
run of an installed release meets them: velt from a second prefix that has the prebuilt hook
objects and std's parsed files too (made by `velt cache hooks` and `velt cache std-snapshot`, as
scripts/package.sh does), the build cache on, and every measured run after a first, unmeasured
run of the same command in the same VELT_HOME. They count what the caches leave of std's cost
per program (std's sema is not cached); the other modes, what there is to cache. The build
stamp stays off, so a debug build compiles again instead of finding its own output.

The modes `ui-...` measure a large user interface (ui.py, #7053) in place of the application, at
each of `--ui-sizes` components: what the application, checked in a round or two, never showed.
- `ui-check`: `velt check`, with the caches of the mode `check`;
- `ui-warm`: a debug build again, nothing changed, as `debug-warm`; the program is run once too;
- `ui-edit`: as `ui-warm`, with one line of one component changed before each run: what a change
  costs (at the first size only, as `ui-warm`). It counts the functions too: a wider list of
  what a `Proxy` may stand in for shows there before it shows anywhere else;
- `ui-rounds`: `velt check` of the program whose check starts over (without `--settled`), at the
  first size only: the rounds, the time and the peak memory of one run, without callgrind.

For each size it generates the application (app.py) and, for each mode, runs velt (`host`,
`check-warm` and `debug-warm` at the first size only: what the caches take off doesn't grow
with the program):
- natively three times, for the wall and CPU seconds and the peak resident set of the largest
  process (velt; the source generators' host and the linker are smaller), each the median (not
  in the mode `host`);
- under callgrind, which dumps its counters at the end of every stage (`Session::record_time`,
  the stages `-v` prints), so each dump holds the instructions retired in one stage. `optimize`
  is split into numrep, its VIR verification and the rest by the inclusive counts of their
  entry functions. Callgrind follows the source generators' host (the shipped one, or `velt
  __generate-host` in the mode `host`: the stage `generator host`, which runs inside sema; any
  other velt child would be `other processes`) but not clang, cc or ld;
- for the modes debug and ui-edit, with `--emit vir` and `VELT_LOWER_PROFILE=1`, for the functions and
  statements lowered (summed over the lowering passes, and in the last pass) and the VIR lines;
  for release builds, with `--emit llvm`, for the LLVM IR lines. Release builds at a size not in
  `--release-sizes` count only the LLVM IR lines.
With `--children`, `clang`, `cc`, `ld` and `ld.lld` are found first on PATH (clang also as
$VELT_CLANG) as wrappers that run them under cachegrind, and their instructions are the stages
`clang` and `linker`.

Every run but the warm modes' has a fresh empty VELT_HOME and VELT_BUILD_CACHE=off; every run
has VELT_BUILD_STAMP=off, no other VELT_* variable of the caller's but where the tools are, and
runs on 4 cores (`taskset`), so the counts and the peak don't depend on the machine's size.
`--jobs N` runs N measurements at once, on cores 0-3, 4-7, ... (instructions don't depend on
load; the wall times then do). Each
measurement leaves result.json in its directory under --out, and `--reuse` reports and checks
those instead of measuring again.

`--check` compares with the budgets file (budgets.tsv next to this script):
- linear cost: between two sizes, every stage's instructions, the instructions in all, the
  functions and statements lowered, the IR lines and the peak memory may grow at most as fast
  as 2.1x per doubling of the lines, (n2/n1)^log2(2.1) (11.8x for ten times the lines); stages
  under 1% of the larger run's instructions are not compared;
- budgets: instructions per line per stage and in all, the peak memory and the counts of the
  code may exceed the recorded values by at most the file's tolerances (3%, 10% and 1%), and
  the rounds, how often the program was checked (`velt: <n> sema rounds`), not at all: one more
  costs a small program little and a large one a sixth of its check, so it has a row of its own.
A line `superlinear <mode> <metric> <growth>` in the budgets file records a growth known today,
which may not get worse; fixing it removes the line (the list only shrinks). Exits 1 on a
failure, with the failing rows marked **over** in the table. `--write-budgets` writes the file
from this run (or, with `--reuse`, from the result.json files of another machine's run, such as
the nightly job's artifact).

Every report also sets each measured row against its target in the targets file (targets.tsv
next to this script, `--targets`): the budgets main had before the standard library took over
the runtime (#2196), where build speed is to get back to. A table lists the target, the measured
value and the change; nothing fails on a target.

Linux only (callgrind and taskset). Needs python3 and valgrind.
"""
import argparse
import concurrent.futures
import contextlib
import glob
import itertools
import json
import math
import os
import queue
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.normpath(os.path.join(HERE, "..", "..", ".."))
# Doubling the lines may cost at most this many times as much.
DOUBLING = 2.1
# Stages under this share of a run's instructions are not compared between sizes.
MIN_SHARE = 0.01
# Each run gets 4 cores: `--jobs N` runs N measurements at once on cores 0-3, 4-7, ...
CORES_PER_JOB = 4
# Native runs per measurement; the peak memory and the times are their median.
NATIVE_RUNS = 3
# Where callgrind dumps its counters: the end of each stage.
DUMP_AFTER = "*Session>::record_time"
# The processes callgrind does not follow (they are counted by --children, or not at all): every
# child but velt itself (the source generators' host).
SKIP_CHILDREN = "*clang*,*cc,*gcc*,*ld,*ld.*,*lld*,*collect2*,*mold*"
# Parts of `optimize`, by the inclusive instructions of their entry functions there; one not
# found (renamed or inlined) stops the run, as its instructions would count as the rest.
# A warm debug build can take every function before either pass runs (see all_kept).
# VIR verification checks each function on every core: its per-function entry is counted, as a
# thread's work is not inside the function that started the thread.
OPTIMIZE_PARTS = [("numrep", "velt_opt::numrep::run"),
                  ("VIR verify", "velt_vir::verify::check_function")]


# The only VELT_* variables passed on from the caller's environment: where the tools are. Any
# other (VELT_THREADS, VELT_STD_OBJECT, VELT_LOWER_PROFILE, ...) could change what is measured.
KEPT_VELT_VARS = {"VELT_STD", "VELT_CLANG", "VELT_LLVM_BIN", "VELT_ZIG"}


def std_dir():
    """The std measured: $VELT_STD, or this tree's."""
    return os.path.abspath(os.environ.get("VELT_STD") or os.path.join(ROOT, "std"))


def env_for(home, std=None, cache=False):
    """A run's environment (module docs); `cache`: the build cache on (the warm modes)."""
    env = {k: v for k, v in os.environ.items()
           if not k.startswith("VELT_") or k in KEPT_VELT_VARS}
    env.update(VELT_HOME=home, VELT_BUILD_CACHE="off", VELT_BUILD_STAMP="off")
    if cache:
        del env["VELT_BUILD_CACHE"]
    env["VELT_STD"] = std or std_dir()
    return env


# The modes run as a second run with the caches a release ships (module docs), and the mode each
# runs velt as.
WARM_MODES = {"check-warm": "check", "debug-warm": "debug", "ui-warm": "debug", "ui-edit": "debug"}
# The modes of the user interface (module docs) that aren't warm, and the mode each runs velt as.
UI_MODES = {"ui-check": "check", "ui-rounds": "check"}
# Measured at the first size only.
FIRST_SIZE = {"host", "ui-rounds", *WARM_MODES}
# The line the mode `ui-edit` changes, another way each time: its file, the text, by what.
UI_EDIT = (os.path.join("ui", "c0.velt"), 'q === "" ||', 'q === "%d" ||')


def is_ui(mode):
    return mode.startswith("ui-")


def program_dir(out, mode, size):
    """Where the measurements of a mode at one size are kept, beside its program's sources."""
    return os.path.join(out, f"{'ui' if is_ui(mode) else 'app'}-{size}")


def size_name(mode, size):
    """A size as the reports show it: components of the user interface, thousands of lines."""
    return str(size) if is_ui(mode) else f"{size // 1000}k"


# The runtime libraries an installed toolchain keeps in `lib/` (crates/velt_link: the native
# runtime beside the compiler, then `<prefix>/lib`).
RUNTIME_LIBS = ("libvelt_support.a",)


def install_prefix(velt, out, warm=False):
    """The prefix the modes but `host` run velt from (module docs): `<out>/prefix/bin/velt`, a
    copy of `velt`, with the runtime library found beside it in `lib/`, the measured std in
    `std/` and the shipped generator host in `lib/generate-host/`, where scripts/package.sh puts
    them in a release; not its `lib/hooks/` and `lib/std-snapshot/` (module docs), but for the
    warm modes (`warm`: `<out>/prefix-warm`, with them). Returns the copy's path."""
    prefix = os.path.join(out, "prefix-warm" if warm else "prefix")
    if os.path.exists(prefix):
        shutil.rmtree(prefix)
    for d in ("bin", "lib"):
        os.makedirs(os.path.join(prefix, d))
    exe = os.path.join(prefix, "bin", "velt")
    shutil.copy2(velt, exe)
    for name in RUNTIME_LIBS:
        lib = os.path.join(os.path.dirname(velt), name)
        if os.path.exists(lib):
            shutil.copy2(lib, os.path.join(prefix, "lib", name))
        else:
            print(f"warning: no {name} beside {velt}: debug and release builds will not link "
                  "(cargo build --release -p velt_support)", file=sys.stderr)
    std = os.path.join(prefix, "std")
    shutil.copytree(std_dir(), std)
    # `velt cache <what>` and the directory of `lib/` a release has it in.
    caches = [("generator-host", "generate-host")]
    if warm:
        caches += [("hooks", "hooks"), ("std-snapshot", "std-snapshot")]
    for cache, lib in caches:
        print(f"building the shipped {cache}...", file=sys.stderr, flush=True)
        env = env_for(tempfile.mkdtemp(prefix="home.", dir=out), std)
        err = os.path.join(out, f"{os.path.basename(prefix)}-{cache}.err")
        with open(err, "w") as e:
            rc = subprocess.run([exe, "cache", cache, "--out", os.path.join(prefix, "lib", lib)],
                                env=env, stdout=e, stderr=e).returncode
        if rc != 0:
            sys.exit(f"velt cache {cache} failed:\n" + open(err, errors="replace").read()[-3000:])
    return exe


def pinned(cmd, cores):
    return (["taskset", "-c", cores] if shutil.which("taskset") else []) + cmd


def run(cmd, cwd, env, err_path, out_path=os.devnull):
    """Run `cmd`; its exit status, wall and CPU seconds and peak resident set in MB."""
    t0 = time.perf_counter()
    with open(err_path, "w") as err, open(out_path, "w") as out:
        p = subprocess.Popen(cmd, cwd=cwd, env=env, stdout=out, stderr=err)
        _, status, ru = os.wait4(p.pid, 0)
    wall = time.perf_counter() - t0
    rc = os.waitstatus_to_exitcode(status)
    return rc, wall, ru.ru_utime + ru.ru_stime, ru.ru_maxrss / 1024


def velt_cmd(velt, mode, out_file, extra=()):
    if mode in ("check", "host"):
        return [velt, "check", "-v", "main.velt", *extra]
    rel = ["--release"] if mode == "release" else []
    return [velt, "build", *rel, "-v", "main.velt", "-o", out_file, *extra]


def stage_names(err_path):
    """The stages in the order `-v` printed them (`velt: <name> <ms> ms`)."""
    names = []
    for line in open(err_path, errors="replace"):
        m = re.match(r"velt: (\S.*?)\s+[\d.]+ ms", line)
        if m and m.group(1) != "total":
            names.append(m.group(1))
    return names


def callgrind_parts(prefix):
    """The dumps of the main process, in order ([(path, instructions)]), the instructions of the
    source generators' host processes, those of any other process callgrind followed, and
    whether a host was compiled for the run (`velt __generate-host`, not a shipped one)."""
    by_pid, hosts, jit = {}, set(), False
    for path in glob.glob(f"{prefix}.*"):
        rest = path[len(prefix) + 1:].split(".")
        pid, part, total = int(rest[0]), 0, None
        with open(path, errors="replace") as f:
            for line in f:
                if line.startswith("cmd:") and "__generate-host" in line:
                    hosts.add(pid)
                    jit = True
                elif line.startswith("cmd:") and "/generate-host/" in line:
                    hosts.add(pid)
                elif line.startswith("part:"):
                    part = int(line.split()[1])
                elif line.startswith(("summary:", "totals:")):
                    total = int(line.split()[1])
                    break
        if total is not None:
            by_pid.setdefault(pid, []).append((part, path, total))
    main = min(p for p in by_pid if p not in hosts)
    parts = [(path, n) for _, path, n in sorted(by_pid.pop(main))]
    host = sum(n for p, ps in by_pid.items() if p in hosts for _, _, n in ps)
    other = sum(n for p, ps in by_pid.items() if p not in hosts for _, _, n in ps)
    return parts, host, other, jit


def inclusive(path, functions):
    """The inclusive instructions of `functions` in one callgrind dump."""
    out = subprocess.run(["callgrind_annotate", "--inclusive=yes", "--threshold=100", path],
                         capture_output=True, text=True, check=True).stdout
    found = dict.fromkeys(functions, 0)
    for line in out.splitlines():
        m = re.match(r"\s*([\d,]+) \(.*?\)\s+\S*?:(.*?) \[", line)
        if m and m.group(2) in found:
            found[m.group(2)] = max(found[m.group(2)], int(m.group(1).replace(",", "")))
    return found


def all_kept(err):
    """Did the measured build itself report taking every function from the cache?"""
    with open(err, errors="replace") as f:
        lines = [line.rstrip() for line in f if line.startswith("velt: codegen ")]
    if len(lines) != 1:
        return False
    m = re.fullmatch(r"velt: codegen +\d+\.\d+ ms +\((\d+) of (\d+) functions from the build cache"
                     r"(?:; cpu \d+ ms)?\)", lines[0])
    return bool(m and m[1] == m[2])


def stages_of(parts, names, host, other, mode, err):
    """Each stage's instructions: dump i ended stage `names[i]` (`-v`'s order); the last dump
    (the exit) is `exit`. `optimize` is split into its OPTIMIZE_PARTS and the rest. A debug build
    runs those on each function right before its code generation, in the stage `compile`: what is
    left of that one is `codegen`'s."""
    stages = {}
    for i, (path, n) in enumerate(parts):
        name = names[i] if i < len(names) else "exit"
        split = name == "compile" or (name == "optimize" and "compile" not in names)
        if split:
            inc = inclusive(path, [f for _, f in OPTIMIZE_PARTS])
            # A function found by its lowered code skips both passes. A hit later in
            # code generation doesn't, so keep counting any work and require both names.
            skipped = (name == "compile" and WARM_MODES.get(mode) == "debug"
                       and not any(inc.values()) and all_kept(err))
            for label, f in OPTIMIZE_PARTS:
                if inc[f] == 0 and not skipped:
                    sys.exit(f"`{f}` ({label}) is not in the callgrind dump of `{name}`: "
                             "renamed or inlined now? Its instructions would count as the rest.")
                stages[f"optimize: {label}"] = stages.get(f"optimize: {label}", 0) + inc[f]
                n -= inc[f]
        name = {"optimize": "optimize: rest", "compile": "codegen"}.get(name, name)
        stages[name] = stages.get(name, 0) + n
    if host:
        stages["generator host"] = host
    if other:
        stages["other processes"] = other
    return stages


def child_wrappers(work, path):
    """A directory of `clang`, `cc`, `ld` and `ld.lld` wrappers that run the real tool (found on
    `path`; clang at $VELT_CLANG if set) under cachegrind, writing to `<work>/children`. A
    wrapper follows the tool's children (cc's collect2) but not into another wrapper: cc running
    ld.lld from PATH starts that wrapper natively, which counts ld.lld itself."""
    bindir, outdir = os.path.join(work, "wrap"), os.path.join(work, "children")
    os.makedirs(bindir, exist_ok=True)
    os.makedirs(outdir, exist_ok=True)
    reals = {}
    for tool in ["clang", "cc", "ld.lld", "ld"]:
        real = shutil.which(tool, path=path)
        if tool == "clang" and os.environ.get("VELT_CLANG"):
            real = os.environ["VELT_CLANG"]
        if not real:
            continue
        reals[tool] = real
        kind = "clang" if tool == "clang" else "linker"
        with open(os.path.join(bindir, tool), "w") as f:
            # A probe of the tool runs natively. velt waits 30 s for clang's version and builds
            # `--release` with Cranelift when it doesn't answer; under cachegrind on a loaded
            # machine it may not, and the build measured is then another one.
            f.write("#!/bin/sh\n"
                    'case "$1" in --version|-dumpversion|-print-*) '
                    f'exec {real} "$@";; esac\n'
                    "exec valgrind --tool=cachegrind --cache-sim=no --trace-children=yes "
                    f"--trace-children-skip='{bindir}/*' "
                    f'--cachegrind-out-file="$YARDSTICK_CHILDREN/{kind}.%p" -q {real} "$@"\n')
        os.chmod(os.path.join(bindir, tool), 0o755)
    return bindir, outdir, reals


def children_totals(outdir):
    totals = {}
    for path in glob.glob(os.path.join(outdir, "*.*")):
        kind = os.path.basename(path).split(".")[0]
        for line in open(path, errors="replace"):
            if line.startswith("summary:"):
                totals[kind] = totals.get(kind, 0) + int(line.split()[1])
                break
    return totals


def lower_counts(err_path):
    """Functions and statements lowered, summed over the passes and in the last pass (the
    program), and the number of passes."""
    fns = stmts = passes = 0
    last = (0, 0)
    pat = re.compile(r"velt-lower: pass \d+: [\d.]+ ms, (\d+) functions, \d+ blocks, (\d+) statements")
    for line in open(err_path, errors="replace"):
        m = pat.match(line)
        if m:
            last = (int(m.group(1)), int(m.group(2)))
            fns += last[0]
            stmts += last[1]
            passes += 1
    return {"functions": fns, "statements": stmts, "passes": passes,
            "functions_final": last[0], "statements_final": last[1]}


def rounds_of(err_path):
    """How often the program was checked, from `velt: <n> sema rounds` (`-v`)."""
    m = re.search(r"^velt: (\d+) sema rounds$", open(err_path, errors="replace").read(), re.M)
    return int(m.group(1)) if m else None


def count_lines(paths):
    n = 0
    for p in paths:
        with open(p, "rb") as f:
            n += sum(1 for _ in f)
    return n


def measure(velt, std, mode, size, src, lines, work, children, cores, ir_only=False):
    """One mode at one size; `ir_only` (release at a size not in --release-sizes) counts only
    the LLVM IR lines."""
    os.makedirs(work, exist_ok=True)
    res = {"mode": mode, "size": size, "lines": lines, "stages": {}}

    def home():
        return tempfile.mkdtemp(prefix="home.", dir=work)

    def pinned_cmd(cmd):
        return pinned(cmd, cores)

    def fail(what, err):
        tail = "".join(open(err, errors="replace").readlines()[-30:])
        sys.exit(f"{mode} at {size} lines: {what} failed\n{tail}")

    def save():
        with open(os.path.join(work, "result.json"), "w") as f:
            json.dump(res, f, indent=1)
        return res

    # The mode velt runs as, and for the warm modes (module docs) the VELT_HOME every run shares,
    # after a first, unmeasured run of the same command in it.
    as_mode = WARM_MODES.get(mode) or UI_MODES.get(mode, mode)
    warm_home = home() if mode in WARM_MODES else None

    def run_env():
        return env_for(warm_home, std, cache=True) if warm_home else env_for(home(), std)

    # `ui-edit`: the line changed, another way than in every run before, for this run alone.
    edits = itertools.count(1)

    @contextlib.contextmanager
    def edited():
        if mode != "ui-edit":
            yield
            return
        file, old, new = UI_EDIT
        path = os.path.join(src, file)
        with open(path) as f:
            text = f.read()
        if old not in text:
            sys.exit(f"{path}: no `{old}` to change (UI_EDIT)")
        try:
            with open(path, "w") as f:
                f.write(text.replace(old, new % next(edits), 1))
            yield
        finally:
            with open(path, "w") as f:
                f.write(text)

    def prime(env, out_file):
        if warm_home:
            err = os.path.join(work, "first.err")
            rc, *_ = run(pinned_cmd(velt_cmd(velt, as_mode, os.path.join(work, out_file))), src,
                         env, err)
            if rc != 0:
                fail("the first run", err)

    # Natively: time and peak memory, the median of NATIVE_RUNS runs (the peak of a build that
    # runs threads moves by a tenth or more from run to run).
    if not ir_only and mode != "host":
        runs = []
        prime(run_env(), "app")
        for i in range(1 if mode == "ui-rounds" else NATIVE_RUNS):
            err = os.path.join(work, f"native{i}.err")
            cmd = velt_cmd(velt, as_mode, os.path.join(work, "app"))
            with edited():
                rc, wall, cpu, rss = run(pinned_cmd(cmd), src, run_env(), err)
            if rc != 0:
                fail("the native run", err)
            runs.append((wall, cpu, rss))
        res.update(wall=statistics.median(r[0] for r in runs),
                   cpu=statistics.median(r[1] for r in runs),
                   peak_mb=statistics.median(r[2] for r in runs),
                   peaks_mb=[round(r[2]) for r in runs])
        n = rounds_of(err)
        if n is None:
            sys.exit(f"{mode} at {size}: velt -v said nothing of its rounds")
        res["rounds"] = n
    # The program that was built runs, and prints its one line of five values.
    if mode == "ui-warm" and not ir_only:
        ran = subprocess.run([os.path.join(work, "app")], cwd=src, capture_output=True, text=True,
                             timeout=60)
        if ran.returncode != 0 or len(ran.stdout.split()) != 5:
            sys.exit(f"{mode} at {size}: the program built ends with {ran.returncode} and prints "
                     f"{ran.stdout!r}\n{ran.stderr[-2000:]}")
    if mode == "ui-rounds":
        return save()

    # The counts of the code.
    if mode in ("debug", "ui-edit"):
        env = env_for(home(), std)
        env["VELT_LOWER_PROFILE"] = "1"
        err = os.path.join(work, "vir.err")
        # The text goes to stdout.
        vir = os.path.join(work, "app.vir")
        rc, *_ = run(pinned_cmd(velt_cmd(velt, as_mode, os.path.join(work, "app-vir"), ["--emit", "vir"])),
                     src, env, err, vir)
        if rc != 0:
            fail("--emit vir", err)
        res.update(lower_counts(err))
        res["ir_lines"] = count_lines([vir])
        os.remove(vir)
    elif mode == "release":
        err = os.path.join(work, "llvm.err")
        ll = os.path.join(work, "app.ll")
        rc, *_ = run(pinned_cmd(velt_cmd(velt, mode, os.path.join(work, "app-ll"), ["--emit", "llvm"])),
                     src, env_for(home(), std), err, ll)
        if rc != 0:
            fail("--emit llvm", err)
        res["ir_lines"] = count_lines([ll])
        os.remove(ll)
        if ir_only:
            return save()

    # Instructions per stage.
    env = run_env()
    # The source generators' host runs under valgrind too, far slower than its time limit expects.
    env["VELT_GENERATOR_TIMEOUT"] = "36000"
    if children:
        bindir, outdir, reals = child_wrappers(work, env["PATH"])
        env["PATH"] = bindir + os.pathsep + env["PATH"]
        env["YARDSTICK_CHILDREN"] = outdir
        if "clang" in reals:
            env["VELT_CLANG"] = os.path.join(bindir, "clang")
    # A warm mode's cache entries may depend on the tools it is given (the wrappers): one more
    # first run with them.
    prime(env, "app-cg")
    if children:
        for old in glob.glob(os.path.join(outdir, "*")):
            os.remove(old)
    prefix = os.path.join(work, "cg")
    for old in glob.glob(prefix + ".*"):
        os.remove(old)
    cg = ["valgrind", "--tool=callgrind", f"--callgrind-out-file={prefix}.%p",
          f"--dump-after={DUMP_AFTER}", "--trace-children=yes",
          f"--trace-children-skip={SKIP_CHILDREN}"]
    err = os.path.join(work, "callgrind.err")
    with edited():
        rc, *_ = run(pinned_cmd(cg + velt_cmd(velt, as_mode, os.path.join(work, "app-cg"))), src,
                     env, err)
    if rc != 0:
        fail("the callgrind run", err)
    parts, host, other, jit = callgrind_parts(prefix)
    # The mode `host` compiles the generator host; any other runs the shipped one, and compiling
    # one there would measure the wrong thing (a shipped host its velt or std doesn't match).
    if jit != (mode == "host"):
        sys.exit(f"{mode} at {size} lines: the generator host was "
                 f"{'not ' if mode == 'host' else ''}compiled for the run")
    if mode == "host":
        res["stages"] = {"generator host": host}
        res["instructions"] = host
        return save()
    names = stage_names(err)
    if len(parts) != len(names) + 1:
        sys.exit(f"{mode} at {size} lines: {len(parts)} callgrind dumps for {len(names)} stages "
                 f"({', '.join(names)}): is `Session::record_time` inlined now?")
    res["stages"] = stages_of(parts, names, host, other, mode, err)
    if children:
        for kind, n in children_totals(outdir).items():
            res["stages"][kind] = n
    res["instructions"] = sum(res["stages"].values())
    return save()


# --- budgets -------------------------------------------------------------------------------

# The counts of the code: exact on every machine, so budgeted with almost no tolerance.
CODE = ("functions", "statements", "functions_final", "statements_final", "ir_lines")
# Of those, the ones compared between sizes.
CODE_GROWTH = ("functions", "statements", "ir_lines")


def kind(key):
    """The tolerance a metric's budget gets: instructions, peak memory, rounds or code."""
    if key.startswith("instr:"):
        return "instr"
    return key if key in ("peak_mb", "rounds") else "code"


def what(key):
    """A metric in the words of a failure, which says which of them rose."""
    if key == "instr:all":
        return "instructions per line"
    if key.startswith("instr:"):
        return f"instructions per line of the stage `{key[len('instr:'):]}`"
    return {"peak_mb": "peak memory (MB)",
            "functions": "functions lowered",
            "rounds": "rounds of the check (`VELT_SEMA_TIMINGS=1` names each)"}.get(key, key)


def read_budgets(path):
    tol, budgets, superlinear = {"instr": 0.03, "peak_mb": 0.10, "code": 0.01, "rounds": 0.0}, {}, {}
    if not os.path.exists(path):
        return tol, budgets, superlinear
    for line in open(path):
        line = line.split("#", 1)[0].strip()
        if not line:
            continue
        f = line.split("\t")
        want = {"tolerance": 3, "budget": 5, "superlinear": 4}.get(f[0])
        if want != len(f):
            sys.exit(f"{path}: a line this script doesn't read: {line!r}")
        if f[0] == "tolerance":
            # tolerance <instr | peak_mb | code | rounds> <fraction>
            tol[f[1]] = float(f[2])
        elif f[0] == "budget":
            # budget <mode> <size> <metric> <value>
            budgets[(f[1], int(f[2]), f[3])] = float(f[4])
        elif f[0] == "superlinear":
            # superlinear <mode> <metric> <ratio per doubling>
            superlinear[(f[1], f[2])] = float(f[3])
    return tol, budgets, superlinear


def metrics(r):
    """The checked metrics of a run, by name: instructions per stage and in all, the peak
    memory, the rounds and the counts of the code, whichever the run has."""
    m = {}
    for stage, n in r["stages"].items():
        m[f"instr:{stage}"] = n
    if "instructions" in r:
        m["instr:all"] = r["instructions"]
    for k in ("peak_mb", "rounds") + CODE:
        if k in r:
            m[k] = r[k]
    return m


def small_stage(key, v, r):
    """A stage under MIN_SHARE of its run's instructions: neither compared nor budgeted."""
    return key.startswith("instr:") and key != "instr:all" and v < MIN_SHARE * r["instructions"]


def per_doubling(v1, v2, n1, n2):
    return (v2 / v1) ** (1 / math.log2(n2 / n1)) if v1 > 0 else float("inf")


def check(results, budgets_path):
    tol, budgets, superlinear = read_budgets(budgets_path)
    failures = []
    by_mode = {}
    for r in results:
        by_mode.setdefault(r["mode"], []).append(r)
    growth_rows = []
    for mode, rs in by_mode.items():
        rs.sort(key=lambda r: r["lines"])
        for a, b in zip(rs, rs[1:]):
            ma, mb = metrics(a), metrics(b)
            for key, v2 in mb.items():
                v1 = ma.get(key)
                if v1 is None or key == "rounds" or (kind(key) == "code" and key not in CODE_GROWTH):
                    continue
                if small_stage(key, v2, b):
                    continue
                d = per_doubling(v1, v2, a["lines"], b["lines"])
                limit = max(DOUBLING, superlinear.get((mode, key), 0))
                over = d > limit + 1e-9
                known = (mode, key) in superlinear
                growth_rows.append((mode, key, a["size"], b["size"], v1, v2, d, limit, over, known))
                if over:
                    failures.append(f"{mode} {key}: {d:.2f}x per doubling, limit {limit:.2f}x")
    budget_rows = []
    for r in results:
        for key, v in metrics(r).items():
            per = v / r["lines"] if key.startswith("instr:") else v
            b = budgets.get((r["mode"], r["size"], key))
            if b is None:
                continue
            t = tol[kind(key)]
            over = per > b * (1 + t)
            budget_rows.append((r["mode"], r["size"], key, per, b, over))
            if over:
                failures.append(f"{r['mode']} {r['size']}: {what(key)} rose to {per:.0f}, budget {b:.0f} (+{t:.0%})")
    return growth_rows, budget_rows, failures


def against_targets(results, path):
    """Each measured metric that has a target in `path` (a budgets file's `budget` lines):
    (mode, size, metric, target, measured), measured per line as the budgets are."""
    _, targets, _ = read_budgets(path)
    rows = []
    for r in results:
        for key, v in metrics(r).items():
            t = targets.get((r["mode"], r["size"], key))
            if t is not None:
                rows.append((r["mode"], r["size"], key, t,
                             v / r["lines"] if key.startswith("instr:") else v))
    return rows


def write_budgets(results, path, growth_rows):
    out = [
        "# Budgets of the build-speed yardstick (bench/compile/scale/yardstick.py, #2707).",
        "# Written by `yardstick.py --write-budgets`; edit only to tighten.",
        "# To raise a number: change its line alone, and say in the pull request what grew and why",
        "# it is worth it (over 3% is the owner's to accept).",
        "# Written from the nightly runner's results (the job's `yardstick` artifact, then",
        "# `--reuse --write-budgets`): instruction counts differ by 1-2% between machines.",
        "# budget <mode> <size> <metric> <value>: instructions per source line (instr:<stage>,",
        "# instr:all), the peak resident set in MB (peak_mb, the median of three runs), how often",
        "# the program was checked (rounds), or a count of the code (functions, statements, IR",
        "# lines), at most `tolerance` over. The size of the modes ui-... is ui.py's components.",
        "# superlinear <mode> <metric> <growth per doubling>: a metric that grows faster than (or",
        "# within 1% of) 2.1x per doubling today, recorded 1% over its growth; it may not get",
        "# worse, and the line goes once it is fixed.",
        "tolerance\tinstr\t0.03",
        "tolerance\tpeak_mb\t0.10",
        "tolerance\tcode\t0.01",
        "tolerance\trounds\t0",
    ]
    # Growth within 1% of the limit is recorded too, 1% over what it is, so the nightly check
    # doesn't flip on a change that adds a few instructions somewhere.
    for (mode, key, _, _, _, _, d, _, _, _) in growth_rows:
        if d > DOUBLING * 0.99:
            out.append(f"superlinear\t{mode}\t{key}\t{d * 1.01:.2f}")
    for r in results:
        for key, v in metrics(r).items():
            if small_stage(key, v, r):
                continue
            per = v / r["lines"] if key.startswith("instr:") else v
            out.append(f"budget\t{r['mode']}\t{r['size']}\t{key}\t{per:.0f}")
    with open(path, "w", newline="\n") as f:
        f.write("\n".join(out) + "\n")


# --- the report ----------------------------------------------------------------------------

def report(results, growth_rows, budget_rows, target_rows=()):
    out = []
    stages = []
    for r in results:
        for s in r["stages"]:
            # Stages under a million instructions in every run are left out.
            if s not in stages and any(x["stages"].get(s, 0) >= 1e6 for x in results):
                stages.append(s)
    # The generators' host runs inside sema; the exit is last.
    for name, after in [("generator host", "sema"), ("exit", None)]:
        if name in stages:
            stages.remove(name)
            stages.insert(stages.index(after) + 1 if after in stages else len(stages), name)
    out.append("#### Instructions per stage (millions) and per source line")
    out.append("")
    head = "| stage | " + " | ".join(f"{r['mode']} {size_name(r['mode'], r['size'])}" for r in results) + " |"
    out += [head, "|---|" + "---:|" * len(results)]
    for s in stages + ["all"]:
        cells = []
        for r in results:
            n = r.get("instructions") if s == "all" else r["stages"].get(s)
            cells.append("" if n is None else f"{n / 1e6:,.0f} ({n / r['lines']:,.0f})")
        name = f"**{s}**" if s == "all" else s
        out.append(f"| {name} | " + " | ".join(cells) + " |")
    out.append("")
    out.append("#### The code and the process")
    out.append("")
    out += [head.replace("| stage |", "| |"), "|---|" + "---:|" * len(results)]
    for key, fmt in [("lines", "{:,}"), ("functions", "{:,}"), ("statements", "{:,}"),
                     ("passes", "{}"), ("functions_final", "{:,}"), ("statements_final", "{:,}"),
                     ("ir_lines", "{:,}"), ("rounds", "{}"), ("peak_mb", "{:,.0f}"), ("wall", "{:.1f}"),
                     ("cpu", "{:.1f}")]:
        label = {"functions": "functions lowered (all passes)",
                 "statements": "statements lowered (all passes)",
                 "functions_final": "functions in the program (last pass)",
                 "statements_final": "statements in the program (last pass)",
                 "passes": "lowering passes", "ir_lines": "IR lines (VIR debug, LLVM release)",
                 "rounds": "rounds of the check",
                 "peak_mb": "peak memory (MB)", "wall": "wall s (4 cores)",
                 "cpu": "CPU s"}.get(key, key)
        cells = [fmt.format(r[key]) if key in r else "" for r in results]
        out.append(f"| {label} | " + " | ".join(cells) + " |")
    if growth_rows:
        out.append("")
        out.append(f"#### Growth per doubling of the lines (limit {DOUBLING}x)")
        out.append("")
        out += ["| mode | metric | lines | growth | limit | |", "|---|---|---|---:|---:|---|"]
        for (mode, key, n1, n2, v1, v2, d, limit, over, known) in growth_rows:
            mark = "**over**" if over else ("known superlinear" if known else "")
            out.append(f"| {mode} | {key} | {size_name(mode, n1)} to {size_name(mode, n2)} | {d:.2f}x | {limit:.2f}x | {mark} |")
    bad = [b for b in budget_rows if b[5]]
    if budget_rows:
        out.append("")
        out.append(f"Budgets: {len(budget_rows) - len(bad)} of {len(budget_rows)} within.")
        for (mode, n, key, per, b, _) in bad:
            out.append(f"- **over** {mode} {size_name(mode, n)}: {what(key)}: {per:,.0f}, budget {b:,.0f}")
    if target_rows:
        out.append("")
        out.append("#### Against the targets (targets.tsv: the budgets before #2196)")
        out.append("")
        out += ["| mode | lines | metric | target | measured | change |",
                "|---|---|---|---:|---:|---:|"]
        for (mode, n, key, t, v) in target_rows:
            change = f"{(v / t - 1) * 100:+.1f}%" if t else ""
            out.append(f"| {mode} | {size_name(mode, n)} | {key} | {t:,.0f} | {v:,.0f} | {change} |")
    return "\n".join(out) + "\n"


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--velt")
    ap.add_argument("--sizes", default="10000,100000")
    ap.add_argument("--modes", default="check,debug,release,host,check-warm,debug-warm,"
                                       "ui-check,ui-warm,ui-edit,ui-rounds")
    ap.add_argument("--ui-sizes", default="8,48",
                    help="components of the user interface, for the modes ui-...")
    ap.add_argument("--release-sizes", default=None,
                    help="sizes measured in full for release builds (default: --sizes); at the "
                         "other sizes release builds count only the LLVM IR lines")
    ap.add_argument("--children", action="store_true")
    ap.add_argument("--jobs", type=int, default=1,
                    help="measurements at once, each on its own 4 cores")
    ap.add_argument("--budgets", default=os.path.join(HERE, "budgets.tsv"))
    ap.add_argument("--check", action="store_true")
    ap.add_argument("--write-budgets", action="store_true")
    ap.add_argument("--targets", default=os.path.join(HERE, "targets.tsv"),
                    help="the targets each row is reported against (never failing)")
    ap.add_argument("--out")
    ap.add_argument("--reuse", action="store_true",
                    help="take each measurement's result.json from an earlier run in --out")
    ap.add_argument("--md")
    a = ap.parse_args()
    # Each job is pinned to cores of its own: more jobs than the machine has cores for would fail
    # in taskset, after the prefixes were built.
    have = len(os.sched_getaffinity(0)) if hasattr(os, "sched_getaffinity") else os.cpu_count()
    if shutil.which("taskset") and a.jobs * CORES_PER_JOB > (have or 1):
        sys.exit(f"--jobs {a.jobs} needs {a.jobs * CORES_PER_JOB} cores ({CORES_PER_JOB} each); "
                 f"this machine has {have}")
    target = os.environ.get("CARGO_TARGET_DIR", os.path.join(ROOT, "target"))
    out = os.path.abspath(a.out or os.path.join(target, "bench", "compile", "yardstick"))
    velt = a.velt
    if not velt:
        print("building velt (release)...", file=sys.stderr, flush=True)
        subprocess.check_call(["cargo", "build", "--release", "-q", "-p", "veltc",
                               "--manifest-path",
                               os.path.join(ROOT, "Cargo.toml")])
        velt = os.path.join(target, "release", "velt")
    velt = os.path.abspath(velt)
    sizes = [int(s) for s in a.sizes.split(",")]
    rel_sizes = [int(s) for s in (a.release_sizes or a.sizes).split(",")]
    modes = a.modes.split(",")
    tasks = []

    def program(src, n, script, args, measured):
        """Writes a program to `src`: a task for each of the modes measured on it."""
        if os.path.exists(src) and not a.reuse:
            shutil.rmtree(src)
        cmd = [sys.executable, os.path.join(HERE, script), str(n), src, *args]
        made = subprocess.check_output(cmd, text=True)
        return [(mode, n, src, int(made.split()[-2]), mode == "release" and n not in rel_sizes)
                for mode in measured]

    for n in sizes:
        # The host's own build does not depend on the program, nor what the caches take off: the
        # first size only.
        here = [m for m in modes if not is_ui(m) and (m not in FIRST_SIZE or n == sizes[0])]
        tasks += program(os.path.join(program_dir(out, "check", n), "src"), n, "app.py", [], here)
    ui_sizes = [int(s) for s in a.ui_sizes.split(",")]
    for n in ui_sizes if any(map(is_ui, modes)) else []:
        here = [m for m in modes if is_ui(m) and (m not in FIRST_SIZE or n == ui_sizes[0])]
        # `ui-edit` changes a source and `ui-rounds` has another program: sources of their own.
        for mode in here:
            settled = [] if mode == "ui-rounds" else ["--settled"]
            src = os.path.join(program_dir(out, mode, n), f"{mode}-src")
            tasks += program(src, n, "ui.py", settled, [mode])
    # The modes but `host` run velt installed with the shipped generator host, the warm modes
    # with the prebuilt hooks and std's parsed files too (module docs).
    def to_measure(warm):
        return any(t[0] != "host" and (t[0] in WARM_MODES) == warm
                   and not (a.reuse and os.path.exists(
                       os.path.join(program_dir(out, t[0], t[1]), t[0], "result.json")))
                   for t in tasks)
    installed = {}
    for warm in (False, True):
        if to_measure(warm):
            os.makedirs(out, exist_ok=True)
            exe = install_prefix(velt, out, warm)
            installed[warm] = (exe, os.path.join(os.path.dirname(os.path.dirname(exe)), "std"))
    # The longest first, so the runs at once end together.
    tasks.sort(key=lambda t: (t[4], -t[1], -modes.index(t[0])))
    cores = queue.Queue()
    for j in range(a.jobs):
        cores.put(f"{j * CORES_PER_JOB}-{j * CORES_PER_JOB + CORES_PER_JOB - 1}")

    def one(task):
        mode, n, src, lines, ir_only = task
        saved = os.path.join(program_dir(out, mode, n), mode, "result.json")
        if a.reuse and os.path.exists(saved):
            with open(saved) as f:
                return json.load(f)
        c = cores.get()
        try:
            ir = " (IR lines only)" if ir_only else ""
            print(f"{mode} at {n} ({lines} lines){ir}...", file=sys.stderr, flush=True)
            v, s = (velt, std_dir()) if mode == "host" else installed[mode in WARM_MODES]
            return measure(v, s, mode, n, src, lines,
                           os.path.join(program_dir(out, mode, n), mode), a.children, c, ir_only)
        finally:
            cores.put(c)

    with concurrent.futures.ThreadPoolExecutor(max_workers=a.jobs) as pool:
        results = list(pool.map(one, tasks))
    results.sort(key=lambda r: (modes.index(r["mode"]), r["size"]))
    growth_rows, budget_rows, failures = check(results, a.budgets)
    text = report(results, growth_rows, budget_rows if a.check else [],
                  against_targets(results, a.targets))
    print(text)
    if a.md:
        with open(a.md, "w") as f:
            f.write(text)
    if a.write_budgets:
        write_budgets(results, a.budgets, growth_rows)
        print(f"wrote {a.budgets}", file=sys.stderr)
    if a.check and failures:
        print("yardstick: " + "; ".join(failures), file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
