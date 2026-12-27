"""Time release edits with --timings and no object statistics, alternating the arms."""
import re
import shutil
import statistics
import subprocess
import sys

from build import compiler, env, inputs, root, run, warmed

arms = sys.argv[1].split(",")
for name in sys.argv[2:]:
    totals = {a: {} for a in arms}
    for n in range(-1, 5):
        for a in arms[n % len(arms):] + arms[:n % len(arms)]:
            home = root / f"check-{a}-home"
            if n < 0:
                if home.exists():
                    shutil.rmtree(home)
                template = warmed(a)
                subprocess.run(["cp", "-a", "--reflink=auto", template, home], check=True)
            source = root / ("old" if a == "old" else "new") / inputs[name]
            src = source.read_text()
            log = root / f"timings-{name}-{n}-{a}.log"
            try:
                if n >= 0:
                    source.write_text(src.replace("console.log(", f'console.log("edit{n}"); console.log(', 1))
                run([compiler(a), "build", "--release", "--timings", source, "-o", root / "check-out"],
                    env(a, home), source.parent, log)
            finally:
                source.write_text(src)
            if n >= 0:
                entries = re.findall(r"^velt: (\S.*?)\s+([\d.]+) ms", log.read_text(), re.M)
                assert entries, log
                for stage, ms in entries:
                    totals[a].setdefault(stage, []).append(float(ms))
    for a, times in totals.items():
        print(name, a, *(f"{k} {min(t):.1f}/{statistics.median(t):.1f}"
                         for k, t in times.items()), flush=True)
