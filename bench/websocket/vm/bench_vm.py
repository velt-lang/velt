#!/usr/bin/env python3
"""WebSocket benchmark on a many-core Linux machine: server and load generator pinned to separate
cores (taskset), CPU time / context switches / memory read from /proc.

  bench_vm.py [options] [suite ...]
      suites: scale echo4k pipe bcast fixed conns (default: all)
      --servers a,b    servers to run (default: each suite's own list); see server()
      --threads 1,2,4  worker counts for the multi-threaded servers (default 1,2,4,8); `d` runs
                       velt without VELT_THREADS (the executor's default count) on all SERVER_CPUS
      --repeat N       run every row N times, the servers interleaved (default 1)
      --secs S         seconds per run (default 8, env SECS)

Velt's servers take their worker count from VELT_THREADS and rust-raw from TOKIO_WORKER_THREADS;
Bun and Node run single-threaded on one core.

Layout (defaults: the Azure D48as_v5 of README.md): SERVER_CPUS lists the vCPUs the server may
use, in order, one per physical core (default 0,2,..,14: the SMT siblings stay idle); a server
with N threads runs on the first N. CLIENT_CPUS (default 16-47) and CLIENT_THREADS (default 16)
place the load generator. On a smaller machine give it the cores the server does not use, e.g.
on 6 cores + SMT with the server on cores 0-3: SERVER_CPUS=0,1,2,3 CLIENT_CPUS=4,5,10,11
CLIENT_THREADS=4.

Paths: BENCH (this benchmark's directory; default: the parent of this script's directory),
WORK (velt-server and velt-raw-server; default $BENCH/.work), LOAD, RUST (the ws-load and
ws-bench-rust binaries; default under $BENCH/*/target/release), BUN (default ~/.bun/bin/bun),
NODE (default node), OUT (results file, appended; default ~/results.jsonl).
One JSON line per run goes to OUT and stdout.
"""

import argparse, json, os, subprocess, sys, time

HOME = os.path.expanduser("~")
B = os.environ.get("BENCH", os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
W = os.environ.get("WORK", f"{B}/.work")
LOAD = os.environ.get("LOAD", f"{B}/load/target/release/ws-load")
RUST = os.environ.get("RUST", f"{B}/rust/target/release/ws-bench-rust")
BUN = os.environ.get("BUN", f"{HOME}/.bun/bin/bun")
NODE = os.environ.get("NODE", "node")
SERVER_CPUS = os.environ.get("SERVER_CPUS", ",".join(str(2 * i) for i in range(8))).split(",")
CLIENT_CPUS = os.environ.get("CLIENT_CPUS", "16-47")
CLIENT_THREADS = os.environ.get("CLIENT_THREADS", "16")
ECHO_CONNS = int(os.environ.get("ECHO_CONNS", "1000"))
SECS = float(os.environ.get("SECS", "8"))
OUT = None


def server_cpus(n):
    if n > len(SERVER_CPUS):
        raise SystemExit(f"{n} server cores asked for, SERVER_CPUS has {len(SERVER_CPUS)}")
    return ",".join(SERVER_CPUS[:n])


def velt_env(t):
    return {} if t == "d" else {"VELT_THREADS": str(t)}


# name -> (command, env); `t` is the worker-thread count where it applies.
def server(name, t):
    if name == "velt":
        return [f"{W}/velt-server"], velt_env(t)
    if name == "velt-raw":
        return [f"{W}/velt-raw-server"], velt_env(t)
    if name == "rust-raw":
        return [RUST], {"MODE": "raw", "READ_BUF": "8192", "TOKIO_WORKER_THREADS": str(t)}
    if name == "rust-shard":
        return [RUST], {"MODE": "shard", "READ_BUF": "8192", "SHARDS": str(t)}
    if name == "bun":
        return [BUN, f"{B}/bun/server.ts"], {}
    if name == "node":
        return [NODE, f"{B}/node/server.mjs"], {}
    raise SystemExit(f"unknown server {name}")


def proc_cpu(pid):
    """(cpu seconds, context switches, rss MB, peak rss MB) of pid and all its threads."""
    with open(f"/proc/{pid}/stat") as f:
        parts = f.read().rsplit(")", 1)[1].split()
    tick = os.sysconf("SC_CLK_TCK")
    cpu = (int(parts[11]) + int(parts[12])) / tick
    cs = 0
    for tid in os.listdir(f"/proc/{pid}/task"):
        try:
            for line in open(f"/proc/{pid}/task/{tid}/status"):
                if "ctxt_switches" in line:
                    cs += int(line.split()[1])
        except FileNotFoundError:
            pass
    rss = hwm = 0
    for line in open(f"/proc/{pid}/status"):
        if line.startswith("VmRSS:"):
            rss = int(line.split()[1]) / 1024
        if line.startswith("VmHWM:"):
            hwm = int(line.split()[1]) / 1024
    return cpu, cs, rss, hwm


def threads_of(pid):
    try:
        return len(os.listdir(f"/proc/{pid}/task"))
    except FileNotFoundError:
        return 0


PORT = [5000]


def run(suite, name, t, cores, load_args, extra_env=None, rep=0):
    PORT[0] += 1
    port = PORT[0]
    cmd, env = server(name, t)
    p = subprocess.Popen(["taskset", "-c", server_cpus(cores)] + cmd + [str(port)],
                         env={**os.environ, **env}, stdout=subprocess.DEVNULL,
                         stderr=subprocess.PIPE)
    for _ in range(100):
        r = subprocess.run(["bash", "-c", f"exec 3<>/dev/tcp/127.0.0.1/{port}"],
                           capture_output=True)
        if r.returncode == 0:
            break
        time.sleep(0.05)
    time.sleep(0.3)
    cpu0, cs0, idle_rss, _ = proc_cpu(p.pid)
    os_threads = threads_of(p.pid)
    lenv = {**os.environ, "THREADS": CLIENT_THREADS, **(extra_env or {})}
    mode = load_args[0]
    path = "/bcast" if mode == "bcast" else "/echo"
    lcmd = ["taskset", "-c", CLIENT_CPUS, LOAD, mode, f"ws://127.0.0.1:{port}{path}"] + [str(a) for a in load_args[1:]]
    t0 = time.time()
    lp = subprocess.Popen(lcmd, env=lenv, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
    res, rrss = None, None
    for line in lp.stdout:
        if line.startswith("READY"):
            time.sleep(1.5)
            rrss = proc_cpu(p.pid)[2]
        elif line.startswith("{"):
            res = json.loads(line)
    lp.wait()
    wall = time.time() - t0
    alive = p.poll() is None
    cpu1, cs1, _, hwm = proc_cpu(p.pid) if alive else (cpu0, cs0, 0, 0)
    p.terminate()
    try:
        err = p.communicate(timeout=10)[1].decode(errors="replace")[-200:]
    except subprocess.TimeoutExpired:
        p.kill()
        err = "killed"
    row = {"suite": suite, "server": name, "threads": t, "cores": cores, "rep": rep,
           "cpu_s": round(cpu1 - cpu0, 2), "wall_s": round(wall, 2), "os_threads": os_threads,
           "ctx_switches": cs1 - cs0, "idle_rss_mb": round(idle_rss, 1),
           "peak_rss_mb": round(hwm, 1), "crashed": not alive, **(res or {"error": "no result"})}
    if rrss is not None:
        row["ready_rss_mb"] = round(rrss, 1)
        if res and res.get("opened"):
            row["kb_per_conn"] = round((rrss - idle_rss) * 1024 / res["opened"], 2)
    msgs = (res or {}).get("msgs") or 0
    if not msgs and (res or {}).get("deliveries_per_s"):
        msgs = res["deliveries_per_s"] * SECS  # bcast: CPU per delivery
    if msgs and row["cpu_s"] > 0:
        row["us_per_msg"] = round(row["cpu_s"] * 1e6 / msgs, 3)
        row["cs_per_msg"] = round(row["ctx_switches"] / msgs, 4)
    if err.strip() and err != "killed":
        row["stderr"] = err.strip()
    line = json.dumps(row)
    print(line, flush=True)
    OUT.write(line + "\n")
    OUT.flush()
    time.sleep(0.5)


SCALED = ["velt-raw", "velt", "rust-raw"]
SINGLE = ["bun", "node"]
OPTS = argparse.Namespace(servers=None, threads=["1", "2", "4", "8"], repeat=1)


def pick(default):
    return [s for s in default if OPTS.servers is None or s in OPTS.servers]


def threads_for(s):
    # `d` (no VELT_THREADS) applies to the Velt servers only.
    for t in OPTS.threads:
        if t == "d":
            if s.startswith("velt"):
                yield t
        else:
            yield int(t)


def cores_for(t):
    return int(t) if t != "d" else len(SERVER_CPUS)


def matrix(suite, scaled, single, load_args, extra_env=None):
    """Every server and thread count once per repeat, the servers interleaved within a repeat."""
    for rep in range(OPTS.repeat):
        for t in OPTS.threads:
            for s in pick(scaled):
                if t in [str(x) for x in threads_for(s)]:
                    tt = t if t == "d" else int(t)
                    run(suite, s, tt, cores_for(tt), load_args, extra_env, rep)
        for s in pick(single):
            run(suite, s, 1, 1, load_args, extra_env, rep)


def suite_scale():
    # One message in flight per connection: scheduler cost per message.
    matrix("scale", SCALED, SINGLE, ["echo", ECHO_CONNS, SECS])


def suite_echo4k():
    # One 4 KiB message in flight per connection, 100 connections.
    matrix("echo4k", SCALED, SINGLE, ["echo", 100, SECS, 4096])


def suite_pipe():
    # 64 messages in flight per connection: the server is the limit.
    matrix("pipe", SCALED, SINGLE, ["echo", 400, SECS], {"INFLIGHT": "64"})


def suite_bcast():
    matrix("bcast", ["velt-raw", "velt"], SINGLE + ["rust-raw"], ["bcast", 1000, 8, SECS])


def suite_fixed():
    # The same offered load for everyone: server CPU per message.
    for rate in [100000, 400000]:
        matrix(f"fixed-{rate}", ["velt-raw", "velt", "rust-raw"], SINGLE, ["rate", 1000, rate, SECS])


def suite_conns():
    n = int(os.environ.get("CONNS", "20000"))
    t = 4 if len(SERVER_CPUS) >= 4 else len(SERVER_CPUS)
    for rep in range(OPTS.repeat):
        for s, st in [("velt", t), ("velt-raw", t), ("rust-raw", t), ("bun", 1), ("node", 1)]:
            if OPTS.servers is None or s in OPTS.servers:
                run("conns", s, st, st, ["conns", n, 3], rep=rep)


SUITES = {"scale": suite_scale, "echo4k": suite_echo4k, "pipe": suite_pipe, "bcast": suite_bcast,
          "fixed": suite_fixed, "conns": suite_conns}

if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("suites", nargs="*", default=[])
    ap.add_argument("--servers", type=lambda s: s.split(","))
    ap.add_argument("--threads", type=lambda s: s.split(","), default=OPTS.threads)
    ap.add_argument("--repeat", type=int, default=1)
    ap.add_argument("--secs", type=float)
    OPTS = ap.parse_args()
    if OPTS.secs:
        SECS = OPTS.secs
    for name in OPTS.suites:
        if name not in SUITES:
            raise SystemExit(f"unknown suite {name}; suites: {' '.join(SUITES)}")
    OUT = open(os.environ.get("OUT", f"{HOME}/results.jsonl"), "a")
    for name in OPTS.suites or list(SUITES):
        SUITES[name]()
