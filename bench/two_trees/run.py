#!/usr/bin/env python3
"""Instructions (cachegrind, one worker) of programs built by two compilers, release and debug.

    run.py --base TREE --head TREE --work DIR NAME=PROGRAM[,ARG...]...

A name starting with `http:` is a server on the port of its first argument: instructions a request (bench/http/count.sh).
"""
import argparse, concurrent.futures, json, os, re, subprocess
ap = argparse.ArgumentParser()
for x in ("base", "head", "work"): ap.add_argument("--" + x, required=True)
ap.add_argument("--jobs", type=int, default=3); ap.add_argument("programs", nargs="+")
a = ap.parse_args(); trees = {"base": os.path.abspath(a.base), "head": os.path.abspath(a.head)}; work = os.path.abspath(a.work)
os.makedirs(f"{work}/run", exist_ok=True)
def env(side, **m):
    e = {k: v for k, v in os.environ.items() if not k.startswith("VELT_") or k == "VELT_ZIG"}
    e.update(VELT_HOME=f"{work}/home-{side}", VELT_STD=f"{trees[side]}/std", NO_COLOR="1", **m); return e
def one(job):
    spec, mode, side = job; name, rest = spec.split("=", 1); prog, *args = rest.split(","); prog = prog.replace("{tree}", trees[side])
    exe = f"{work}/run/{name.replace(':', '_')}-{mode}-{side}"
    b = subprocess.run([f"{trees[side]}/target/release/velt", "build", prog, "-o", exe] + (["--release"] if mode == "release" else []), cwd=os.path.dirname(prog), env=env(side), capture_output=True, text=True)
    if b.returncode: return job, None, "build failed: " + b.stderr[-600:]
    if name.startswith("http:"):
        r = subprocess.run(["bash", f"{trees['head']}/bench/http/count.sh", exe, "-"], env=env(side, N="2000", RUNS="2", SCENARIOS=f"techempower:seq:{args[0]}:1") | {"PATH": os.environ["PATH"]}, capture_output=True, text=True)
        n = [int(x) for x in re.findall(r"run\d+ (\d+)$", r.stdout, re.M)]
        return job, (min(n) if n else None), "" if n else r.stdout[-300:] + r.stderr[-300:]
    r = subprocess.run(["valgrind", "--tool=cachegrind", "--cache-sim=no", "--cachegrind-out-file=" + exe + ".cg", exe, *args], env=env(side, VELT_THREADS="1"), capture_output=True, text=True)
    m = re.search(r"I\s+refs:\s+([\d,]+)", r.stderr)
    return job, int(m.group(1).replace(",", "")) if m else None, r.stdout if m else r.stderr[-400:]
jobs = [(p, m, s) for p in a.programs for m in ("release", "debug") for s in ("base", "head")]
got = {}
with concurrent.futures.ThreadPoolExecutor(a.jobs) as ex:
    for job, n, out in ex.map(one, jobs):
        got[job] = (n, out); p, m, s = job
        if s == "head":
            b, h = got[(p, m, "base")], got[job]; name = p.split("=")[0]
            if b[0] and h[0]: print(f"{name} | {m} | {b[0]:,} | {h[0]:,} | {100*(h[0]/b[0]-1):+.2f} %" + ("" if b[1] == h[1] else " | OUTPUT DIFFERS"), flush=True)
            else: print(name, m, "FAILED", b[1][-300:] if not b[0] else "", h[1][-300:] if not h[0] else "", flush=True)
json.dump([[*j, *v] for j, v in got.items()], open(f"{work}/run.json", "w"), indent=1)
