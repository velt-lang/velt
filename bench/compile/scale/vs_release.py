#!/usr/bin/env python3
"""Build speed of two compilers side by side (the 0.7.0 bar: build faster than 0.6.0): `velt
check`, a debug build and a release build of hello world and of the yardstick's application
(app.py), by instructions per stage, the peak memory and the wall time, cold and warm.

    vs_release.py --old VELT --old-std DIR --new VELT --new-std DIR [--sizes 10000,100000]
                  [--release-sizes 10000] [--jobs N] [--children] --out DIR [--md FILE]

Each compiler runs from a prefix under --out laid out as its release installs it
(`prefix/bin/velt`; in `prefix/lib` the runtime libraries found beside VELT, or in `../lib` for
an installed VELT; std in `prefix/std`), with the caches its release ships: for a compiler that
has them (`velt cache generator-host`, `velt cache hooks`, `velt cache std-snapshot`, as
scripts/package.sh makes them); 0.6.0 ships none of them. Setups:
- cold: a fresh VELT_HOME, VELT_BUILD_CACHE=off (yardstick.py's setup), with every cache the
  release ships (a user's first run after installing it);
- bare: cold, but of the shipped objects only the generator host: no prebuilt hooks and no
  parsed std, so the compiler builds them itself (its own work on a first run). A compiler that
  ships no caches has no bare row of its own: the table compares its cold row;
- warm: the build cache on, with every shipped cache, every measured run after a first,
  unmeasured run of the same command in the same VELT_HOME (a user's second run).
VELT_BUILD_STAMP is off in all, so a build compiles again.

Instructions come from callgrind as in yardstick.py (a dump at the end of every stage `-v`
prints; the source generators' host followed, clang and the linker not, unless `--children`
counts them through cachegrind wrappers as the stages `clang` and `linker`). Stage names are
each compiler's own; the table lists each stage either has. The peak resident set and the wall
time are the median of three native runs. Release builds at a size not in `--release-sizes`
are left out (a callgrind run of one at 100k lines takes hours).

Linux only (callgrind and taskset). Needs python3 and valgrind.
"""
import argparse
import concurrent.futures
import json
import os
import queue
import shutil
import statistics
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import yardstick as Y  # noqa: E402

# The runtime libraries a release keeps in `lib/`: main's, then 0.6.0's.
RUNTIME_LIBS = ("libvelt_support.a", "libvelt_rt.a", "libvelt_rt_shared.so",
                "libvelt_rt_shared.dylib")
# `velt cache <what>` a release runs, the directory of `lib/` it writes, and whether the bare
# setup leaves it out.
CACHES = [("generator-host", "generate-host", False), ("hooks", "hooks", True),
          ("std-snapshot", "std-snapshot", True)]
SETUPS = ("cold", "bare", "warm")
HELLO = 'console.log("hello");\n'


def prefix_of(velt, std, out, name, setup, caches):
    """`<out>/<name>`: velt, its runtime libraries, std and, with `caches`, the caches its
    release ships for `setup` (module docs)."""
    prefix = os.path.join(out, name)
    if os.path.exists(prefix):
        shutil.rmtree(prefix)
    for d in ("bin", "lib"):
        os.makedirs(os.path.join(prefix, d))
    exe = os.path.join(prefix, "bin", "velt")
    shutil.copy2(velt, exe)
    # Beside VELT (a target directory), else in `../lib` (an installed release).
    here = os.path.dirname(os.path.abspath(velt))
    for lib in RUNTIME_LIBS:
        for d in (here, os.path.join(os.path.dirname(here), "lib")):
            src = os.path.join(d, lib)
            if os.path.exists(src):
                shutil.copy2(src, os.path.join(prefix, "lib", lib))
                break
    pstd = os.path.join(prefix, "std")
    shutil.copytree(std, pstd, ignore=shutil.ignore_patterns("*.test.velt"))
    for what, lib, not_bare in CACHES:
        if not caches or (not_bare and setup == "bare"):
            continue
        print(f"{name}: velt cache {what}...", file=sys.stderr, flush=True)
        err = os.path.join(out, f"{name}-{what}.err")
        with open(err, "w") as e:
            rc = subprocess.run([exe, "cache", what, "--out", os.path.join(prefix, "lib", lib)],
                                env=Y.env_for(tempfile.mkdtemp(prefix="home.", dir=out), pstd),
                                stdout=e, stderr=e).returncode
        if rc != 0:
            sys.exit(f"{name}: velt cache {what} failed:\n" + open(err).read()[-3000:])
    return exe, pstd


def measure(exe, std, mode, src, lines, work, warm, children, cores):
    os.makedirs(work, exist_ok=True)
    res = {"mode": mode, "lines": lines, "warm": warm, "stages": {}}
    whome = tempfile.mkdtemp(prefix="home.", dir=work) if warm else None

    def env():
        e = Y.env_for(whome or tempfile.mkdtemp(prefix="home.", dir=work), std)
        if warm:
            del e["VELT_BUILD_CACHE"]
        return e

    def go(cmd, e, err, what):
        rc, wall, cpu, rss = Y.run(Y.pinned(cmd, cores), src, e, err)
        if rc != 0:
            tail = "".join(open(err, errors="replace").readlines()[-30:])
            sys.exit(f"{work}: {what} failed (exit {rc})\n{tail}")
        return wall, cpu, rss

    out_file = os.path.join(work, "app")
    if warm:
        go(Y.velt_cmd(exe, mode, out_file), env(), os.path.join(work, "first.err"), "first run")
    runs = [go(Y.velt_cmd(exe, mode, out_file), env(), os.path.join(work, f"native{i}.err"),
               "native run") for i in range(3)]
    res.update(wall=statistics.median(r[0] for r in runs),
               peak_mb=statistics.median(r[2] for r in runs))
    e = env()
    e["VELT_GENERATOR_TIMEOUT"] = "36000"
    outdir = None
    if children:
        bindir, outdir, reals = Y.child_wrappers(work, e["PATH"])
        e["PATH"] = bindir + os.pathsep + e["PATH"]
        e["YARDSTICK_CHILDREN"] = outdir
        if "clang" in reals:
            e["VELT_CLANG"] = os.path.join(bindir, "clang")
    if warm:
        # Cache entries may depend on the tools given (the wrappers): a first run with them.
        go(Y.velt_cmd(exe, mode, out_file + "-cg"), e, os.path.join(work, "first-cg.err"),
           "first run")
    if outdir:
        for old in os.listdir(outdir):
            os.remove(os.path.join(outdir, old))
    prefix = os.path.join(work, "cg")
    cg = ["valgrind", "--tool=callgrind", f"--callgrind-out-file={prefix}.%p",
          f"--dump-after={Y.DUMP_AFTER}", "--trace-children=yes",
          f"--trace-children-skip={Y.SKIP_CHILDREN}"]
    err = os.path.join(work, "callgrind.err")
    go(cg + Y.velt_cmd(exe, mode, out_file + "-cg"), e, err, "callgrind run")
    # A release build that fell back to Cranelift (no clang found, or none answering in time)
    # is another build than the one compared.
    for f in [err] + [os.path.join(work, x) for x in os.listdir(work) if x.endswith(".err")]:
        if "uses the Cranelift backend" in open(f, errors="replace").read():
            sys.exit(f"{work}: --release built with Cranelift ({f}); see `velt doctor`")
    parts, host, other, _ = Y.callgrind_parts(prefix)
    names = Y.stage_names(err)
    for i, (_, n) in enumerate(parts):
        name = names[i] if i < len(names) else "exit"
        res["stages"][name] = res["stages"].get(name, 0) + n
    if host:
        res["stages"]["generator host"] = host
    if other:
        res["stages"]["other processes"] = other
    if outdir:
        res["stages"].update(Y.children_totals(outdir))
    for path in os.listdir(work):
        if path.startswith("cg."):
            os.remove(os.path.join(work, path))
    res["instructions"] = sum(res["stages"].values())
    with open(os.path.join(work, "result.json"), "w") as f:
        json.dump(res, f, indent=1)
    return res


def table(results, refs):
    """Markdown: one row per program, mode and setup; per stage and in all, each ref and the
    change."""
    out = []
    keys = sorted({(r["prog"], r["mode"], r["setup"]) for r in results},
                  key=lambda k: (k[0] != "hello", int(k[0]) if k[0] != "hello" else 0,
                                 ["check", "debug", "release"].index(k[1]),
                                 SETUPS.index(k[2])))
    by = {(r["ref"], r["prog"], r["mode"], r["setup"]): r for r in results}
    # A compiler without caches has no bare row: its cold row is the same setup.
    for (ref, prog, mode, setup), r in list(by.items()):
        if setup == "cold":
            by.setdefault((ref, prog, mode, "bare"), r)
    old, new = refs
    out.append("| program | mode | setup | stage | " + f"{old} | {new} | change |")
    out.append("|---|---|---|---|---:|---:|---:|")

    def cell(v, fmt):
        return "" if v is None else fmt.format(v)

    for prog, mode, setup in keys:
        a, b = by.get((old, prog, mode, setup)), by.get((new, prog, mode, setup))
        stages = []
        for r in (a, b):
            for s in (r or {}).get("stages", {}):
                if s not in stages:
                    stages.append(s)
        rows = [(s, a and a["stages"].get(s), b and b["stages"].get(s)) for s in stages]
        rows = [(s, x, y) for s, x, y in rows if max(x or 0, y or 0) >= 1e6]
        rows.append(("**all**", a and a["instructions"], b and b["instructions"]))
        setup = "cold, no shipped objects" if setup == "bare" else setup
        label = "hello" if prog == "hello" else f"{int(prog) // 1000}k"
        for s, x, y in rows:
            ch = f"{(y / x - 1) * 100:+.1f}%" if x and y else ""
            out.append(f"| {label} | {mode} | {setup} | {s} | {cell(x and x / 1e6, '{:,.0f}M')} "
                       f"| {cell(y and y / 1e6, '{:,.0f}M')} | {ch} |")
        for k, unit in (("peak_mb", "MB"), ("wall", "s")):
            x, y = a and a.get(k), b and b.get(k)
            ch = f"{(y / x - 1) * 100:+.1f}%" if x and y else ""
            f = "{:,.0f} " + unit if k == "peak_mb" else "{:.2f} " + unit
            out.append(f"| {label} | {mode} | {setup} | {k.replace('_', ' ')} | {cell(x, f)} "
                       f"| {cell(y, f)} | {ch} |")
    return "\n".join(out) + "\n"


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--old", required=True)
    ap.add_argument("--old-std", required=True)
    ap.add_argument("--old-name", default="0.6.0")
    ap.add_argument("--old-caches", action="store_true",
                    help="the old compiler's release ships the caches too (0.6.0's doesn't)")
    ap.add_argument("--new", required=True)
    ap.add_argument("--new-std", required=True)
    ap.add_argument("--new-name", default="main")
    ap.add_argument("--sizes", default="10000,100000")
    ap.add_argument("--release-sizes", default="10000")
    ap.add_argument("--modes", default="check,debug,release")
    ap.add_argument("--setups", default=",".join(SETUPS))
    ap.add_argument("--jobs", type=int, default=1)
    ap.add_argument("--children", action="store_true")
    ap.add_argument("--out", required=True)
    ap.add_argument("--md")
    ap.add_argument("--reuse", action="store_true")
    a = ap.parse_args()
    out = os.path.abspath(a.out)
    os.makedirs(out, exist_ok=True)
    progs = [("hello", os.path.join(out, "src-hello"), 1)]
    os.makedirs(progs[0][1], exist_ok=True)
    with open(os.path.join(progs[0][1], "main.velt"), "w") as f:
        f.write(HELLO)
    for n in [int(s) for s in a.sizes.split(",")]:
        src = os.path.join(out, f"src-{n}")
        if not os.path.exists(os.path.join(src, "main.velt")):
            made = subprocess.check_output([sys.executable, os.path.join(HERE, "app.py"), str(n),
                                            src], text=True)
        else:
            made = open(os.path.join(src, "lines.txt")).read()
        open(os.path.join(src, "lines.txt"), "w").write(made)
        progs.append((str(n), src, int(made.split()[-2])))
    rel = {s for s in a.release_sizes.split(",")} | {"hello"}
    refs = [(a.old_name, a.old, a.old_std), (a.new_name, a.new, a.new_std)]
    caches = {a.old_name: a.old_caches, a.new_name: True}
    prefixes = {}
    tasks = []
    setups = a.setups.split(",")
    if any(s not in SETUPS for s in setups):
        sys.exit(f"--setups: one of {', '.join(SETUPS)} each")
    for name, velt, std in refs:
        for setup in setups:
            if setup == "bare" and not caches[name]:
                continue
            for prog, src, lines in progs:
                for mode in a.modes.split(","):
                    if mode == "release" and prog not in rel:
                        continue
                    tasks.append((name, velt, std, setup, prog, src, lines, mode))
    for name, velt, std in refs:
        for setup in SETUPS:
            if any(t[0] == name and t[3] == setup for t in tasks):
                prefixes[(name, setup)] = prefix_of(os.path.abspath(velt), os.path.abspath(std),
                                                    out, f"{name}-{setup}", setup, caches[name])
    cores = queue.Queue()
    for j in range(a.jobs):
        cores.put(f"{j * 4}-{j * 4 + 3}")

    def one(t):
        name, _, _, setup, prog, src, lines, mode = t
        work = os.path.join(out, "runs", f"{name}-{prog}-{mode}-{setup}")
        saved = os.path.join(work, "result.json")
        if a.reuse and os.path.exists(saved):
            r = json.load(open(saved))
        else:
            c = cores.get()
            try:
                print(f"{name} {prog} {mode} {setup}...", file=sys.stderr, flush=True)
                exe, std = prefixes[(name, setup)]
                r = measure(exe, std, mode, src, lines, work, setup == "warm", a.children, c)
            finally:
                cores.put(c)
        r.update(ref=name, prog=prog, setup=setup)
        return r

    # The largest first, so the runs at once end together.
    tasks.sort(key=lambda t: (t[4] == "hello", -t[6], t[7] != "release"))
    with concurrent.futures.ThreadPoolExecutor(max_workers=a.jobs) as pool:
        results = list(pool.map(one, tasks))
    text = table(results, [a.old_name, a.new_name])
    print(text)
    if a.md:
        open(a.md, "w").write(text)


if __name__ == "__main__":
    main()
