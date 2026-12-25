#!/usr/bin/env python3
"""Run speed of two refs' compilers on the same benchmark programs (Linux): a release against
the one before it (`bench/run_vs_ref.py v0.6.0 origin/main <work dir>`).

    bench/run_vs_ref.py BASE_REF HEAD_REF WORK [--runs N] [--only SUBSTRING ...] [--jobs N]

Exports each ref with `git archive` into WORK/base and WORK/head and builds there, each in its
own target directory: a release `velt` and a release runtime library (`velt_support`, or
`velt_rt` and `velt_rt_shared` before #2196), so no program links a debug runtime (a build that
warns about one fails the row).

Both sides compile with the clang of the head ref's pinned zig, as an installed velt does: named in
`$VELT_ZIG` for a compiler that uses it, and in `$VELT_CLANG` for an older one, which would take the
system's clang. Otherwise the two sides are compared through different LLVMs, or both through one
no user has. A `$VELT_CLANG` already set is used for both sides instead. A build that warns "the
pinned zig's clang can't be used" fails the row, and the table names the clang.

The programs are bench/nightly.sh's (bench/*.velt, iter, json, strings_utf16, stdport,
spread_order, fetch/loopback and the async programs it lists) that both refs have. Each is built
`--release --backend llvm` by both compilers from one source, each compiler with its own std: the
base ref's source when both build it, else the head ref's (the source column says which; a
program neither compiler pair builds is reported, not compared).

Each program is measured:
- instructions under cachegrind, with VELT_THREADS=1 (and VELT_RESCUE=0 for the async
  programs), as bench/nightly.sh counts them;
- wall time, best of --runs (default 5) native runs with the default threads, the two builds
  interleaved;
- peak memory (the largest resident set of those runs, `wait4`'s ru_maxrss).

Writes WORK/results.tsv and WORK/results.md: a row per program, the change of head against
base, and a mark on each row whose instructions grew by more than 3% (the review rule). Every
program runs in a process group of its own under a time limit; a run that exceeds it is killed
with its group and reported. Needs: git, cargo, clang, valgrind, python3.
"""

import argparse
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time

LIMIT = 3.0
GLOBS = ["*.velt", "iter/*.velt", "json/*.velt", "strings_utf16/*.velt", "stdport/*.velt",
         "spread_order/*.velt"]


def log(msg):
    print(msg, file=sys.stderr, flush=True)


def sh(cmd, **kw):
    return subprocess.run(cmd, check=True, **kw)


def export(ref, tree):
    """The ref's files at `tree` (once: a tree marked with the commit is kept)."""
    sha = sh(["git", "rev-parse", f"{ref}^{{commit}}"], capture_output=True, text=True).stdout.strip()
    mark = os.path.join(tree, ".run_vs_ref")
    if os.path.exists(mark) and open(mark).read().strip() == sha:
        return sha
    if os.path.exists(tree):
        shutil.rmtree(tree)
    os.makedirs(tree)
    archive = subprocess.Popen(["git", "archive", sha], stdout=subprocess.PIPE)
    sh(["tar", "-x", "-C", tree], stdin=archive.stdout)
    archive.wait()
    with open(mark, "w") as f:
        f.write(sha + "\n")
    return sha


def build(tree, target):
    """A release velt and the tree's release runtime library; the velt binary's path."""
    runtime = ["velt_support"] if os.path.isdir(os.path.join(tree, "crates/velt_support")) \
        else ["velt_rt", "velt_rt_shared"]
    env = dict(os.environ, CARGO_TARGET_DIR=target)
    manifest = os.path.join(tree, "Cargo.toml")
    sh(["cargo", "build", "--release", "-q", "--manifest-path", manifest, "-p", "veltc",
        "--bin", "velt"], env=env)
    args = ["cargo", "build", "--release", "-q", "--manifest-path", manifest]
    for crate in runtime:
        args += ["-p", crate]
    sh(args, env=env)
    stdport = os.path.join(tree, "bench/stdport/rust/Cargo.toml")
    inputs = os.path.join(target, "stdport-inputs")
    if os.path.exists(stdport) and not os.path.isdir(inputs):
        sh(["cargo", "build", "--release", "-q", "--manifest-path", stdport, "--target-dir",
            os.path.join(target, "stdport-rust"), "--bin", "gen_inputs"])
        sh([os.path.join(target, "stdport-rust/release/gen_inputs"), inputs])
    return os.path.join(target, "release/velt")


def clang_env(sides, work):
    """The variables that give every side one clang, per side, and what that clang says it is."""
    given = os.environ.get("VELT_CLANG")
    if given:
        env = {side: {"VELT_CLANG": given} for side in sides}
        clang = [given]
    else:
        zigs = os.path.join(work, "zig")
        zig = sh([os.path.join(sides["head"]["tree"], "scripts/fetch-zig.sh"), zigs],
                 capture_output=True, text=True).stdout.strip()
        wrapper = os.path.join(work, "clang")
        with open(wrapper, "w") as f:
            f.write(f'#!/bin/sh\nexec "{zig}" clang "$@"\n')
        os.chmod(wrapper, 0o755)
        env = {}
        for side, s in sides.items():
            own = os.path.exists(os.path.join(
                s["tree"], "crates/velt_codegen_llvm/src/clang_zig.rs"))
            env[side] = {"VELT_ZIG": zig} if own else {"VELT_CLANG": wrapper}
        clang = [zig, "clang"]
    banner = sh(clang + ["--version"], capture_output=True, text=True).stdout.splitlines()[0]
    return env, banner


def refused(text):
    """Whether a build's output says that its program is not the one to measure."""
    return "debug build" in text or "clang can't be used" in text


def async_names(tree):
    """The bench/async programs the tree's bench/nightly.sh lists."""
    text = open(os.path.join(tree, "bench/nightly.sh")).read()
    m = re.search(r"for name in ([^;]*); do\s*\n\s*BENCHES\+=", text)
    return m.group(1).replace("\\", " ").split() if m else []


def programs(tree):
    """The nightly's programs of `tree`, as paths relative to its bench/."""
    import glob
    bench = os.path.join(tree, "bench")
    out = []
    for g in GLOBS:
        for p in sorted(glob.glob(os.path.join(bench, g))):
            name = os.path.basename(p)
            if name == "package.velt" or name.startswith("_"):
                continue
            out.append(os.path.relpath(p, bench))
    if os.path.exists(os.path.join(bench, "fetch/loopback.velt")):
        out.append("fetch/loopback.velt")
    out += [f"async/{n}.velt" for n in async_names(tree)
            if os.path.exists(os.path.join(bench, f"async/{n}.velt"))]
    return out


def run_group(cmd, env, timeout, cwd=None):
    """Run `cmd` in a process group of its own: (exit status, wall seconds, max RSS in KB, stderr).
    On timeout the group is killed and the status is None."""
    # stderr goes to a file, so a program that writes much of it never waits for a reader; the
    # wait blocks, as polling would round a short program's time up to the poll.
    with tempfile.TemporaryFile() as err:
        t = time.perf_counter()
        p = subprocess.Popen(cmd, env=env, cwd=cwd, stdout=subprocess.DEVNULL, stderr=err,
                             start_new_session=True)
        late = threading.Event()

        def stop():
            late.set()
            os.killpg(p.pid, signal.SIGKILL)
        timer = threading.Timer(timeout, stop)
        timer.start()
        _, status, usage = os.wait4(p.pid, 0)
        wall = time.perf_counter() - t
        timer.cancel()
        p.returncode = os.waitstatus_to_exitcode(status)
        if late.is_set():
            return None, timeout, 0, "timed out"
        err.seek(0)
        return p.returncode, wall, usage.ru_maxrss, err.read().decode(errors="replace")


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("base")
    ap.add_argument("head")
    ap.add_argument("work")
    ap.add_argument("--runs", type=int, default=5)
    ap.add_argument("--only", nargs="*", default=[])
    ap.add_argument("--timeout", type=int, default=900)
    args = ap.parse_args()
    work = os.path.abspath(args.work)
    os.makedirs(work, exist_ok=True)
    sides = {}
    for side, ref in (("base", args.base), ("head", args.head)):
        tree = os.path.join(work, side)
        sha = export(ref, tree)
        log(f"{side}: {ref} {sha}, building...")
        target = os.path.join(work, f"target-{side}")
        sides[side] = dict(ref=ref, sha=sha, tree=tree, target=target,
                           velt=build(tree, target), std=os.path.join(tree, "std"),
                           inputs=os.path.join(target, "stdport-inputs"),
                           home=os.path.join(work, f"home-{side}"))
        os.makedirs(sides[side]["home"], exist_ok=True)

    clangs, banner = clang_env(sides, work)
    log(f"both sides compile with {banner}")
    names = [p for p in programs(sides["base"]["tree"])
             if p in set(programs(sides["head"]["tree"]))]
    if args.only:
        names = [n for n in names if any(s in n for s in args.only)]
    log(f"{len(names)} programs at both refs")
    exes = os.path.join(work, "exe")
    os.makedirs(exes, exist_ok=True)
    rows = []
    for name in names:
        label = name[:-len(".velt")]
        flat = label.replace("/", "_")
        # One source for both compilers: the base ref's, else the head ref's.
        chosen, why = None, []
        for origin in ("base", "head"):
            src = os.path.join(sides[origin]["tree"], "bench", name)
            built = {}
            for side, s in sides.items():
                exe = os.path.join(exes, f"{flat}.{origin}-src.{side}")
                env = dict(os.environ, VELT_STD=s["std"], VELT_HOME=s["home"],
                           **clangs[side])
                r = subprocess.run([s["velt"], "build", "--release", "--backend", "llvm", src,
                                    "-o", exe], env=env, capture_output=True, text=True,
                                   timeout=args.timeout)
                text = r.stdout + r.stderr
                if r.returncode != 0 or refused(text):
                    # The first error says why; a warning before it (the toolchain's) doesn't.
                    lines = text.strip().splitlines()
                    first = next((l for l in lines if "error" in l or refused(l)),
                                 next((l for l in lines if not l.startswith("warning")),
                                      f"exit status {r.returncode}"))
                    why.append(f"{origin} source, {side} compiler: {first[:200]}")
                    break
                built[side] = exe
            if len(built) == 2:
                chosen = (origin, built)
                break
        if not chosen:
            log(f"{label}: not compared ({'; '.join(why)})")
            rows.append(dict(name=label, source="-", note="; ".join(why)))
            continue
        origin, built = chosen
        same = open(os.path.join(sides["base"]["tree"], "bench", name), "rb").read() == \
            open(os.path.join(sides["head"]["tree"], "bench", name), "rb").read()
        row = dict(name=label, source="same" if same else origin, note="")
        envs = {}
        for side, s in sides.items():
            env = dict(os.environ, STDPORT_INPUTS=sides[origin]["inputs"])
            envs[side] = env
            grind = dict(env, VELT_THREADS="1")
            if name.startswith("async/"):
                grind["VELT_RESCUE"] = "0"
            out = os.path.join(work, "cg", f"{flat}.{side}.%p")
            os.makedirs(os.path.dirname(out), exist_ok=True)
            st, _, _, err = run_group(["valgrind", "--tool=cachegrind", "--cache-sim=no",
                                       f"--cachegrind-out-file={out}", built[side]], grind,
                                      args.timeout * 4, cwd=sides[origin]["tree"])
            m = re.search(r"I\s+refs:\s+([\d,]+)", err)
            if st != 0 or not m:
                row["note"] += f"{side} cachegrind failed ({st}) "
                row[f"{side}_instr"] = None
            else:
                row[f"{side}_instr"] = int(m.group(1).replace(",", ""))
        # Wall time and peak memory: the two builds interleaved, the order alternating.
        for side in sides:
            row[f"{side}_ms"], row[f"{side}_kb"] = None, 0
        for i in range(args.runs):
            order = ("base", "head") if i % 2 == 0 else ("head", "base")
            for side in order:
                st, wall, rss, _ = run_group([built[side]], envs[side], args.timeout,
                                           cwd=sides[origin]["tree"])
                if st != 0:
                    row["note"] += f"{side} run {i} exit {st} "
                    continue
                ms = wall * 1000
                if row[f"{side}_ms"] is None or ms < row[f"{side}_ms"]:
                    row[f"{side}_ms"] = ms
                row[f"{side}_kb"] = max(row[f"{side}_kb"], rss)
        log(f"{label}: {row.get('base_instr')} -> {row.get('head_instr')} instructions")
        rows.append(row)

    def pct(a, b):
        return None if not a or b is None else 100.0 * (b - a) / a

    with open(os.path.join(work, "results.tsv"), "w") as f:
        f.write("bench\tsource\tbase_instr\thead_instr\tbase_ms\thead_ms\tbase_kb\thead_kb\tnote\n")
        for r in rows:
            f.write("\t".join(str(r.get(k, "")) for k in (
                "name", "source", "base_instr", "head_instr", "base_ms", "head_ms", "base_kb",
                "head_kb", "note")) + "\n")
    b, h = sides["base"], sides["head"]
    slower = []
    lines = [f"Run speed: {b['ref']} ({b['sha'][:10]}) against {h['ref']} ({h['sha'][:10]}), "
             f"each compiler's release build and release runtime, the same source "
             f"(bench/run_vs_ref.py), {banner} on both sides. Instructions: cachegrind, "
             f"VELT_THREADS=1. Wall: best of {args.runs}, interleaved. Memory: peak RSS.", "",
             f"| bench | source | {b['ref']} instr (M) | {h['ref']} instr (M) | instr | "
             f"{b['ref']} ms | {h['ref']} ms | wall | {b['ref']} MB | {h['ref']} MB | memory |",
             "|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|"]
    for r in rows:
        if r["source"] == "-":
            lines.append(f"| {r['name']} | - | not compared: {r['note']} |||||||||")
            continue
        di = pct(r.get("base_instr"), r.get("head_instr"))
        dw = pct(r.get("base_ms"), r.get("head_ms"))
        dm = pct(r.get("base_kb"), r.get("head_kb"))
        mark = ""
        if di is not None and di > LIMIT:
            mark = " **slower**"
            slower.append((di, r["name"]))

        def num(v, scale, fmt):
            return "-" if v is None else format(v / scale, fmt)

        def ch(v):
            return "-" if v is None else f"{v:+.1f}%"
        lines.append(
            f"| {r['name']} | {r['source']} | {num(r.get('base_instr'), 1e6, '.1f')} | "
            f"{num(r.get('head_instr'), 1e6, '.1f')} | {ch(di)}{mark} | "
            f"{num(r.get('base_ms'), 1, '.0f')} | {num(r.get('head_ms'), 1, '.0f')} | {ch(dw)} | "
            f"{num(r.get('base_kb'), 1024, '.1f')} | {num(r.get('head_kb'), 1024, '.1f')} | "
            f"{ch(dm)} |" + (f" {r['note'].strip()}" if r["note"] else ""))
    slower.sort(reverse=True)
    lines += ["", f"{len(slower)} of {sum(1 for r in rows if r['source'] != '-')} programs "
              f"execute more than {LIMIT:g}% more instructions at {h['ref']}"
              + (": " + ", ".join(f"{n} ({d:+.1f}%)" for d, n in slower) if slower else ".")]
    with open(os.path.join(work, "results.md"), "w") as f:
        f.write("\n".join(lines) + "\n")
    print("\n".join(lines))


if __name__ == "__main__":
    main()
