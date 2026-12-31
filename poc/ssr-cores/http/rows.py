#!/usr/bin/env python3
"""Requests a second and latency behind HTTP, server and load generator on separate cores.

rows.py <dir with the programs> <rounds> <ms> <connections> <server cores> <paths> <servers> <workers>
Lists are comma lists. The first <workers> of the server's cores are the server's (`0,1,2`); the
other cores of the machine are the generator's, or those of GENERATOR_CORES. A path `/small+/table:50` asks for /table once in
50 requests. Runs are interleaved: every round starts each server once at each worker count.
The server's busiest threads are kept on a core each, for every server alike (render/pin.velt).
Rows: requests/s best (median, lowest); p50, p99 and p99.9 in us (medians); the server's CPU time a request (user
and system, us); the generator's share of its cores.
"""
import json
import os
import signal
import socket
import statistics
import subprocess
import sys
import time

where, rounds, ms, conns = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4]
cores, paths, servers = sys.argv[5].split(","), sys.argv[6].split(","), sys.argv[7].split(",")
workers = [int(w) for w in sys.argv[8].split(",")]
here = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
others = os.environ["GENERATOR_CORES"].split(",") if "GENERATOR_CORES" in os.environ else [str(c) for c in range(os.cpu_count()) if str(c) not in cores] or cores
TICK = os.sysconf("SC_CLK_TCK")


def command(server, port, w):
    server = server.split("@")[0]
    kind, *rest = server.split("/")
    if kind == "node":
        return ["node", f"{here}/node/server.mjs", port, str(w)]
    if kind == "rust":
        return [f"{where}/ssr-cores", "serve", port, str(w)]
    if kind == "move":
        return [f"{where}/move", port, rest[0]]
    # `base:server/...` is the program `server` of <dir>/base.
    kind = kind.replace(":", "/")
    return [f"{where}/{kind}", port, *rest]


def setting(server):
    """`server/...@NAME=value` starts the server with that variable."""
    return dict(x.split("=") for x in server.split("@")[1:])


def cpu(pid):
    """User and system seconds of a process, its threads and its children."""
    todo, user, system = [pid], 0, 0
    while todo:
        p = todo.pop()
        f = open(f"/proc/{p}/stat").read().rsplit(")", 1)[1].split()
        user, system = user + int(f[11]), system + int(f[12])
        for t in os.listdir(f"/proc/{p}/task"):
            todo += [int(c) for c in open(f"/proc/{p}/task/{t}/children").read().split()]
    return user / TICK, system / TICK


def spread(pid, w):
    """Gives each of the w busiest threads (a Node process's, with a cluster) a core of its own."""
    todo, threads = [pid], []
    while todo:
        p = todo.pop()
        for t in os.listdir(f"/proc/{p}/task"):
            todo += [int(c) for c in open(f"/proc/{p}/task/{t}/children").read().split()]
            f = open(f"/proc/{p}/task/{t}/stat").read().rsplit(")", 1)[1].split()
            threads.append((int(f[11]) + int(f[12]), int(t)))
    for i, (_, t) in enumerate(sorted(threads, reverse=True)[:w]):
        os.sched_setaffinity(t, {int(cores[i])})


def wait(port, proc):
    for _ in range(200):
        try:
            socket.create_connection(("127.0.0.1", int(port)), 1).close()
            return
        except OSError:
            if proc.poll() is not None:
                sys.exit(f"{proc.args}: ended with {proc.returncode}")
            time.sleep(0.02)
    sys.exit(f"{proc.args}: not listening")


def body(port, path):
    return subprocess.run(["curl", "-sf", f"http://127.0.0.1:{port}{path}"], capture_output=True, check=True).stdout


pages = {}
for p in ["small", "table", "tree"]:
    pages[f"/{p}"] = subprocess.run(["node", f"{here}/node/pages.mjs", "print", p], capture_output=True, check=True).stdout[:-1]
pages["/heavy"] = pages["/table"]
pages["/plain"] = b"Hello, World!"
got = {}
for r in range(rounds):
    for w in workers if r % 2 == 0 else workers[::-1]:
        for s in servers:
            with socket.socket() as free:
                free.bind(("127.0.0.1", 0))
                port = str(free.getsockname()[1])
            proc = subprocess.Popen(
                ["taskset", "-c", ",".join(cores[:w]), *command(s, port, w)],
                env={**os.environ, "VELT_THREADS": str(w), **setting(s)}, stdout=subprocess.DEVNULL, start_new_session=True)
            try:
                wait(port, proc)
                time.sleep(0.15 * w if s.startswith("node") else 0.02)
                load = ["taskset", "-c", ",".join(others), f"{where}/load", port, str(len(others)), conns]
                subprocess.run([*load, "250", "/small"], capture_output=True, check=True)
                spread(proc.pid, w)
                for path in paths:
                    main, _, heavy = path.partition("+")
                    heavy, _, every = heavy.partition(":")
                    for p in [main, heavy] if heavy else [main]:
                        if body(port, p) != pages[p]:
                            sys.exit(f"{s} {p}: other bytes than Node's page")
                    asks = [*load, str(ms), main, *([heavy, every] if heavy else [])]
                    before, own = cpu(proc.pid), os.times()
                    out = subprocess.run(asks, capture_output=True, text=True)
                    after, own2 = cpu(proc.pid), os.times()
                    if out.returncode != 0:
                        sys.exit(f"{s} {path}: {out.stderr}")
                    f = [float(x) for x in out.stdout.split()]
                    asked = f[0] * ms / 1e3
                    f += [0] * (6 - len(f))
                    f += [1e6 * (after[k] - before[k]) / asked for k in range(2)]
                    f.append(100 * (own2[2] + own2[3] - own[2] - own[3]) / (ms / 1e3) / len(others))
                    got.setdefault((path, s, w), []).append(f)
            finally:
                os.killpg(proc.pid, signal.SIGKILL)
                proc.wait()
print(f"server on cores {cores}, generator on {others}, {conns} connections, {rounds} rounds of {ms} ms")
print("| path | server | workers | requests/s | p50 | p99 | p99.9 | heavy p50 | heavy p99 | user/req | sys/req | generator |")
print("|---|---|" + "---:|" * 10)
for path in paths:
    for s in servers:
        for w in workers:
            f = got[path, s, w]
            m = [statistics.median(x[k] for x in f) for k in range(9)]
            best = max(f)
            low = min(x[0] for x in f)
            print(f"| {path} | {s} | {w} | {best[0]:,.0f} ({m[0]:,.0f}, {low:,.0f}) | " + " | ".join(f"{x:,.0f}" for x in m[1:6])
                  + f" | {m[6]:.1f} | {m[7]:.1f} | {m[8]:.0f}% |")
