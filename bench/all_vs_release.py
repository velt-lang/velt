#!/usr/bin/env python3
"""Every program under bench/, an installed release against a tree (Linux):

    bench/all_vs_release.py PREFIX REF HEAD_TREE HEAD_VELT WORK [--runs N] [--jobs N]
                            [--only SUBSTRING ...] [--report]

PREFIX is a release's unpacked archive (`bin/velt`, `std/`, its own runtime), REF the git ref it
was built from (its bench/ and packages/ are exported into WORK/base). HEAD_VELT is a release
`velt` with the release runtime beside it, HEAD_TREE the checkout it was built from.

bench/run_vs_ref.py compares the nightly's programs of two refs it builds itself; this one takes
the release as users have it, and all of bench/: the programs that need arguments get those of
ARGS, the ones that need a server, a database, a GPU or a checkout are left out with the reason
(SKIP). Both sides compile with the pinned zig's clang (run_vs_ref.py says why).

A program is built `--release --backend llvm` by both from the base ref's source, or the head's
when only that one builds on both (the source column). One in a package (`package.velt`) is built
in each side's own tree, against that side's packages.

- instructions: cachegrind, VELT_THREADS=1 and VELT_RESCUE=0; counted JOBS at a time.
- wall time: best of --runs, the two builds interleaved, nothing else running.
- memory: the largest resident set of those runs.

Start it inside the repository. A run that was stopped goes on where it was (WORK/counted.jsonl,
WORK/rows.jsonl), unless one of the two builds is another one now (WORK/of.json): then it starts over.
WORK/results.md has the programs first that the tree fails to build, run or count (one that runs
longer than PROBE seconds natively is one of them), then the rows more than 3% worse, worst first,
then all of them. The exit status is 1 when the tree failed any.
"""

import argparse
import concurrent.futures
import glob
import hashlib
import json
import os
import re
import subprocess
import sys
import threading

import run_vs_ref as rvr

LIMIT = 3.0
PROBE = 60
# Under this many instructions a program is its start and exit, not its work.
SMALL = 5_000_000

ARGS = {
    "dispose_call/dispose_call": ["1", "2000000"],
    "map_keys/map_keys": ["1", "200000"],
    "math_f32/loops": ["sin", "200"],
    "math_f32/exhaustive": ["0", "1"],
    "jsx/main": [],
    "benchmarks-game/binary-trees/": ["16"],
    "benchmarks-game/fannkuch-redux/": ["10"],
    "benchmarks-game/fasta/": ["1000000"],
    "benchmarks-game/mandelbrot/": ["1000"],
    "benchmarks-game/n-body/": ["1000000"],
    "benchmarks-game/pidigits/": ["2000"],
    "benchmarks-game/spectral-norm/": ["700"],
}
# Programs that read the fasta output on standard input, and the size of it.
STDIN = {
    "benchmarks-game/k-nucleotide/": "250000",
    "benchmarks-game/regex-redux/": "100000",
    "benchmarks-game/reverse-complement/": "1000000",
}
SKIP = {
    "atomics/": "waits for a second worker, so it has no count at one",
    "concurrent_map/": "waits for a second worker, so it has no count at one",
    "shared/lock_fair": "waits for a second worker, so it has no count at one",
    "chat/": "a server (bench/server_vs_release.py has the servers)",
    "db/": "needs a database server",
    "feed/": "a server",
    "gpu/": "needs a GPU",
    "http/": "a server (bench/server_vs_release.py)",
    "showcase/tsx/server": "a server",
    "web/": "a server",
    "websocket/": "a server (bench/server_vs_release.py)",
    "test_runner/": "writes test files for `velt test`",
}


def lookup(table, name):
    for key, value in table.items():
        if name == key or (key.endswith("/") and name.startswith(key)):
            return value
    return None


def all_programs(tree):
    bench = os.path.join(tree, "bench")
    out = []
    for p in sorted(glob.glob(os.path.join(bench, "**/*.velt"), recursive=True)):
        name = os.path.basename(p)
        if name != "package.velt" and not name.startswith("_") and ".test." not in name:
            out.append(os.path.relpath(p, bench)[:-len(".velt")])
    return out


def packaged(tree, name):
    d = os.path.dirname(os.path.join(tree, "bench", name))
    while len(d) > len(tree):
        if os.path.exists(os.path.join(d, "package.velt")):
            return True
        d = os.path.dirname(d)
    return False


def build(side, src, exe, timeout=900):
    env = dict(os.environ, VELT_STD=side["std"], VELT_HOME=side["home"], **side["clang"])
    try:
        r = subprocess.run([side["velt"], "build", "--release", "--backend", "llvm", src, "-o",
                            exe], env=env, capture_output=True, text=True, timeout=timeout,
                           cwd=os.path.dirname(src))
    except subprocess.TimeoutExpired:
        return f"the build took over {timeout} s"
    text = r.stdout + r.stderr
    if r.returncode == 0 and not rvr.refused(text):
        return None
    lines = text.strip().splitlines()
    return next((l for l in lines if "error" in l or rvr.refused(l)),
                f"exit status {r.returncode}")[:200]


def build_both(sides, name, exes):
    """(source, {side: exe}), or (None, (why, whether the tree is what fails))."""
    flat = name.replace("/", "_")
    have = [o for o in ("base", "head")
            if os.path.exists(os.path.join(sides[o]["tree"], "bench", name + ".velt"))]
    pkg = any(packaged(sides[o]["tree"], name) for o in have)
    if pkg and len(have) < 2:
        return None, (f"in a package that only {have[0]} has", have[0] == "base")
    texts = [open(os.path.join(sides[o]["tree"], "bench", name + ".velt"), "rb").read()
             for o in have]
    same = len(texts) == 2 and texts[0] == texts[1]
    why, tree_fails = [], False
    for origin in (["own"] if pkg else have):
        built, failed = {}, []
        for side, s in sides.items():
            tree = s["tree"] if pkg else sides[origin]["tree"]
            exe = os.path.join(exes, f"{flat}.{side}")
            err = build(s, os.path.join(tree, "bench", name + ".velt"), exe)
            if err:
                why.append(f"{origin} source, {side}: {err}")
                failed.append(side)
                continue
            built[side] = exe
        if len(built) == 2:
            return ("same" if same else origin), built
        # Its own program, or one the release builds.
        tree_fails |= "head" in failed and (same or origin != "base" or "base" in built)
        if same:
            break
    return None, ("; ".join(why), tree_fails)


def command(row, side):
    return [row["exe"][side]] + row["args"]


def run(cmd, env, timeout, cwd, stdin):
    if stdin:
        cmd = ["sh", "-c", 'exec "$@" < "$0"', stdin] + cmd
    return rvr.run_group(cmd, env, timeout, cwd=cwd)


def childstat(work):
    """The small starter that measures a program's time and memory, built once."""
    exe = os.path.join(work, "childstat")
    if not os.path.exists(exe):
        src = os.path.join(os.path.dirname(os.path.abspath(__file__)), "childstat.c")
        rvr.sh(["cc", "-O2", "-static", src, "-o", exe])
    return exe


def measure(starter, cmd, env, timeout, cwd, stdin, work):
    """(milliseconds, peak KB) of one native run, or None when it fails."""
    out = os.path.join(work, "stat")
    st, _, _, _ = run([starter, out] + cmd, env, timeout, cwd, stdin)
    if st != 0:
        return None
    ns, kb = open(out).read().split()
    return int(ns) / 1e6, int(kb)


def count(row, side, env, work, cwd):
    out = os.path.join(work, "cg", f"{row['name'].replace('/', '_')}.{side}.out")
    env = dict(env, VELT_THREADS="1", VELT_RESCUE="0")
    st, _, _, err = run(["valgrind", "--tool=cachegrind", "--cache-sim=no",
                         f"--cachegrind-out-file={out}"] + command(row, side), env, 1800, cwd,
                        row["stdin"])
    m = re.findall(r"I\s+refs:\s+([\d,]+)", err)
    return int(m[-1].replace(",", "")) if st == 0 and m else None


def pct(a, b):
    return None if not a or b is None else 100.0 * (b - a) / a


def failures(rows):
    """The programs the tree fails to build, run or count."""
    return [r for r in rows if not r.get("instr") and r.get("tree_fails")]


def report(rows, title, runs):
    done = [r for r in rows if r.get("instr")]
    failed = failures(rows)
    for r in done:
        r["d"] = pct(r["instr"]["base"], r["instr"]["head"])
        r["dw"] = pct(r["ms"]["base"], r["ms"]["head"])
        r["dm"] = pct(r["kb"]["base"], r["kb"]["head"])

    def line(r):
        i, w, k = r["instr"], r["ms"], r["kb"]
        return (f"| {r['name']} | {r['source']} | {i['base'] / 1e6:,.1f} | {i['head'] / 1e6:,.1f} "
                f"| {r['d']:+.1f}% | {w['base']:.1f} | {w['head']:.1f} | {r['dw']:+.1f}% | "
                f"{k['base'] / 1024:.1f} | {k['head'] / 1024:.1f} | {r['dm']:+.1f}% |")
    head = ["| bench | source | release instr (M) | tree instr (M) | instr | release ms | tree ms | "
            "time | release MB | tree MB | memory |", "|---|---|---:|---:|---:|---:|---:|---:|---:"
            "|---:|---:|"]
    big = [r for r in done if r["instr"]["base"] >= SMALL]
    small = [r for r in done if r["instr"]["base"] < SMALL]
    worse = sorted((r for r in big if r["d"] > LIMIT), key=lambda r: -r["d"])
    better = [r for r in big if r["d"] < -LIMIT]
    out = [title, "", f"{len(big)} programs: {len(better)} run more than {LIMIT:g}% fewer "
           f"instructions, {len(big) - len(better) - len(worse)} are within it, {len(worse)} run "
           f"more. Time: best of {runs}, interleaved."]
    if failed:
        out += ["", f"**The tree fails to build, run or count {len(failed)} of the programs.**",
                "", "## Failed in the tree", ""] + [f"- {r['name']}: {r['note']}" for r in failed]
    out += ["", "## Worse", ""] + head
    out += [line(r) for r in worse]
    out += ["", f"## Slower by more than {LIMIT:g}% in time only", ""] + head
    out += [line(r) for r in sorted(big, key=lambda r: -r["dw"])
            if r["dw"] > LIMIT and r["d"] <= LIMIT]
    out += ["", f"## More memory by more than {LIMIT:g}%", ""] + head
    out += [line(r) for r in sorted(done, key=lambda r: -r["dm"]) if r["dm"] > LIMIT]
    out += ["", f"## Under {SMALL / 1e6:g} M instructions (start and exit)", ""] + head
    out += [line(r) for r in sorted(small, key=lambda r: -r["d"])]
    out += ["", "## All", ""] + head + [line(r) for r in sorted(big, key=lambda r: r["name"])]
    out += ["", "## Only the release fails (a newer program, mostly)", ""]
    out += [f"- {r['name']}: {r['note']}" for r in rows
            if not r.get("instr") and not r.get("tree_fails") and not r.get("skipped")]
    out += ["", "## Left out", ""] + [f"- {r['name']}: {r['note']}" for r in rows
                                      if r.get("skipped")]
    return "\n".join(out) + "\n"


def digest(path):
    with open(path, "rb") as f:
        return hashlib.sha256(f.read()).hexdigest()


def same_builds(work, of):
    """WORK's rows are of the two builds `of` names (WORK/of.json); of others they are put aside."""
    path = os.path.join(work, "of.json")
    was = json.load(open(path)) if os.path.exists(path) else None
    if was != of:
        for name in ("rows.jsonl", "counted.jsonl"):
            old = os.path.join(work, name)
            if os.path.exists(old):
                rvr.log(f"{name} is of other builds: kept as {name}.old, starting over")
                os.replace(old, old + ".old")
        with open(path, "w") as f:
            json.dump(of, f, indent=1)


def read_rows(path):
    """The rows of a file of JSON lines; the last one may be cut short by a stop."""
    rows = []
    for line in open(path) if os.path.exists(path) else []:
        try:
            rows.append(json.loads(line))
        except ValueError:
            rvr.log(f"{path}: a line cut short is left out")
    return rows


def add_row(path, row):
    with open(path, "a") as f:
        f.write(json.dumps(row) + "\n")


def setup(args, work):
    """The two sides (tree, compiler, std, home, clang), and the title of their table."""
    prefix, head = os.path.abspath(args.prefix), os.path.abspath(args.head_tree)
    base = os.path.join(work, "base")
    sha = rvr.export(args.ref, base)
    sides = {"base": dict(name="base", tree=base, velt=os.path.join(prefix, "bin/velt"),
                          std=os.path.join(prefix, "std")),
             "head": dict(name="head", tree=head, velt=os.path.abspath(args.head_velt),
                          std=os.path.join(head, "std"))}
    clangs, banner = rvr.clang_env(sides, work)
    for side, s in sides.items():
        s["home"] = os.path.join(work, f"home-{side}")
        s["clang"] = clangs[side]
        os.makedirs(s["home"], exist_ok=True)
    head_sha = subprocess.run(["git", "-C", head, "rev-parse", "HEAD"], capture_output=True,
                              text=True).stdout.strip()
    same_builds(work, {"release": sha, "tree": head_sha, **{
        f"{side} {os.path.basename(p)}": digest(p) for side, s in sides.items()
        for p in [s["velt"]] + glob.glob(os.path.join(os.path.dirname(s["velt"]), "lib*.a"))}})
    title = (f"The released {args.ref} ({sha[:10]}) against the tree ({head_sha[:10]}), {banner} "
             "on both sides (bench/all_vs_release.py).")
    return sides, title


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    for a in ("prefix", "ref", "head_tree", "head_velt", "work"):
        ap.add_argument(a)
    ap.add_argument("--runs", type=int, default=7)
    ap.add_argument("--jobs", type=int, default=os.cpu_count())
    ap.add_argument("--only", nargs="*", default=[])
    ap.add_argument("--report", action="store_true", help="only write the tables again")
    args = ap.parse_args()
    work = os.path.abspath(args.work)
    exes = os.path.join(work, "exe")
    for d in (exes, os.path.join(work, "cg")):
        os.makedirs(d, exist_ok=True)
    sides, title = setup(args, work)
    base, head = sides["base"]["tree"], sides["head"]["tree"]

    log = os.path.join(work, "rows.jsonl")
    rows = read_rows(log)
    if not args.report:
        inputs = os.path.join(work, "stdport-inputs")
        fasta = {}
        if not os.path.isdir(inputs):
            for tool, bins in (("bench/stdport/rust", ["gen_inputs"]),
                               ("bench/benchmarks-game/rust", ["fasta"])):
                for b in bins:
                    rvr.sh(["cargo", "build", "--release", "-q", "--manifest-path",
                            os.path.join(head, tool, "Cargo.toml"), "--target-dir",
                            os.path.join(work, "rust"), "--bin", b])
            rvr.sh([os.path.join(work, "rust/release/gen_inputs"), inputs])
        for n in set(STDIN.values()):
            fasta[n] = os.path.join(work, f"fasta-{n}.txt")
            if not os.path.exists(fasta[n]):
                with open(fasta[n], "wb") as f:
                    rvr.sh([os.path.join(work, "rust/release/fasta"), n], stdout=f)
        env = dict(os.environ, STDPORT_INPUTS=inputs)
        starter = childstat(work)
        done = {r["name"] for r in rows}
        names = sorted(set(all_programs(base)) | set(all_programs(head)))
        names = [n for n in names if n not in done
                 and (not args.only or any(s in n for s in args.only))]
        rvr.log(f"{len(names)} programs. {title}")

        # What a run that was stopped had counted already.
        counted, lock = os.path.join(work, "counted.jsonl"), threading.Lock()
        before = {r["name"]: r for r in read_rows(counted)}

        def prepare(name):
            if name in before:
                return before[name]
            row = dict(name=name, args=lookup(ARGS, name) or [], note="")
            row["stdin"] = fasta.get(lookup(STDIN, name))
            why = lookup(SKIP, name)
            if why and name != "websocket/velt/loopback":
                return dict(row, note=why, skipped=True)
            source, built = build_both(sides, name, exes)
            if source is None:
                return dict(row, note=built[0], tree_fails=built[1])
            row.update(source=source, exe=built)
            stopped = {}
            for side in sides:
                st, _, _, err = run(command(row, side), env, PROBE, base, row["stdin"])
                if st != 0:
                    how = f"ran over {PROBE} s" if st is None else f"exit status {st}"
                    last = (err.strip().splitlines() or [""])[0][:120]
                    stopped[side] = f"{side} {how}: {last}"
            if stopped:
                return dict(row, note="; ".join(stopped.values()), tree_fails="head" in stopped)
            row["counted"] = {side: count(row, side, env, work, base) for side in sides}
            rvr.log(f"{name}: {row['counted']}")
            with lock:
                add_row(counted, row)
            return row

        # Counted several at a time first; timed one at a time once nothing else runs.
        with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
            prepared = list(pool.map(prepare, names))
        for row in prepared:
            if row.get("counted") and all(row["counted"].values()):
                row["ms"] = {s: float("inf") for s in sides}
                row["kb"] = {s: 0 for s in sides}
                for i in range(args.runs):
                    for side in (("base", "head") if i % 2 == 0 else ("head", "base")):
                        got = measure(starter, command(row, side), env, PROBE * 4, base,
                                      row["stdin"], work)
                        if got:
                            row["ms"][side] = min(row["ms"][side], got[0])
                            row["kb"][side] = max(row["kb"][side], got[1])
                silent = [s for s in sides if not row["kb"][s]]
                if silent:
                    row["note"] = f"{' and '.join(silent)} failed in every timed run"
                    row["tree_fails"] = "head" in silent
                    row.pop("counted")
                else:
                    row["instr"] = row.pop("counted")
            elif row.get("counted"):
                row["tree_fails"] = not row["counted"]["head"]
                row["note"] = f"cachegrind failed: {row.pop('counted')}"
            rows.append(row)
            add_row(log, row)
    text = report(rows, title, args.runs)
    with open(os.path.join(work, "results.md"), "w") as f:
        f.write(text)
    print(text)
    return 1 if failures(rows) else 0


if __name__ == "__main__":
    sys.exit(main())
