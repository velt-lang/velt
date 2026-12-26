#!/usr/bin/env python3
"""Check and debug build of two compilers side by side: seconds, rounds and peak memory (median of N runs,
the sides taking turns, each run a process of its own over a filled VELT_HOME).

    check.py --base TREE --head TREE --work DIR [--runs 5] NAME=PROGRAM[:build]...

A tree is a checkout with its release build in target/release. {tree} in PROGRAM is the side's own checkout.
"""
import argparse, json, os, re, statistics, subprocess, sys, time

ap = argparse.ArgumentParser()
ap.add_argument("--base", required=True); ap.add_argument("--head", required=True)
ap.add_argument("--work", required=True); ap.add_argument("--runs", type=int, default=5)
ap.add_argument("programs", nargs="+")
a = ap.parse_args()
trees = {"base": os.path.abspath(a.base), "head": os.path.abspath(a.head)}
work = os.path.abspath(a.work); os.makedirs(work, exist_ok=True)
sides = ["base", "head"]

def env(side, **more):
    e = {k: v for k, v in os.environ.items() if not k.startswith("VELT_") or k == "VELT_ZIG"}
    e.update(VELT_HOME=f"{work}/home-{side}", VELT_STD=f"{trees[side]}/std", NO_COLOR="1", VELT_BUILD_STAMP="off", **more)
    return e

def run(side, args, cwd, **more):
    err = open(f"{work}/err-{side}.txt", "w+"); t = time.monotonic()
    p = subprocess.Popen([f"{trees[side]}/target/release/velt", *args], cwd=cwd, env=env(side, **more), stdout=err, stderr=err, stdin=subprocess.DEVNULL)
    _, status, use = os.wait4(p.pid, 0); p.returncode = os.waitstatus_to_exitcode(status)
    s = time.monotonic() - t; err.seek(0)
    return s, use.ru_utime + use.ru_stime, use.ru_maxrss / 1024, p.returncode, err.read()

def rounds(text):
    """The rounds of the last table (one before it is a generator's): the sum of the round totals; and the check's own time."""
    tables = re.split(r"(?m)^(?=velt-sema:   check +[0-9.]+ ms  x1$)", text)
    # as bench/sigx_page/check.sh: from the last `check` line to the end
    last = tables[-1]
    n = sum(int(x) for x in re.findall(r"(?m)^velt-sema:   round: .* x(\d+)$", last))
    m = re.search(r"(?m)^velt-sema:   check +([0-9.]+) ms", last)
    return n, float(m.group(1)) / 1000 if m else None

for s in sides:
    os.makedirs(f"{work}/home-{s}", exist_ok=True)
    if not os.path.exists(f"{work}/warm-{s}"):
        r = run(s, ["cache", "warm"], work)
        print(f"{s}: velt cache warm rc={r[3]} {r[0]:.0f}s", flush=True)
        if r[3] == 0: open(f"{work}/warm-{s}", "w").close()
rows = []
for spec in a.programs:
    name, path = spec.split("=", 1); path, build = (path[:-6], True) if path.endswith(":build") else (path, False)
    for what in ["check"] + (["debug build"] if build else []):
        got = {s: [] for s in sides}; bad = {}
        for i in range(a.runs + 1):
            for s in (sides if i % 2 == 0 else sides[::-1]):
                f = path.replace("{tree}", trees[s]); cwd = os.path.dirname(f)
                args = ["check", f] if what == "check" else ["build", f, "-o", f"{work}/out-{s}"]
                r = run(s, args, cwd)
                if r[3]: bad[s] = r[4][-1500:]
                if i: got[s].append(r)
            if bad: break
        row = {"program": name, "what": what}
        for s in sides:
            if s in bad: row[s] = {"failed": bad[s]}; continue
            if not got[s]: continue
            f = path.replace("{tree}", trees[s])
            t = run(s, ["check", f] if what == "check" else ["build", f, "-o", f"{work}/out-{s}"], os.path.dirname(f), VELT_SEMA_TIMINGS="1")
            n, own = rounds(t[4]); open(f"{work}/timings-{name}-{what.replace(' ', '')}-{s}.txt", "w").write(t[4])
            row[s] = {"wall": statistics.median(x[0] for x in got[s]), "walls": [round(x[0], 3) for x in got[s]], "cpu": statistics.median(x[1] for x in got[s]), "mb": statistics.median(x[2] for x in got[s]), "rounds": n, "own": own}
        rows.append(row); json.dump(rows, open(f"{work}/rows.json", "w"), indent=1)
        b, h = row.get("base", {}), row.get("head", {})
        if "wall" in b and "wall" in h:
            print(f"{name} | {what} | {b['wall']:.3f} s ({b['rounds']} rounds, cpu {b['cpu']:.2f}, {b['mb']:.0f} MB) | {h['wall']:.3f} s ({h['rounds']}, cpu {h['cpu']:.2f}, {h['mb']:.0f} MB) | {100*(h['wall']/b['wall']-1):+.1f} % wall {100*(h['cpu']/b['cpu']-1):+.1f} % cpu", flush=True)
        else: print(name, what, "FAILED", {s: (row.get(s) or {}).get("failed", "ok")[-400:] for s in sides}, flush=True)
