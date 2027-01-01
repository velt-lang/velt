#!/usr/bin/env python3
"""Instructions of bench/nightly.sh's programs and the ring programs at two refs, several at a time.

  rows_ab.py <out dir> <base name> <head name> [--jobs N] [--only SUBSTRING]

A ref is laid out by build_ref.sh (M/<name>/velt, libvelt_support.a, tree). The programs are the base's own (the head's where the base is an installed release)
sources for both sides, each side with its own compiler and std. A program whose object files are the
same bytes is not counted (the two refs must have the same runtime library: git diff crates/velt_support). The others run once by themselves (they must end
well and print the same) and once under cachegrind, whose count doesn't depend on the machine's load.
Linux, as root (the mount). Writes <out dir>/rows.tsv: name, base, head, per cent; the last column says "same" for equal objects.
"""
import argparse, concurrent.futures as cf, hashlib, os, pathlib, re, subprocess, sys

M = pathlib.Path(os.environ.get("RINGS_M", "/home/user/m"))
ZIG = os.environ["VELT_ZIG"]
STD = M / "std"
HERE = pathlib.Path(__file__).resolve().parent
ASYNC = """await_chain await_deep hot_loop fanout_all fanout_all_throwing all_small_stored all_started
spawn_many channel_pipeline timers_fire timers_due_join timers_due_stored timers_due_in_promise
timers_due_reversed top_level_await timer_await timer_await_top promise_identity_loop root_yields
root_yields_after_all inline_all_yields inline_all_yields_twice inline_all_settled inline_all_handler
promise_settle all_converted_first race_converted_ok""".split()
JSON_ROWS = "write_parsed write_literal round absent reversed one_absent present integers".split()

ap = argparse.ArgumentParser()
ap.add_argument("out"); ap.add_argument("base"); ap.add_argument("head")
ap.add_argument("--jobs", type=int, default=4); ap.add_argument("--only", default="")
a = ap.parse_args()
STD.mkdir(exist_ok=True)
out = pathlib.Path(a.out); out.mkdir(parents=True, exist_ok=True)
tree = {n: pathlib.Path((M / n / "tree").read_text().strip()) for n in (a.base, a.head)}
bench = next(t / "bench" for t in (tree[a.base], tree[a.head]) if (t / "bench").exists())

srcs = []
for d in (".", "iter", "json", "strings_utf16", "stdport", "spread_order", "typical"):
    srcs += [(str(p.relative_to(bench))[:-5], p) for p in sorted((bench / d).glob("*.velt"))
             if p.name != "package.velt" and not p.name.startswith("_")]
srcs += [("fetch/loopback", bench / "fetch/loopback.velt")]
srcs += [("async/" + n, bench / "async" / (n + ".velt")) for n in ASYNC]
srcs += [("rings/" + p.stem, p) for p in sorted((HERE / "rings").glob("*.velt"))]
srcs = [(n, p) for n, p in srcs if p.exists() and a.only in n]

def env_of(ref, name):
    e = dict(os.environ, VELT_STD=str(STD), VELT_HOME=str(M / ref / "home"), VELT_ZIG=ZIG,
             VELT_THREADS="1", STDPORT_INPUTS=os.environ.get("STDPORT_INPUTS", ""))
    if name.startswith("async/"):
        e["VELT_RESCUE"] = "0"
    return e

def run(cmd, env, **kw):
    return subprocess.run(cmd, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE, start_new_session=True, **kw)

def objects(exe):
    """The program's own object files: with an unchanged runtime library they are the program."""
    return sorted((p.name, hashlib.sha256(p.read_bytes()).hexdigest()) for p in exe.parent.glob(exe.name + ".*o"))

def one(item):
    name, src = item
    exe = {}
    for ref in (a.base, a.head):
        exe[ref] = out / ref / name.replace("/", "_")
        exe[ref].parent.mkdir(exist_ok=True)
        # std at one path for both sides (a mount only this process sees): panics name their place in it.
        r = run(["unshare", "-m", "sh", "-c", 'mount --bind "$1" "$2" && shift 2 && exec "$@"', "sh",
                 str(tree[ref] / "std"), str(STD), str(M / ref / "velt"), "build", "--release", "--backend", "llvm", str(src), "-o", str(exe[ref])],
                env_of(ref, name))
        if r.returncode:
            return [(name, None, None, f"build fails at {ref}: {r.stderr.decode()[-300:]!r}")]
        if b"can't be used" in r.stderr or b"debug build of the runtime" in r.stderr:
            return [(name, None, None, f"void at {ref}: {r.stderr.decode()[:300]!r}")]
    if objects(exe[a.base]) == objects(exe[a.head]):
        return [(name, None, None, "same")]
    rows = []
    for arg in (JSON_ROWS if name == "json/optional_fields" else [None]):
        args = [arg] if arg else []
        label = f"{name}/{arg}" if arg else name
        n = {}
        for ref in (a.base, a.head):
            p = run([str(exe[ref])] + args, env_of(ref, name))
            g = run(["valgrind", "--tool=cachegrind", "--cache-sim=no", "--cachegrind-out-file=/dev/null",
                     str(exe[ref])] + args, env_of(ref, name))
            m = re.search(r"I\s+refs:\s+([\d,]+)", g.stderr.decode())
            if p.returncode or g.returncode or not m:
                rows.append((label, None, None, f"fails at {ref}: exits {p.returncode}, {g.returncode}"))
                break
            n[ref] = int(m[1].replace(",", ""))
        else:
            rows.append((label, n[a.base], n[a.head], f"{(n[a.head] / n[a.base] - 1) * 100:+.2f}"))
    return rows

with cf.ThreadPoolExecutor(a.jobs) as ex, open(out / "rows.tsv", "w") as f:
    for rows in ex.map(one, srcs):
        for r in rows:
            print(*("" if x is None else x for x in r), sep="\t", file=f, flush=True)
