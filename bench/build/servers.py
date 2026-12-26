#!/usr/bin/env python3
"""Debug builds of servers with two toolchains (#5249: at least as fast as v0.6.0): `velt check`,
`velt build` and `velt run`, cold and warm.

    servers.py --old PREFIX --old-ref REF --new PREFIX --new-ref REF --work DIR
               [--runs 7] [--count [--jobs N]] [PROGRAM ...]

PREFIX is a toolchain as it is installed (`bin/velt`): a release's archive, unpacked, or the
directory scripts/package.sh leaves in dist/. Each compiles the apps and packages of its own REF,
exported from this repository into DIR; the small servers of servers/ are the same for both.

Every command follows an edit of the main file (a comment at its end), so none finds its own
finished output. Cold is an empty VELT_HOME; warm is one where check, build and run ran before.
- Times (the default): both toolchains in turns, the order swapped each round, the best of
  --runs. A run is timed until its port takes a connection, then stopped. Needs a quiet machine.
- --count: instructions (callgrind) of check and build, one run each, N at once: of velt and the
  processes it starts, without compilers and linkers. Linux only; needs valgrind.

todo-api compiles SQLite before it is measured: set VELT_ZIG (scripts/fetch-zig.sh).
"""
import argparse
import concurrent.futures
import glob
import os
import re
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
OWN = "bench/build/servers"
SKIPPED = "*clang*,*/cc,*gcc*,*/ld,*ld.*,*lld*,*cargo*,*zig*"
# name: directory, file (None: the directory's package), port, the program's arguments and
# environment.
PROGRAMS = {
    "hello": ("examples", "http_hello.velt", 8080, [], {}),
    "tcp": (OWN, "tcp.velt", 8080, [], {}),
    "serve_http": (OWN, "serve_http.velt", 8080, [], {}),
    "websocket": (OWN, "websocket.velt", 8080, [], {}),
    "json_api": (OWN, "json_api.velt", 8080, [], {}),
    "actors": ("examples/apps/actors", None, 8080, ["serve", "--port", "8080"], {}),
    "chat": ("examples/apps/chat", None, 8080, ["serve", "--port", "8080"], {}),
    "hono-ssr": ("examples/apps/hono-ssr", None, 8080, [], {}),
    "redis-clone": ("examples/apps/redis-clone", None, 6380, [], {}),
    "shop-api": ("examples/apps/shop-api", None, 8080, [],
                 {"SHOP_PRODUCTS": "10", "SHOP_ORDERS": "10"}),
    "ssr-blog": ("examples/apps/ssr-blog", None, 8080, [], {}),
    "todo-api": ("examples/apps/todo-api", None, 8080, [], {}),
}


def export(ref, tree):
    """REF's examples and packages in `tree`, with the small servers of this checkout."""
    if not os.path.isdir(tree):
        os.makedirs(tree)
        tar = subprocess.run(["git", "-C", ROOT, "archive", ref, "examples", "packages"],
                             check=True, stdout=subprocess.PIPE).stdout
        subprocess.run(["tar", "-x", "-C", tree], input=tar, check=True)
    shutil.copytree(os.path.join(ROOT, OWN), os.path.join(tree, OWN), dirs_exist_ok=True)


def env_for(home, extra):
    env = {k: v for k, v in os.environ.items() if not k.startswith("VELT_") or k == "VELT_ZIG"}
    env.update(VELT_HOME=home, PORT="8080", **extra)
    return env


def command(velt, what, name, out):
    _, file, _, args, _ = PROGRAMS[name]
    cmd = [velt, what] + ([file] if file else [])
    if what == "build" and file:
        cmd += ["-o", out]
    return cmd + (["--", *args] if what == "run" and args else [])


def edit(cwd, name):
    path = os.path.join(cwd, PROGRAMS[name][1] or "src/main.velt")
    with open(path, "a") as f:
        f.write(f"// edit {time.time_ns()}\n")


def answers(port):
    try:
        socket.create_connection(("127.0.0.1", port), 0.2).close()
        return True
    except OSError:
        return False


def timed(velt, tree, name, what, home, work):
    """The seconds one command took."""
    directory, _, port, _, extra = PROGRAMS[name]
    cwd = os.path.join(tree, directory)
    edit(cwd, name)
    if what == "run" and answers(port):
        sys.exit(f"port {port} is taken")
    with open(os.path.join(work, "last.log"), "w+") as log:
        start = time.perf_counter()
        p = subprocess.Popen(command(velt, what, name, os.path.join(work, "out")), cwd=cwd,
                             env=env_for(home, extra), stdout=log, stderr=log,
                             stdin=subprocess.DEVNULL, start_new_session=True)
        ended = None
        while what == "run" and not answers(port):
            ended = p.poll()
            if ended is not None or time.perf_counter() - start > 120:
                break
            time.sleep(0.002)
        else:
            if what != "run":
                ended = p.wait()
        took = time.perf_counter() - start
        if what == "run" and ended is None:
            os.killpg(p.pid, signal.SIGKILL)
            p.wait()
            while answers(port):
                time.sleep(0.01)
        if ended if what != "run" else ended is not None:
            log.seek(0)
            sys.exit(f"{velt} {what} {name} failed:\n{log.read()[-2000:]}")
    return took


def times(refs, names, runs, work):
    best = {}
    for name in names:
        warm = {r: tempfile.mkdtemp(prefix="home.", dir=work) for r in refs}
        for r, (velt, tree) in refs.items():
            for what in ("check", "build", "run"):
                timed(velt, tree, name, what, warm[r], work)
        for i in range(runs):
            for what in ("check", "build", "run"):
                for setup in ("cold", "warm"):
                    for r in list(refs)[:: 1 if i % 2 else -1]:
                        home = warm[r]
                        if setup == "cold":
                            home = tempfile.mkdtemp(prefix="home.", dir=work)
                        took = timed(*refs[r], name, what, home, work) * 1000
                        key = (name, what, setup, r)
                        best[key] = min(took, best.get(key, took))
                        if setup == "cold":
                            shutil.rmtree(home)
        print(f"{name}: done", file=sys.stderr, flush=True)
    return best


def counted(velt, tree, name, what, setup, work):
    """The millions of instructions of one command, in a copy of the program's directory."""
    directory, file, _, _, extra = PROGRAMS[name]
    own = tempfile.mkdtemp(prefix="count.", dir=work)
    cwd = os.path.join(own, directory)
    shutil.copytree(os.path.join(tree, directory), cwd,
                    ignore=shutil.ignore_patterns("target", "node_modules", "apps"))
    os.symlink(os.path.join(tree, "packages"), os.path.join(own, "packages"))
    env = env_for(os.path.join(own, "home"), extra)
    cmd = command(velt, what, name, os.path.join(own, "out"))
    if setup == "warm":
        subprocess.run(cmd, cwd=cwd, env=env, check=True, capture_output=True)
        edit(cwd, name)
    p = subprocess.run(["valgrind", "--tool=callgrind", "--trace-children=yes",
                        f"--trace-children-skip={SKIPPED}",
                        f"--callgrind-out-file={own}/callgrind.%p", *cmd],
                       cwd=cwd, env=env, capture_output=True, text=True)
    if p.returncode:
        raise SystemExit(f"{velt} {what} {name} failed:\n{p.stderr[-2000:]}")
    total = 0
    for path in glob.glob(f"{own}/callgrind.*"):
        with open(path, errors="replace") as f:
            found = re.findall(r"^(?:summary|totals): (\d+)", f.read(), re.M)
        total += max(map(int, found), default=0)
    shutil.rmtree(own)
    return total / 1e6


def counts(refs, names, jobs, work):
    keys = [(n, w, s, r) for n in names for w in ("check", "build") for s in ("cold", "warm")
            for r in refs]
    with concurrent.futures.ThreadPoolExecutor(jobs) as pool:
        found = pool.map(lambda k: counted(*refs[k[3]], k[0], k[1], k[2], work), keys)
        return dict(zip(keys, found))


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    for side in ("old", "new"):
        ap.add_argument(f"--{side}", required=True)
        ap.add_argument(f"--{side}-ref", required=True)
    ap.add_argument("--work", required=True)
    ap.add_argument("--runs", type=int, default=7)
    ap.add_argument("--count", action="store_true")
    ap.add_argument("--jobs", type=int, default=1)
    ap.add_argument("programs", nargs="*")
    a = ap.parse_args()
    names = a.programs or list(PROGRAMS)
    work = os.path.abspath(a.work)
    refs = {}
    for side in ("old", "new"):
        ref, tree = getattr(a, f"{side}_ref"), os.path.join(work, f"tree-{side}")
        export(ref, tree)
        refs[side] = (os.path.join(os.path.abspath(getattr(a, side)), "bin", "velt"), tree)
    found = counts(refs, names, a.jobs, work) if a.count else times(refs, names, a.runs, work)
    print(f"| {'instructions, M' if a.count else 'ms'} | | {a.old_ref} | {a.new_ref} | |")
    print("|---|---|---:|---:|---:|")
    for name in names:
        for what in ("check", "build") if a.count else ("check", "build", "run"):
            for setup in ("cold", "warm"):
                old, new = (found[(name, what, setup, r)] for r in ("old", "new"))
                print(f"| {name} | {what}, {setup} | {old:,.0f} | {new:,.0f} | {new / old:.2f}x |")


if __name__ == "__main__":
    main()
