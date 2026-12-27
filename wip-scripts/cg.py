#!/usr/bin/env python3
# cg.py <velt> <std or -> <always|off> <program> <tag>: callgrind of `velt build` after an edit, with a warmed cache
import subprocess, os, sys, re
V, S, U, P, tag = sys.argv[1:6]
D = "/root/w/cgr/" + tag; os.makedirs(D, exist_ok=True); src = open(P).read(); f = D + "/main.velt"
e = {k: v for k, v in os.environ.items() if not k.startswith("VELT_")}
e.update(VELT_HOME=D + "/home", VELT_BUILD_CACHE=D + "/cache", VELT_UNITS=U, VELT_CACHE_WARM="off", VELT_ZIG="/root/.velt/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig")
if S != "-": e["VELT_STD"] = S
if not os.path.exists(D + "/warm"): open(D + "/warm", "w").close(); w = subprocess.run([V, "cache", "warm"], capture_output=True, text=True, env=dict(e, VELT_UNITS="auto", VELT_CACHE_WARM="on"), cwd=D); print("warm", w.returncode, w.stderr[-160:].strip().replace("\n", " | "), flush=True)
def run(n, pre=[], more={}):
    open(f, "w").write(src + f"\n// edit {n} {os.getpid()}\n")
    r = subprocess.run(pre + [V, "build", f, "-o", D + "/out"], capture_output=True, text=True, errors="replace", env=dict(e, **more), cwd=D)
    if r.returncode: print("FAILED", r.stderr[-400:]); sys.exit(1)
    return r.stderr
for n in 1, 2: run(n)
print(run(3, more=dict(VELT_UNITS_SAY="1"))[-300:].strip())
t = run(4, ["valgrind", "--tool=callgrind", "--callgrind-out-file=" + D + "/cg.out"])
print(tag, round(int(re.search(r"Collected : (\d+)", t)[1]) / 1e6, 1), "M", flush=True)
