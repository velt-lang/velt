#!/usr/bin/env python3
# ref_all.py <velt> <out.jsonl> <jobs> [list]: every golden built by the unit (VELT_UNITS=always) with the walk and live checks:
# which build whole-program, and why; every internal error. Goes on where <out.jsonl> stops.
import subprocess, os, glob, sys, json, shutil, time
from concurrent.futures import ThreadPoolExecutor
R = "/root/w/reb"; V, OUT, J = sys.argv[1], sys.argv[2], int(sys.argv[3])
own = lambda f: not os.path.basename(f).startswith("_") and os.path.basename(f) != "package.velt" and "/errors/" not in f and not os.path.exists(f[:-5] + ".err")
F = sorted(f for f in glob.glob(R + "/tests/golden/**/*.velt", recursive=True) if own(f) and "/_" not in f[len(R):])
if len(sys.argv) > 4: F = [l.strip() for l in open(sys.argv[4]) if l.strip()]
done = {json.loads(l)["f"] for l in open(OUT)} if os.path.exists(OUT) else set()
tag = os.path.basename(OUT).split(".")[0]
def warm():
    """std's unit in this run's own directory, before the first program"""
    d = f"/root/w/homes/ref-{tag}-warm"; os.makedirs(d, exist_ok=True); open(d + "/m.velt", "w").write('console.log("u");\n')
    e = {k: v for k, v in os.environ.items() if not k.startswith("VELT_")}
    e.update(VELT_STD=R + "/std", VELT_HOME=f"/root/w/homes/ref-{tag}-home", VELT_BUILD_CACHE=f"/root/w/homes/ref-{tag}-cache", VELT_UNITS="2", VELT_UNITS_DISK=f"/root/w/homes/ref-{tag}-disk", VELT_UNITS_MAKE="1")
    print("warm", subprocess.run([V, "check", d + "/m.velt"], env=e, capture_output=True, text=True).stderr[-160:].strip(), flush=True)
warm()
def one(f):
    d = f"/root/w/homes/ref-{tag}/{abs(hash(f))}"; os.makedirs(d, exist_ok=True)
    e = {k: v for k, v in os.environ.items() if not k.startswith("VELT_")}
    e.update(VELT_STD=R + "/std", VELT_HOME=f"/root/w/homes/ref-{tag}-home", VELT_BUILD_CACHE=f"/root/w/homes/ref-{tag}-cache", VELT_BUILD_STAMP="off", VELT_CACHE_WARM="off",
             VELT_UNITS="always", VELT_UNITS_DISK=f"/root/w/homes/ref-{tag}-disk", VELT_UNITS_SAY="1", VELT_UNITS_WALK_CHECK="1", VELT_LIVE_CHECK="1", VELT_ZIG="/root/.velt/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig")
    t = time.time()
    try:
        r = subprocess.run([V, "build", f, "--emit", "obj", "-o", d + "/a.o"], cwd=d, env=e, capture_output=True, text=True, errors="replace"); rc, err = r.returncode, r.stderr
    except Exception as x: rc, err = -99, str(x)
    shutil.rmtree(d, ignore_errors=True)
    said = [l[:200] for l in err.split("\n") if "whole-program" in l or "can't serve" in l or "is made by" in l]
    ice = err[err.find("ICE"):][:400] if "ICE" in err or "panicked" in err else ""
    first = next((l[:200] for l in err.split("\n") if "error" in l), "") if rc else ""
    return dict(f=f, rc=rc, said=said, ice=ice, err=first, unit="unit loaded from disk" in err, s=round(time.time() - t, 1))
with open(OUT, "a") as out, ThreadPoolExecutor(J) as ex:
    for r in ex.map(one, [f for f in F if f not in done]):
        out.write(json.dumps(r) + "\n"); out.flush()
        if r["ice"]: print("ICE", r["f"][len(R):], r["ice"][:200], flush=True)
rs = [json.loads(l) for l in open(OUT)]
print("files", len(rs), "rc!=0", sum(r["rc"] != 0 for r in rs), "by the unit", sum(r["unit"] for r in rs), "whole", sum(bool(r["said"]) for r in rs), "ice", sum(bool(r["ice"]) for r in rs))
