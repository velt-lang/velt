"""Replay a Linux package's bundled lld on debug object files.

From the checkout, with VELT_ZIG pinned and a fresh WORK for each toolchain:
    WORK=<dir> N=51 python3 bench/build/link_threads.py <toolchain> [ref]
Optional: ICOUNT=<icount>, ONLY=hello,read_file,regex, FAST=1.
Use a package without a thread limit to get lld's default for the control.
VERIFY=1 checks a package with the limit instead, including --release -g.
"""
import os
from pathlib import Path
import random
import re
import statistics
import subprocess as sp
import sys
import tarfile
import time


def sources(work, ref):
    small = Path("bench/build/programs/small")
    scale = "bench/compile/scale/app.py"
    if not (work / "examples").exists():
        archive = sp.check_output([
            "git", "archive", ref, "packages/http-server", "examples/http_hello.velt",
            "examples/todo_api.velt", "examples/package.velt", small, scale, "bench/gpu",
            "tests/golden/std/promise_combinators_order.velt",
        ])
        sp.run(["tar", "-x", "-C", work], input=archive, check=True)
    os.chdir(work)
    programs = {s: small / (s + ".velt") for s in ("hello", "read_file", "regex", "plain")}
    programs["order"] = Path("tests/golden/std/promise_combinators_order.velt")
    programs["gpu"] = Path("bench/gpu/compare.velt")
    for name in ("http_hello", "todo_api"):
        programs[name] = Path("examples") / (name + ".velt")
    for size in ("1000", "10000"):
        if not Path(size).exists():
            sp.run([sys.executable, scale, size, size], check=True)
        programs["app" + size] = Path(size) / "main.velt"
    return programs


def replay(root, env, name, src):
    directory = Path(name)
    archive = Path(name + ".tar").resolve()
    exe = Path(name + ".exe")
    if not (directory / "response.txt").exists():
        p = sp.run([root / "bin/velt", "build", src, "-o", exe],
                   env=dict(env, LLD_REPRODUCE=str(archive), VELT_STD_OBJECT_STATS="1",
                            VELT_UNITS_SAY="1"), text=True, capture_output=True)
        assert p.returncode == 0, p.stderr
        if name in ("read_file", "order", "regex") and (root / "bin/veltc").exists():
            assert "object found" in p.stderr and "built whole-program" not in p.stderr
            print(name, "hooks found", p.stderr.count("object found"), flush=True)
        with tarfile.open(archive) as f:
            f.extractall(filter="data")
    response = (directory / "response.txt").read_text()
    assert "--threads" not in response
    sizes = [o.stat().st_size for o in directory.rglob("*.o") if o.name != "crt1.o"]
    cmd = [root / "lib/velt/lld", "-flavor", "gnu", "@response.txt"]
    flags = {"default": [], "one": ["--threads=1"], "again": []}
    if "FAST" in os.environ:
        flags["fast"] = ["--build-id=fast"]
        flags["both"] = ["--threads=1", "--build-id=fast"]
    rows = {k: [] for k in flags}
    counts = {k: [] for k in flags}
    usage = {k: [] for k in flags}
    reference = {}
    for i in range(-2, int(os.getenv("N", 21))):
        for k in random.sample(list(rows), len(rows)):
            args = [*cmd, *flags[k], "-o", "fresh.out"]
            start = time.perf_counter()
            proc = sp.Popen(args, cwd=directory, env=env)
            _, status, u = os.wait4(proc.pid, 0)
            proc.returncode = os.waitstatus_to_exitcode(status)
            assert proc.returncode == 0
            ms = 1000 * (time.perf_counter() - start)
            # velt links to a fresh path, then renames over the old executable.
            (directory / "fresh.out").replace(directory / "done.out")
            if i == -2:
                binary = (directory / "done.out").read_bytes()
                fast = "--build-id=fast" in flags[k]
                assert binary == reference.setdefault(fast, binary), (name, k)
            if i >= 0:
                rows[k].append(ms)
                usage[k].append((1000*u.ru_utime, 1000*u.ru_stime, 1000*(u.ru_utime+u.ru_stime),
                                 u.ru_nvcsw, u.ru_nivcsw, u.ru_minflt))
            if 0 <= i < 3 and "ICOUNT" in os.environ:
                p = sp.run([os.environ["ICOUNT"], *args], cwd=directory, env=env,
                           capture_output=True, text=True, check=True)
                counts[k].append(int(re.search(r"icount (\d+)", p.stderr)[1]))
                (directory / "fresh.out").replace(directory / "done.out")
    print(name, len(sizes), sum(sizes), max(sizes), "out", exe.stat().st_size, "best/median",
          *[f"{k} {min(v):.2f}/{statistics.median(v):.2f}" for k, v in rows.items()], flush=True)
    for k, values in usage.items():
        print(name, k, "user/sys/sum ms voluntary/forced faults",
              *[round(statistics.median(v), 3) for v in zip(*values)], flush=True)
    if "ICOUNT" in os.environ:
        print(name, "instructions", {k: min(v) for k, v in counts.items()}, flush=True)


def verify(root, env, programs):
    """Check the actual linker command line in a fresh directory per build."""
    cpus = os.sched_getaffinity(0)
    cases = [
        ("small", "hello", [], True),
        ("read", "read_file", [], True),
        ("promises", "order", [], True),
        ("regexp", "regex", [], True),
        ("device", "gpu", [], None),
        ("large", "app10000", [], False),
        ("release", "hello", ["--release", "-g"], False),
        ("stripped", "hello", ["--release"], False),
    ]
    # Opt in on a host with more than four CPUs and no smaller cgroup quota.
    if len(cpus) > 4 and os.environ.get("CHECK_MANY") == "1":
        cases.append(("parallel", "hello", [], False))
    for name, program, flags, limited in cases:
        archive = Path(name + ".tar").resolve()
        try:
            if name != "parallel":
                os.sched_setaffinity(0, sorted(cpus)[:4])
            sp.run([root / "bin/velt", "build", *flags, programs[program], "-o", name + ".exe"],
                   env=dict(env, LLD_REPRODUCE=str(archive)), check=True)
        finally:
            os.sched_setaffinity(0, cpus)
        with tarfile.open(archive) as f:
            response = f.extractfile(name + "/response.txt").read().decode()
            size = sum(m.size for m in f if m.name.endswith(".o") and not m.name.endswith("/crt1.o"))
        # LLD can spell --threads=1 as two arguments in a reproducer.
        args = [s.replace("--threads ", "--threads=") for s in response.splitlines()
                if s.startswith("--threads")]
        print(name, size, args, flush=True)
        if limited is None:
            limited = size <= 3 * 1024 * 1024
        if name == "large":
            assert size > 3 * 1024 * 1024
        elif limited:
            assert size <= 3 * 1024 * 1024
        assert args == (["--threads=1"] if limited else [])
        assert ("--build-id=fast" in response) == (not flags)
        assert ("--build-id=sha1" in response) == bool(flags)


def main():
    work = Path(os.environ["WORK"]).resolve()
    root = Path(sys.argv[1]).resolve()
    ref = sys.argv[2] if len(sys.argv) > 2 else "HEAD"
    work.mkdir(parents=True, exist_ok=True)
    home = work / "home-new"
    env = dict(PATH="/usr/bin:/bin", HOME=str(home), VELT_HOME=str(home / "velt"),
               VELT_LINKER="bundled", TMPDIR=str(work))
    if "VELT_ZIG" in os.environ:
        env["VELT_ZIG"] = os.environ["VELT_ZIG"]
    if not (home / "warmed").exists():
        home.mkdir(exist_ok=True)
        sp.run([root / "bin/velt", "cache", "warm"], env=env, cwd=work, check=True)
        (home / "warmed").touch()
    programs = sources(work, ref)
    if "VERIFY" in os.environ:
        verify(root, env, programs)
        return
    print("cpus", len(os.sched_getaffinity(0)))
    for name in os.getenv("ONLY", ",".join(programs)).split(","):
        replay(root, env, name, programs[name])


if __name__ == "__main__":
    main()
