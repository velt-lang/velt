#!/usr/bin/env python3
# warm.py <name> <tree> <velt> [ENV=V ...]: one `velt cache warm` from an empty VELT_HOME; each process
# of its tree with start, wall and CPU seconds (sampled every 10 ms from /proc)
import os, sys, time, subprocess, shutil, tempfile
name, tree, velt = sys.argv[1:4]
home = tempfile.mkdtemp(prefix=f"home-{name}-", dir="/root/w/homes")
env = {k: v for k, v in os.environ.items() if not k.startswith("VELT_") and k != "CI"}
env.update(VELT_HOME=home, VELT_STD=tree + "/std", VELT_ZIG="/root/.velt/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig")
env.update(a.split("=", 1) for a in sys.argv[4:])
hz = os.sysconf("SC_CLK_TCK")
t0 = time.time()
p = subprocess.Popen([velt, "cache", "warm"], env=env, cwd=home, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=open(home + "/err", "w"))
seen = {}
while p.poll() is None:
    now = time.time() - t0
    kids = {}
    for d in os.listdir("/proc"):
        if not d.isdigit(): continue
        try:
            s = open(f"/proc/{d}/stat").read()
            r = s[s.rindex(")") + 2:].split()
            kids[int(d)] = (int(r[1]), sum(map(int, r[11:15])) / hz)
        except Exception: pass
    want = {p.pid}
    for _ in range(6):
        want |= {k for k, v in kids.items() if v[0] in want}
    for k in want & set(kids):
        try: cmd = open(f"/proc/{k}/cmdline").read().replace("\0", " ").strip()
        except Exception: cmd = ""
        e = seen.setdefault(k, [now, now, 0, "", kids[k][0]])
        e[1] = now; e[2] = max(e[2], kids[k][1])
        if cmd: e[3] = cmd
    time.sleep(0.01)
print(f"== {name} rc {p.returncode} wall {time.time()-t0:.2f} home {home}")
print(open(home + "/err").read())
for k, e in sorted(seen.items(), key=lambda x: x[1][0]):
    c = e[3].replace(tree, "").replace(home, "$H")
    print(f"{e[0]:7.2f} {e[1]-e[0]:6.2f}s cpu {e[2]:6.2f} ppid {e[4]} pid {k} {c[:150]}")
