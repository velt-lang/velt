"""Whole edit builds through the installed command, comparing the bundled lld's thread counts.

Linux x64. Start with an empty WORK and VELT_ZIG pinned.
    WORK=<dir> python3 bench/build/link_whole.py <install> [rounds]

By default use a package without a thread limit and compare with --threads=1.
Set BEFORE=<install> to compare the changed package against two copies of that
baseline without wrappers. OLD=<0.6.0> adds two controls, ICOUNT=<icount> counts
three edits separately. CASES=read_file,regex,order,hello,app10000 selects programs.
Each control gets its own fresh home and warm-up. Never modifies the original installation.
"""
import os
from pathlib import Path
import random
import re
import resource
import shutil
import statistics
import subprocess as sp
import sys
import time


def row(root, env, src, out, count=False):
    cmd = [root / "bin/velt", "build", "-v", src, "-o", out]
    if count:
        cmd.insert(0, os.environ["ICOUNT"])
    before = resource.getrusage(resource.RUSAGE_CHILDREN)
    start = time.perf_counter()
    p = sp.run(cmd, cwd=src.parent, env=env, text=True, capture_output=True)
    wall = (time.perf_counter() - start) * 1000
    if p.returncode:
        raise RuntimeError(p.stderr)
    link = float(re.search(r"velt: link\s+([0-9.]+)", p.stderr)[1])
    assert link > 0 and "up to date" not in p.stderr, p.stderr
    if count:
        return int(re.search(r"icount (\d+)", p.stderr)[1])
    after = resource.getrusage(resource.RUSAGE_CHILDREN)
    user = 1000 * (after.ru_utime - before.ru_utime)
    system = 1000 * (after.ru_stime - before.ru_stime)
    return (wall, link, after.ru_nvcsw - before.ru_nvcsw, after.ru_nivcsw - before.ru_nivcsw,
            user, system, user + system, after.ru_minflt - before.ru_minflt)


def interval(samples):
    rng = random.Random(7066)
    picked = [statistics.median(rng.choices(samples, k=len(samples))) for _ in range(5000)]
    picked.sort()
    return [round(x, 2) for x in (statistics.median(samples), picked[125], picked[-126])]


def packages(work):
    install = Path(sys.argv[1]).resolve()
    if "BEFORE" in os.environ:
        base = Path(os.environ["BEFORE"]).resolve()
        return dict(base=base, one=install, again=base)
    root = work / "package"
    shutil.copytree(install, root, symlinks=True)
    linker = root / "lib/velt/lld"
    linker.rename(linker.with_name("lld-bin"))
    linker.write_text("""#!/bin/sh
set -eu
if [ "$ONE" = 1 ]; then set -- "$@" --threads=1; fi
exec "${0%/*}/lld-bin" "$@"
""")
    linker.chmod(0o755)
    return dict(base=root, one=root, again=root)


def main():
    work = Path(os.environ["WORK"]).resolve()
    work.mkdir(parents=True, exist_ok=True)
    roots = packages(work)
    if "OLD" in os.environ:
        old = Path(os.environ["OLD"]).resolve()
        roots.update(old=old, control=old)
    rounds = int(sys.argv[2]) if len(sys.argv) > 2 else 41
    small = Path("bench/build/programs/small")
    sides = {}
    for label, root in roots.items():
        home = work / label
        home.mkdir()
        env = dict(PATH="/usr/bin:/bin", HOME=str(home), VELT_HOME=str(home / "velt"),
                   VELT_LINKER="bundled", VELT_ZIG=os.environ["VELT_ZIG"],
                   ONE=str(int(label == "one")))
        sp.run([root / "bin/velt", "cache", "warm"], cwd=home, env=env, check=True)
        sides[label] = env
    print("best/median", *sides, "paired change and bootstrap 95% interval")
    for name in os.environ.get("CASES", "hello,plain,read_file,order,regex").split(","):
        source = work / (name + ".velt")
        if name == "app10000":
            sp.run([sys.executable, "bench/compile/scale/app.py", "10000", work / name], check=True)
            source = path = work / name / "main.velt"
        elif name == "order":
            path = Path("tests/golden/std/promise_combinators_order.velt")
        else:
            path = small / (name + ".velt")
        text = path.read_text()
        at = text.rindex("console.log(")
        rows = {k: [] for k in sides}
        counts = {k: [] for k in sides}
        for i in range(-2, rounds):
            edit = text[:at] + f'console.log("edit {i+2:06d}"); ' + text[at:]
            source.write_text(edit)
            first = None
            for label in random.sample(list(sides), len(sides)):
                env = sides[label]
                out = Path(env["HOME"]) / name
                if i == -2 and name in ("read_file", "regex", "order") and label not in ("old", "control"):
                    probe = dict(env, VELT_STD_OBJECT_STATS="1", VELT_UNITS_SAY="1")
                    p = sp.run([roots[label] / "bin/velt", "build", source, "-o", out],
                               cwd=source.parent, env=probe, capture_output=True, text=True)
                    assert p.returncode == 0 and "object found" in p.stderr, p.stderr
                    assert "built whole-program" not in p.stderr
                    print(label, name, "hooks found", p.stderr.count("object found"), flush=True)
                    continue
                times = row(roots[label], env, source, out)
                if i >= 0:
                    rows[label].append(times)
                # The wrapper changes only the number of threads. Distinct toolchains
                # can emit different build IDs, even with identical program code.
                if "BEFORE" not in os.environ and label in ("base", "one", "again"):
                    binary = out.read_bytes()
                    if first is None:
                        first = binary
                    assert first == binary, (name, label, i)
            if "ICOUNT" in os.environ and 0 <= i < 3:
                source.write_text(text[:at] + f'console.log("case {i:06d}"); ' + text[at:])
                for label in random.sample(list(sides), len(sides)):
                    env = sides[label]
                    out = Path(env["HOME"]) / name
                    counts[label].append(row(roots[label], env, source, out, True))
        out = work / "one" / name
        objs = list(out.parent.glob(name + ".*o")) + list(out.with_suffix(".std").glob("*.o"))
        print(name, sum(p.stat().st_size for p in objs), "object bytes", flush=True)
        if "ICOUNT" in os.environ:
            print("instructions", {k: min(v) for k, v in counts.items()})
        for k, stage in enumerate(("wall", "link", "voluntary", "involuntary",
                                   "user", "system", "user+system", "minor faults")):
            stats = [f"{min(z):.2f}/{statistics.median(z):.2f}"
                     for xs in rows.values() for z in [[m[k] for m in xs]]]
            delta = [y[k] - (x[k] + z[k]) / 2
                     for x, y, z in zip(rows["base"], rows["one"], rows["again"])]
            print(stage, *stats, interval(delta), flush=True)


if __name__ == "__main__":
    main()
