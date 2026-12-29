"""Run in a fresh directory containing a/ and b/ installations of a compiler.
Both include their own snapshot, generator, link kit, hooks and warm examples.
Omit lib/std-unit so cache warm actually has to write a new unit.
Set ICOUNT, VELT_ZIG and, optionally, QUIET_FILE to absolute paths.
"""
from pathlib import Path
import os
import re
import statistics
import subprocess

root = Path.cwd()
quiet = Path(os.environ.get("QUIET_FILE", root / "QUIET"))
count = os.environ["ICOUNT"]
work = root / "inputs"
work.mkdir(exist_ok=True)
os.chdir(work)
Path("hello.velt").write_text('console.log("hello");\n')
Path("file.txt").write_text("contents")


def run(side, home, name, args, *, proof=False, direct=False):
    if quiet.exists():
        raise SystemExit("quiet window")
    bin_name = "veltc" if direct else "velt"
    command = [str(root / side / "bin" / bin_name), *args]
    temp = home / "tmp"
    temp.mkdir(parents=True, exist_ok=True)
    env = dict(PATH="/usr/bin:/bin", LANG="C.UTF-8", HOME=str(home), TMPDIR=str(temp),
               VELT_HOME=str(home / "velt"), VELT_ZIG=os.environ["VELT_ZIG"], VELT_LINKER="bundled")
    if proof:
        env.update(VELT_STD_OBJECT_STATS="1", VELT_UNITS_SAY="1")
    else:
        command.insert(0, count)
    path = home / (name + ".log")
    with path.open("wb") as stream:
        r = subprocess.run(command, env=env, stdout=stream, stderr=subprocess.STDOUT, timeout=600)
    log = path.read_text(errors="replace")
    if r.returncode or any(t in log for t in ("the pinned zig", "no warm-up", "ICE:", "error:", "velt debug-alloc:")):
        raise RuntimeError((command, log[-500:]))
    if proof:
        assert "unit loaded from disk" in log and "sched: object found" in log, log[-600:]
        return
    if name == "warm":
        assert "warmed the build cache with 20 programs" in log and "std's unit is on disk" in log
    return int(re.search(r"^icount (\d+) instructions$", log, re.M)[1])


def source(tag):
    Path("read.velt").write_text(
        'import { readFile } from "velt/fs";\nconst text = await readFile("file.txt");\n'
        'console.log("' + tag + '"); console.log(text);\n')


def measure():
    sums = {}
    reference = None
    for side in "ab":
        assert not (root / side / "lib/std-unit").exists()
    for i, sequence in enumerate(["ab", "ba", "ab"]):
        for side in sequence:
            home = root / f"home-{side}-{i}"
            home.mkdir()
            values = {}
            values["warm"] = run(side, home, "warm", ["cache", "warm"])
            units = list(home.rglob("*.unit"))
            assert len(units) == 1, units
            actual = units[0].read_bytes()
            if reference is None:
                reference = actual
            assert reference == actual, "unit bytes differ"
            print("unit", side, i, len(actual), flush=True)
            values["serialize"] = run(side, home, "serialize",
                                      ["cache", "std-unit", "--out", str(home / "made")], direct=True)
            (shipped,) = (home / "made").glob("*.unit")
            assert shipped.read_bytes() == reference, "shipped unit differs"
            args = ["build", "read.velt", "-o", "read.out"]
            source("first")
            run(side, home, "proof", args, proof=True)
            source("after")
            values["readFile"] = run(side, home, "readFile", args)
            assert subprocess.check_output(["./read.out"], text=True) == "after\ncontents\n"
            values["hello"] = run(side, home, "hello", ["check", "hello.velt"])
            print(side, i, values, flush=True)
            for name, value in values.items():
                sums.setdefault((side, name), []).append(value)
    for k, values in sums.items():
        print(k, statistics.median(values))


measure()
