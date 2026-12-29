"""Replay LLD with the same inputs and different executor objects. Linux x64.

WORK=<empty> [ICOUNT=<counter>] python3 compare_links.py <install> <all.o> <read_file.o> <order.o> <regex.o>
"""
from pathlib import Path
import os, random, re, statistics, subprocess as sp, sys, tarfile, time


def replay(root, work, env, name, candidate, small):
    path = work / name
    archive = work / f"{name}.tar"
    if not (path / "response.txt").exists():
        sp.run([root / "bin/velt", "build", work / (name + ".velt"), "-o", work / (name + "-app")],
               cwd=work, env=dict(env, LLD_REPRODUCE=str(archive)), check=True)
        with tarfile.open(archive) as f:
            f.extractall(work, filter="data")
    response = (path / "response.txt").read_text().splitlines()
    def executor(p):
        return p.endswith(".o") and Path(p).name.startswith("hook") and (path / p).stat().st_size > 1_500_000
    orig, = [p for p in response if executor(p)]
    lld = root / "lib/velt/lld"
    rows = {}
    counts = {}
    sizes = {}
    cmds = {}
    for kind, obj in (("full", path / orig), ("all", candidate), ("small", small), ("control", path / orig)):
        rsp = kind + ".rsp"
        (path / rsp).write_text("\n".join(os.path.relpath(obj, path) if p == orig else p for p in response) + "\n")
        cmd = [lld, "-flavor", "gnu", "@" + rsp, "-o", "fresh.out"]
        sp.run(cmd, check=True, cwd=path, env=env)
        fresh = path / "fresh.out"
        sizes[kind] = (obj.stat().st_size, fresh.stat().st_size)
        got = sp.check_output([fresh], cwd=work, env=env)
        if kind == "full":
            expected = got
        assert got == expected, (name, kind, expected, got)
        fresh.replace(path / "last.out")
        cmds[kind] = cmd
        rows[kind] = []
        counts[kind] = []
    for i in range(-2, int(os.getenv("N", "15"))):
        for kind in random.sample(list(rows), len(rows)):
            cmd = cmds[kind]
            t = time.perf_counter()
            sp.run(cmd, cwd=path, env=env, check=True)
            ms = (time.perf_counter() - t) * 1000
            (path / "fresh.out").replace(path / "last.out")
            if i >= 0:
                rows[kind].append(ms)
            if 0 <= i < 3 and "ICOUNT" in os.environ:
                p = sp.run([os.environ["ICOUNT"], *cmd], cwd=path, env=env, check=True, capture_output=True)
                counts[kind].append(int(re.search(rb"icount (\d+)", p.stderr)[1]))
                (path / "fresh.out").replace(path / "last.out")
    for kind, times in rows.items():
        print(name, kind, *sizes[kind], min(counts[kind], default="-"), f"{min(times):.2f}/{statistics.median(times):.2f}", flush=True)


def main():
    root, candidate, *small = map(lambda p: Path(p).resolve(), sys.argv[1:])
    work = Path(os.environ["WORK"]).resolve()
    work.mkdir(parents=True, exist_ok=True)
    env = dict(PATH="/usr/bin:/bin", HOME=str(work), VELT_HOME=str(work / "velt"),
               VELT_LINKER="bundled", VELT_COMPACT_HOOKS="0", VELT_ZIG=os.environ["VELT_ZIG"])
    if not (work / "velt").exists():
        sp.run([root / "bin/velt", "cache", "warm"], env=env, cwd=work, check=True)
    (work / "a.txt").write_text("a file\n")
    for name, obj in zip(["read_file", "order", "regex"], small, strict=True):
        src = Path("tests/golden/std/promise_combinators_order.velt" if name == "order"
                   else f"bench/build/programs/small/{name}.velt")
        text = src.read_text()
        at = text.rfind("\nconsole.log(") + 1 or text.index("console.log(")
        (work / (name + ".velt")).write_text(text[:at] + 'console.log("edit 000001"); ' + text[at:])
        replay(root, work, env, name, candidate, obj)


if __name__ == "__main__":
    main()
