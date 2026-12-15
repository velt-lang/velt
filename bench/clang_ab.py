#!/usr/bin/env python3
"""The same programs built by velt with two (or more) clangs: CPU time and instructions retired.

Each program is built once per clang (`VELT_CLANG`), then the builds run interleaved, best of N,
with `VELT_THREADS=1`. CPU time is user + sys from `wait4`; instructions come from
`/usr/bin/time -l` on macOS and are left out elsewhere (use bench/two_compilers_instr.sh's
cachegrind there). Used for #2497 / #4167: which programs depend on the LLVM version that
compiles velt's IR.

usage: VELT_STD=<std> VELT_SUPPORT_LIB=<release libvelt_support.a> \
  bench/clang_ab.py [--velt [<name>=]<velt>]... [--runs N] [--only <substring>] [--work <dir>] \
  [--inputs <dir>] --clang <name>=<path> --clang <name>=<path> ...

`--clang default=` (empty path) is the clang velt picks itself. `--program` adds programs (`--program
structs/vecmath=bench/structs/vecmath_struct.velt`), `--only a,b` runs the names with `a` or `b`. Several `--velt base=<velt>
--velt head=<velt>` compare compilers too: every program is built by each velt with each clang,
and all the builds run interleaved. The benchmarks-game programs
that read stdin need the fasta outputs bench/benchmarks-game/run.sh writes
(`<target>/bench-game/fasta-25000000.txt`, `fasta-5000000.txt`; `--inputs` names that
directory); without them they are skipped. Prints a Markdown table: each build's CPU seconds and
instructions, and each later build against the first.
"""
import argparse
import os
import re
import subprocess
import sys
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
B = os.path.join(ROOT, "bench")
BG = os.path.join(B, "benchmarks-game")

# (name, source, arguments, stdin file in --inputs or None)
GAME = [
    ("mandelbrot", "main_opt", ["16000"], None),
    ("mandelbrot", "main", ["16000"], None),
    ("spectral-norm", "main_opt", ["5500"], None),
    ("spectral-norm", "main", ["5500"], None),
    ("fasta", "main", ["25000000"], None),
    ("k-nucleotide", "main", [], "fasta-25000000.txt"),
    ("reverse-complement", "main", [], "fasta-25000000.txt"),
    ("n-body", "main", ["50000000"], None),
    ("fannkuch-redux", "main", ["12"], None),
    ("binary-trees", "main", ["21"], None),
    ("regex-redux", "main", [], "fasta-5000000.txt"),
]
CPU = ["classes", "closures", "closures_borrowed", "closures_held", "closures_this", "fib",
       "floats", "hashmap", "int32", "loops", "nbody", "shapes", "sort", "strings"]


def programs(inputs):
    out = []
    for prog, stem, args, stdin in GAME:
        out.append((f"bg/{prog} {stem}", os.path.join(BG, prog, stem + ".velt"), args,
                    os.path.join(inputs, stdin) if stdin else None))
    typical = os.path.join(B, "typical")
    for f in sorted(os.listdir(typical)):
        if f.endswith(".velt"):
            out.append(("typical/" + f[:-5], os.path.join(typical, f), [], None))
    for n in CPU:
        out.append(("cpu/" + n, os.path.join(B, n + ".velt"), [], None))
    return out


def run_once(exe, args, stdin, env):
    """CPU seconds (user + sys) and instructions retired (macOS) or None."""
    cmd = [exe] + args
    mac = sys.platform == "darwin"
    if mac:
        cmd = ["/usr/bin/time", "-l"] + cmd
    fin = open(stdin, "rb") if stdin else subprocess.DEVNULL
    try:
        p = subprocess.Popen(cmd, stdin=fin, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
                             env=env)
        err = p.stderr.read().decode(errors="replace")
        _, status, ru = os.wait4(p.pid, 0)
        p.returncode = os.waitstatus_to_exitcode(status)
    finally:
        if stdin:
            fin.close()
    if p.returncode != 0:
        return None
    ins = None
    if mac:
        m = re.search(r"(\d+)\s+instructions retired", err)
        ins = int(m.group(1)) if m else None
    return ru.ru_utime + ru.ru_stime, ins


def wait_quiet(limit):
    if not hasattr(os, "getloadavg"):
        return
    for _ in range(120):
        if os.getloadavg()[0] < limit:
            return
        time.sleep(10)


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--velt", action="append", help="[<name>=]<velt> (repeat to compare)")
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--only", default="", help="substrings of the names to run, comma-separated")
    ap.add_argument("--program", action="append", default=[],
                    help="<name>=<file.velt>[,<arg>...]: one more program")
    ap.add_argument("--work", default=os.path.join(ROOT, "target", "clang-ab"))
    ap.add_argument("--inputs", default=os.path.join(ROOT, "target", "bench-game"))
    ap.add_argument("--load", type=float, default=2.5, help="wait for a 1-minute load below this")
    ap.add_argument("--clang", action="append", required=True, help="<name>=<path>")
    a = ap.parse_args()
    velts = []
    for v in a.velt or [os.path.join(ROOT, "target", "release", "velt")]:
        name, eq, path = v.partition("=")
        velts.append((name, path) if eq else ("", v))
    # One build per velt and clang: (label, velt, clang path).
    clangs = []
    for vname, velt in velts:
        for c in a.clang:
            name, _, path = c.partition("=")
            clangs.append((f"{vname}:{name}" if vname else name, velt, path))
    if len(clangs) < 2:
        ap.error("give at least two --clang or two --velt")
    os.makedirs(a.work, exist_ok=True)
    env0 = dict(os.environ, VELT_BUILD_CACHE="off", VELT_THREADS="1")
    env0.pop("VELT_CLANG", None)

    def exe(name, c):
        return os.path.join(a.work, re.sub(r"[^\w.-]", "_", f"{name}-{c}"))

    progs = []
    extra = []
    for p in a.program:
        name, _, rest = p.partition("=")
        src, *args = rest.split(",")
        extra.append((name, src, args, None))
    only = [s for s in a.only.split(",") if s]
    for name, src, args, stdin in programs(a.inputs) + extra:
        if only and not any(s in name for s in only):
            continue
        if stdin and not os.path.exists(stdin):
            print(f"{name}: no {stdin} (run bench/benchmarks-game/run.sh once), skipped",
                  file=sys.stderr)
            continue
        ok = True
        for c, velt, path in clangs:
            env = dict(env0)
            if path:
                env["VELT_CLANG"] = path
            r = subprocess.run([velt, "build", "--release", src, "-o", exe(name, c)], env=env,
                               capture_output=True, text=True)
            if r.returncode != 0:
                print(f"{name} [{c}]: build failed: {r.stderr[-400:]}", file=sys.stderr)
                ok = False
        if ok:
            progs.append((name, args, stdin))

    best = {}
    for _ in range(a.runs):
        wait_quiet(a.load)
        for name, args, stdin in progs:
            for c, _, _ in clangs:
                r = run_once(exe(name, c), args, stdin, env0)
                if r is None:
                    print(f"{name} [{c}]: run failed", file=sys.stderr)
                    continue
                cpu, ins = r
                old = best.get((name, c))
                if old:
                    cpu = min(cpu, old[0])
                    ins = min(ins, old[1]) if ins is not None and old[1] is not None else ins
                best[(name, c)] = (cpu, ins)

    first = clangs[0][0]
    cols = [f"CPU s {c}" for c, _, _ in clangs] + [f"instr {c}" for c, _, _ in clangs]
    cols += [f"{c}/{first} CPU" for c, _, _ in clangs[1:]]
    cols += [f"{c}/{first} instr" for c, _, _ in clangs[1:]]
    print("| program | " + " | ".join(cols) + " |")
    print("|---|" + "---:|" * len(cols))
    for name, _, _ in progs:
        rows = [best.get((name, c)) for c, _, _ in clangs]
        if any(r is None for r in rows):
            continue
        cells = [f"{r[0]:.3f}" for r in rows]
        cells += [f"{r[1] / 1e6:.1f}M" if r[1] else "" for r in rows]
        base = rows[0]
        cells += [f"{r[0] / base[0]:.2f}" if base[0] > 0 else "" for r in rows[1:]]
        cells += [f"{r[1] / base[1]:.2f}" if r[1] and base[1] else "" for r in rows[1:]]
        print(f"| {name} | " + " | ".join(cells) + " |")
    print(f"\nBest of {a.runs} interleaved runs, VELT_THREADS=1, CPU = user + sys.")


if __name__ == "__main__":
    main()
