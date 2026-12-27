"""Linux cold check and debug build of chat-server and hello, in rotating order.

python3 bench/compile/generator_host.py OUT ROUNDS NAME TOOLCHAIN TREE [NAME TOOLCHAIN TREE ...]
Each toolchain is installed (bin/velt, lib, std). TREE contains the matching
bench/chat/velt. Name the released 0.6.0 package '0.6.0'. Set VELT_ZIG as
in bench/pinned_zig.sh. ROUNDS=0 measures compiler instructions instead,
excluding the CLI, linker and generator subprocesses (use toolchains with
bin/veltc). KINDS=check or KINDS=build selects one. For wall runs set
ICOUNT to a counter executable to wrap bin/velt and include its children.
Keep OUT for the logs, including the counter's output.
"""
import json
import os
import re
import shutil
import signal
import statistics
import subprocess
import sys
import time
from pathlib import Path


def run(cmd, cwd, env, log):
    with log.open("wb") as stream:
        start = time.perf_counter()
        child = subprocess.Popen(cmd, cwd=cwd, env=env, stdout=stream,
                                 stderr=subprocess.STDOUT, start_new_session=True)
        with (out / "pids").open("a") as ids:
            print(child.pid, log.name, file=ids)
        signal.alarm(900)
        try:
            _, status, usage = os.wait4(child.pid, 0)
            child.returncode = os.waitstatus_to_exitcode(status)
        except TimeoutError:
            if child.pid > 1:
                os.killpg(child.pid, signal.SIGKILL)
            child.wait()
            raise
        finally:
            signal.alarm(0)
        wall = (time.perf_counter() - start) * 1000
    text = log.read_text()
    if child.returncode or "pinned zig's clang can't be used" in text:
        raise RuntimeError(f"{log}: {text[-1200:]}")
    def stage(name):
        return sum(map(float, re.findall(rf"^velt: {name}\s+([\d.]+) ms", text, re.M)))

    return wall, 1000 * (usage.ru_utime + usage.ru_stime), stage("generate"), stage("link")


def expired(*_):
    raise TimeoutError()


def fresh_server(tree, dest):
    # A local dependency keeps its native object under its own target directory.
    # A fresh HOME alone would rebuild only the fetched dependencies each time.
    app = tree / "bench/chat/velt"
    local = dest / "bench/chat/velt"
    skip = shutil.ignore_patterns("target", ".git")
    shutil.copytree(app, local, ignore=skip)
    for package in json.loads((app / "velt.lock.json").read_text())["packages"]:
        src = package["source"]
        if src.startswith("path+"):
            directory = (app / src[5:]).resolve()
            shutil.copytree(directory, dest / directory.relative_to(tree), ignore=skip)
    return local / "server.velt"


def sample(name, kind, src, cores, i):
    tool, tree = sides[name]
    chat = src == "server"
    f = tree / "bench/chat/velt/server.velt" if chat else out / "hello.velt"
    d = out / f"{src}-{kind}-{cores}-{i}-{name}"
    d.mkdir()
    home = d / "home"
    if chat:
        shutil.copytree(out / name, home, symlinks=True)
        if kind == "build":
            f = fresh_server(tree, d / "tree")
    else:
        home.mkdir()
    env = dict(base, HOME=str(home), VELT_BUILD_STAMP="off")
    if name == "0.6.0":
        env["VELT_BUILD_CACHE"] = "off"
    cmd = ["taskset", "-c", "0-3" if cores == 4 else "0"]
    if rounds:
        if os.getenv("ICOUNT"):
            cmd.append(os.environ["ICOUNT"])
        cmd.append(tool / "bin/velt")
    else:
        cmd.extend(["valgrind", "--tool=cachegrind", "--cache-sim=no",
                    f"--cachegrind-out-file={d}/instructions", tool / "bin/veltc"])
        env["VELT_CLI"] = str(tool / "bin/velt")
    cmd.extend([kind, f, "-v"])
    if kind == "build":
        cmd.extend(["-o", d / "program"])
    times = run(cmd, f.parent, env, d / "log")
    if not rounds:
        count = (d / "instructions").read_text().split("summary: ")[-1].split()[0]
        print(src, kind, name, "Ir", count, flush=True)
    return times


signal.signal(signal.SIGALRM, expired)
out = Path(sys.argv[1]).resolve()
rounds = int(sys.argv[2])
args = iter(sys.argv[3:])
sides = {name: (Path(tool).resolve(), Path(tree).resolve())
         for name, tool, tree in zip(args, args, args, strict=True)}
out.mkdir()
(out / "tmp").mkdir()
(out / "hello.velt").write_text('console.log("hello");\n')
base = dict(PATH=os.environ["PATH"], VELT_ZIG=os.environ["VELT_ZIG"],
            VELT_NATIVE_FROM_SOURCE="1", TMPDIR=str(out / "tmp"))
for name, (tool, tree) in sides.items():
    (out / name).mkdir()
    run([tool / "bin/velt", "install"], tree / "bench/chat/velt",
        dict(base, HOME=str(out / name), VELT_BUILD_CACHE="off"), out / f"{name}.log")

names = list(sides)
for src in ("server", "hello"):
    for kind in os.getenv("KINDS", "check,build").split(","):
        if kind not in ("check", "build"):
            raise ValueError(kind)
        for cores in ([4, 1] if rounds else [1]):
            results = {name: [] for name in names}
            for i in range(rounds or 1):
                j = i % len(names)
                for name in names[j:] + names[:j]:
                    results[name].append(sample(name, kind, src, cores, i))
            if rounds:
                for name, rows in results.items():
                    wall, cpu, gen, link = zip(*rows)
                    print(src, kind, cores, name, "best/median wall, CPU, generate, link (ms)",
                          *(round(n) for n in (min(wall), statistics.median(wall),
                                               statistics.median(cpu), statistics.median(gen),
                                               statistics.median(link))),
                          flush=True)
