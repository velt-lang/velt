#!/usr/bin/env python3
"""Check an installed Linux x64 package with the compact executor.

    WORK=<empty> python3 bench/build/compact.py <install>
    WORK=<empty> ICOUNT=<icount> python3 bench/build/compact.py <install> --old <0.6.0>
    WORK=<empty> VELT_GOLDEN=regex python3 bench/build/compact.py <install> --golden <golden test binary>
    WORK=<empty> python3 bench/build/compact.py <install> --coverage <directory with names.jsonl logs>

For --golden, build the test with cargo test -p veltc --test golden --no-run.
Both debug links must give the same .out and exit code. The usual golden filters apply.
The count is user instructions including the CLI and linker. No stats during measurement.
"""
import argparse
import json
import os
from pathlib import Path
import random
import re
import statistics
import subprocess as sp
import time

SMALL = Path(__file__).resolve().parent / "programs" / "small"
ORDER = SMALL.parents[3] / "tests/golden/std/promise_combinators_order.velt"
SCHED = "lib/hooks/x86_64-unknown-linux-gnu/lang_hooks_sched.o"


def pair(data):
    assert data.startswith(b"veltpai2")
    at = 24 + int.from_bytes(data[8:16], "little")
    assert 24 < at < len(data) and at + int.from_bytes(data[16:24], "little") == len(data)
    return data[24:at], data[at:]


def definitions(path):
    out = sp.check_output(["nm", "-g", "--defined-only", path], text=True)
    return {line.split()[-1] for line in out.splitlines() if line.strip()}


def objects(root, work):
    path = root / SCHED
    plain, pads = pair(path.read_bytes())
    full, alternative = pair(plain)
    other, small = pair(alternative)
    total = sum(p.stat().st_size for p in root.rglob("*") if p.is_file())
    added = len(plain) - len(full)
    print("package bytes without/with the extra object", total - added, total)
    assert added <= 900_000, added
    entries = {line.split()[1] for line in path.with_suffix(".manifest").read_text().splitlines()
               if line.startswith("entry ") and line.split()[1].startswith(("velt_hook_", "velt_obj_"))}
    for name, data in [("pads", pads), ("full", full), ("compact", small)]:
        obj = work / (name + ".o")
        obj.write_bytes(data)
        expected = {s for s in definitions(obj) if s.startswith(("velt_hook_", "velt_obj_"))}
        if name == "compact":
            assert expected and expected < entries
        else:
            assert expected == entries, sorted(expected ^ entries)
        sections = sp.check_output(["readelf", "-SW", obj], text=True, env=dict(os.environ, LC_ALL="C"))
        count = re.search(r"There are (\d+) section headers", sections)[1]
        print(name, len(data), "bytes,", len(expected), "entries,", count, "sections")
    missing = definitions(work / "full.o") - definitions(work / "compact.o")
    assert set(other.decode().split("\0")) == {n for n in missing if not n.startswith("velt_obj_")}
    return full, small


def environment(directory, compact):
    env = {k: v for k, v in os.environ.items() if not k.startswith("VELT_")
           or k == "VELT_ZIG" or k.startswith("VELT_GOLDEN")}
    for skip in ("VELT_GOLDEN_PASSED", "VELT_GOLDEN_RECORD"):
        env.pop(skip, None)
    env.update(HOME=str(directory), VELT_HOME=str(directory / "velt"),
               VELT_LINKER="bundled", VELT_COMPACT_HOOKS=str(int(compact)))
    return env


def coverage(logs, work):
    """Names recorded at the linker, one line per invocation. Count a source only once."""
    offered = definitions(work / "compact.o")
    paths = {}
    for log in logs.rglob("names.jsonl"):
        for line in log.read_text().splitlines():
            path, kind, needed, libraries, _ = json.loads(line)
            choices = paths.setdefault(path, [])
            if kind == "full" and set(libraries) == {"libvelt_support.a"} and set(needed) <= offered:
                kind = "compact"
            choices.append(kind)
    assert paths, "no link inputs found"
    totals = {}
    for path, choices in sorted(paths.items()):
        choice = choices[0] if len(set(choices)) == 1 else "mixed"
        if path.startswith("clock/"):
            print(path, choice)
        else:
            totals[choice] = totals.get(choice, 0) + 1
    print("goldens by executor", totals)


def build(root, env, directory, source, count=False, check=False):
    src = directory / "main.velt"
    src.write_text(source)
    cmd = [root / "bin/velt", "build", "-v", src, "-o", directory / "example"]
    if count:
        cmd.insert(0, os.environ["ICOUNT"])
    if check:
        env = dict(env, VELT_UNITS_SAY="1", VELT_STD_OBJECT_STATS="1")
    t = time.perf_counter()
    p = sp.run(cmd, cwd=directory, env=env, capture_output=True, text=True)
    wall = (time.perf_counter() - t) * 1000
    if p.returncode:
        raise RuntimeError(p.stderr)
    if check:
        assert "built whole-program" not in p.stderr, p.stderr
        print(*[s for s in p.stderr.splitlines() if "executor object:" in s or "velt-units:" in s])
    if count:
        return int(re.search(r"icount (\d+)", p.stderr)[1])
    stages = [float(re.search(r"velt: " + k + r"\s+([0-9.]+)", p.stderr)[1])
              for k in ("lower", "link")]
    return wall, *stages


def check_choice(root, directory, full, small, path):
    original = path.read_text()
    edited = original + "\nconsole.log(Date.now() > 0);\n"
    cases = [(False, original, full), (True, original, small)]
    if path != ORDER:
        cases.extend([(True, edited, full), (True, original, small)])
    for compact, program, expected in cases:
        env = environment(directory, compact)
        if compact:
            env.pop("VELT_COMPACT_HOOKS")  # Check the package default.
        build(root, env, directory, program, check=True)
        placed = [obj.read_bytes() for obj in directory.glob("example.std/hook*.o")]
        assert expected in placed, [len(b) for b in placed]
        assert sum(b in (full, small) for b in placed) == 1
        output = sp.check_output([directory / "example"], env=env, cwd=directory)
        if not compact:
            reference = output
        assert output == reference + (b"true\n" if program == edited else b"")


def check_cached_calls(root, directory, full):
    # The cache can contain calls not present in the final VIR, including digits4.
    # Force the unit even after a first build has learned that a whole check costs less.
    text = (root / "share/velt/warm/number_parse_int.velt").read_text()
    for compact in (False, True):
        env = dict(environment(directory, compact), VELT_UNITS="always", VELT_BUILD_STAMP="off",
                   VELT_STD_OBJECT_FILL="1")
        build(root, env, directory, text, check=True)
        assert any(p.read_bytes() == full for p in directory.glob("example.std/hook*.o"))
        output = sp.check_output([directory / "example"], env=env, cwd=directory)
        if compact:
            assert output == reference
        else:
            reference = output


def measure(sides):
    for name in ("regex", "read_file", "order", "hello"):
        src = (ORDER if name == "order" else SMALL / (name + ".velt")).read_text()
        at = src.rfind("\nconsole.log(") + 1 or src.index("console.log(")
        rows = {side: [] for side in sides}
        counts = {side: [] for side in sides}
        for i in range(-2, 15):
            edit = src[:at] + f'console.log("edit {i + 2:03}"); ' + src[at:]
            for side in random.sample(list(sides), len(sides)):
                row = build(*sides[side], edit)
                if i >= 0:
                    rows[side].append(row)
                if 0 <= i < 3 and "ICOUNT" in os.environ:
                    counts[side].append(build(*sides[side], edit.replace("edit ", "case "), count=True))
        for side, row in rows.items():
            wall, lower, link = zip(*row)
            print(name, side, "instructions", min(counts[side], default="-"),
                  "best/median wall, lower, link",
                  *(f"{min(v):.2f}/{statistics.median(v):.2f}" for v in (wall, lower, link)))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("install", type=Path)
    parser.add_argument("--old", type=Path)
    parser.add_argument("--golden", type=Path)
    parser.add_argument("--coverage", type=Path)
    args = parser.parse_args()
    work = Path(os.environ["WORK"]).resolve()
    work.mkdir(parents=True, exist_ok=True)
    root = args.install.resolve()
    full, small = objects(root, work)
    if args.coverage:
        coverage(args.coverage, work)
        return
    sides = {}
    packages = {"compact": root, "full": root}
    if args.old:
        packages.update(old=args.old.resolve(), control=args.old.resolve())
    for name, package in packages.items():
        directory = work / name
        directory.mkdir()
        (directory / "a.txt").write_text("file\n")
        env = environment(directory, name == "compact")
        sp.run([package / "bin/velt", "cache", "warm"], cwd=directory, env=env, check=True)
        sides[name] = package, env, directory
    # Both directions: warm with =0, consume with =1, and vice versa.
    for side in ("full", "compact"):
        for path in (SMALL / "regex.velt", SMALL / "read_file.velt", ORDER):
            check_choice(root, work / side, full, small, path)
        check_cached_calls(root, work / side, full)
    if args.old:
        measure(sides)
    if args.golden:
        for compact in (False, True):
            env = environment(work / ("compact" if compact else "full"), compact)
            env.update(VELT_GOLDEN_COMPILER=str(root / "bin/veltc"), VELT_GOLDEN_MODES="debug",
                       VELT_GOLDEN_WORK=str(work / f"golden-{compact}"), VELT_PREBUILT_HOOKS="1")
            sp.run([args.golden.resolve(), "--exact", "golden", "--nocapture"], env=env, check=True)


if __name__ == "__main__":
    main()
