#!/usr/bin/env python3
"""A one-line edit with two compilers, the sides taking turns: `velt dev`'s reload (its kept check) or a debug build.

    edit.py --base TREE --head TREE --work DIR [--runs 5] dev|build NAME=PROGRAM:FILE:OLD:NEW...

OLD in FILE (relative to PROGRAM's directory) becomes NEW, whose `%n` is another number each time; the file is restored.
"""
import argparse, os, re, signal, statistics, subprocess, threading, time
ap = argparse.ArgumentParser()
for x in ("base", "head", "work"): ap.add_argument("--" + x, required=True)
ap.add_argument("--runs", type=int, default=5); ap.add_argument("mode", choices=["dev", "build"]); ap.add_argument("programs", nargs="+")
a = ap.parse_args(); trees = {"base": os.path.abspath(a.base), "head": os.path.abspath(a.head)}; work = os.path.abspath(a.work)
def env(side):
    e = {k: v for k, v in os.environ.items() if not k.startswith("VELT_") or k == "VELT_ZIG"}
    e.update(VELT_HOME=f"{work}/home-{side}", VELT_STD=f"{trees[side]}/std", NO_COLOR="1"); return e
END = re.compile(r"velt dev: (hot-swapped .* in (\d+(?:\.\d+)?) ms|reloaded in (\d+(?:\.\d+)?) ms|restarted .* in (\d+(?:\.\d+)?) ms|build failed.*)")
class Dev:
    def __init__(self, side, prog):
        self.lines = []; self.new = threading.Condition()
        self.p = subprocess.Popen([f"{trees[side]}/target/release/velt", "dev", prog], cwd=os.path.dirname(prog), env=env(side), stdout=subprocess.PIPE, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, text=True, start_new_session=True)
        threading.Thread(target=self.read, daemon=True).start()
    def read(self):
        for l in self.p.stdout:
            with self.new: self.lines.append((time.monotonic(), l.rstrip())); self.new.notify_all()
    def wait(self, want, since, limit=300):
        end = time.monotonic() + limit
        with self.new:
            while True:
                for t, l in self.lines[since:]:
                    if want(l): return t, l
                if time.monotonic() > end or self.p.poll() is not None: raise SystemExit("no answer from velt dev:\n" + "\n".join(l for _, l in self.lines[-15:]))
                self.new.wait(1)
    def stop(self):
        os.killpg(self.p.pid, signal.SIGINT)
        try: self.p.wait(20)
        except subprocess.TimeoutExpired: os.killpg(self.p.pid, signal.SIGKILL)
n = 1000
for spec in a.programs:
    name, rest = spec.split("=", 1); prog, file, old, new = rest.split(":", 3); got = {"base": [], "head": []}; said = {}
    path = {s: os.path.join(os.path.dirname(prog.replace("{tree}", trees[s])), file) for s in trees}
    text = {s: open(path[s]).read() for s in trees}
    for s in trees: assert text[s].count(old) >= 1, (name, s, old)
    def write(s, k): open(path[s], "w").write(text[s].replace(old, new.replace("%n", str(k)), 1))
    try:
        if a.mode == "dev":
            # One after the other: two servers can't have one port, and an idle one still costs time.
            for s in trees:
                d = Dev(s, prog.replace("{tree}", trees[s])); d.wait(lambda l: "velt dev: started in" in l, 0); time.sleep(8)
                for i in range(a.runs + 1):
                    n += 1; at = len(d.lines); t = time.monotonic(); write(s, n); e, l = d.wait(lambda l: END.search(l), at)
                    if i: got[s].append(e - t)
                    said.setdefault(s, []).append(re.sub(r"[\d.]+ ms", "", END.search(l).group(1)).strip()); time.sleep(3)
                d.stop(); open(path[s], "w").write(text[s])
        else:
            for i in range(a.runs + 1):
                for s in (list(trees) if i % 2 else list(trees)[::-1]):
                    n += 1; write(s, n); p = prog.replace("{tree}", trees[s]); t = time.monotonic()
                    r = subprocess.run([f"{trees[s]}/target/release/velt", "build", p, "-o", f"{work}/edit-{s}"], cwd=os.path.dirname(p), env=env(s), capture_output=True, text=True)
                    if r.returncode: raise SystemExit(f"{name} {s}: " + r.stderr[-800:])
                    if i: got[s].append(time.monotonic() - t)
                    open(path[s], "w").write(text[s])
    finally:
        for s in trees: open(path[s], "w").write(text[s])
    b, h = (statistics.median(got[s]) for s in ("base", "head"))
    print(f"{name} | {a.mode} after an edit | {b:.3f} s | {h:.3f} s | {100*(h/b-1):+.1f} % | {[round(x,2) for x in got['base']]} {[round(x,2) for x in got['head']]}" + (f" | {said['base'][-1]} / {said['head'][-1]}" if said else ""), flush=True)
