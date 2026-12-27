"""Time the check inside a release build. Use --timings without object statistics."""
from pathlib import Path
import re
import statistics
import subprocess

from build import env, inputs, new, root, run

source = root / "new" / inputs["readfile"]
totals = {"base": [], "B": []}
for n in range(10):
    for a in (["base", "B"] if n % 2 == 0 else ["B", "base"]):
        home = root / "check-home"
        if home.exists():
            import shutil
            shutil.rmtree(home)
        subprocess.run(["cp", "-a", "--reflink=auto", root / "warm", home], check=True)
        log = root / f"timings-{n}-{a}.log"
        run([new, "build", "--release", "--timings", source, "-o", root / "check-out"],
            env(a, home), source.parent, log)
        output = log.read_text()
        times = re.findall(r"^velt: sema(?: \([^)]+\))?\s+([\d.]+) ms", output, re.M)
        assert times, output
        totals[a].append(sum(map(float, times)))
for a, t in totals.items():
    print(a, min(t), statistics.median(t), t)
