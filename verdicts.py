"""Run in the candidate checkout. Pass the base and candidate velt paths, then shard i n.
Both compilers use the checkout's std. Compile the same programs without executing them.
The new regression program is labelled separately. Print each difference and totals.
"""
import collections
import concurrent.futures
import os
from pathlib import Path
import signal
import subprocess as sp
import sys
import tempfile

root = Path.cwd()
compilers = [Path(p).resolve(strict=True) for p in sys.argv[1:3]]
i, n = map(int, sys.argv[3:5])
assert 1 <= i <= n
jobs = int(os.environ.get("VERDICT_JOBS", "3"))
new = {"closure_kept_beside_sent_text.velt", "closure_kept_beside_sent_field.velt"}
files = sorted(p.relative_to(root) for area in ("lang", "std")
               for p in (root / "tests/golden" / area).rglob("*.velt")
               if p.name != "package.velt" and not any(s.startswith("_") for s in p.relative_to(root).parts))
assert files and (root / "std").is_dir()
print("shard", i, n, "of", len(files), "programs", flush=True)
for path in compilers:
    sp.run([path, "--version"], check=True)

def verdict(source, side):
    env = dict(os.environ, VELT_HOME=str(work / str(side)), VELT_STD=str(root / "std"),
               VELT_BUILD_CACHE=str(work / str(side) / "cache"), VELT_BUILD_STAMP="off",
               VELT_UNITS="off", VELT_THREADS="1")
    child = sp.Popen([compilers[side], "build", "--emit=vir", root / source],
                     cwd=work, env=env, stdout=sp.DEVNULL, stderr=sp.PIPE, start_new_session=True)
    try:
        _, log = child.communicate(timeout=180)
    except sp.TimeoutExpired:
        os.killpg(child.pid, signal.SIGKILL)
        child.communicate()
        return "error", "timeout"
    first = log.decode(errors="replace").strip().splitlines()[:1]
    if child.returncode not in (0, 1) or any(t in log for t in (b"ICE:", b"panic:", b"panicked at", b"internal compiler error")):
        return "error", (child.returncode, first)
    return ("yes" if child.returncode == 0 else "no"), first

def compare(p):
    rows = [verdict(p, s) for s in range(2)]
    a,b = [x[0] for x in rows]
    if a != b or "error" in (a,b) or p.name in new:
        print(p, rows, flush=True)
    return ("new" if p.name in new else p.parts[2]), a, b

with tempfile.TemporaryDirectory() as directory:
    work = Path(directory)
    with concurrent.futures.ThreadPoolExecutor(jobs) as pool:
        counts = collections.Counter()
        for k, row in enumerate(pool.map(compare, files[i-1::n]), 1):
            counts[row] += 1
            if k % 250 == 0:
                print("done", k, flush=True)
    for (area,a,b), count in sorted(counts.items()):
        print("verdict", area, a, b, count)
    if any("error" in k or (k[0] != "new" and k[1] != k[2]) for k in counts):
        raise SystemExit(1)
