#!/usr/bin/env python3
"""An HTTP and a WebSocket server built by an installed release and by a tree (Linux):

    bench/server_vs_release.py PREFIX REF HEAD_TREE HEAD_VELT WORK [--runs N] [--only SUBSTRING ...]

The arguments are bench/all_vs_release.py's. Each side builds the head tree's server sources
(http/serve_cost, http/techempower, http/memory, websocket/velt) against its own std and
packages/http-server, with the pinned zig's clang. Loopback, one worker (VELT_THREADS=1).

- instructions per request: cachegrind of the server at N and at 4 N requests on one keep-alive
  connection, the difference divided by 3 N, so start and exit drop out. For a WebSocket, per
  message received; a broadcast, per message delivered. Median of 3.
- processor time per request: the server's threads' run time (/proc schedstat, user and kernel) for
  20 N requests, best of --runs, the two servers alternating.
- memory: resident KB when idle, after the requests, and per connection held open.

Writes WORK/servers.md. Needs valgrind and python3. Only stops what it starts.
"""

import argparse
import contextlib
import glob
import os
import re
import resource
import shutil
import signal
import socket
import statistics
import struct
import subprocess
import time

import all_vs_release as avr
import run_vs_ref as rvr

N = 1000
# server, what the client does, its argument, the row's name
HTTP = [("serve_cost", "get", p, f"http {p[1:] or 'plain'}")
        for p in ("/", "/signal", "/wait", "/signalwait", "/stream", "/generator")]
HTTP += [("serve_cost", "post", "/text", "http post, a 5-byte body")]
HTTP += [("techempower", "get", p, f"techempower {p}") for p in ("/plaintext", "/json", "/fortunes")]
WS = [("ws", "echo", 32, "websocket echo, 32 bytes"),
      ("ws", "echo", 4096, "websocket echo, 4 KiB"),
      ("ws", "bcast", 50, "websocket broadcast to 50, per delivery")]


class Conn:
    """A blocking client connection with a read buffer."""

    def __init__(self, port):
        self.s = socket.create_connection(("127.0.0.1", port), timeout=120)
        self.s.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        self.buf = b""

    def more(self):
        data = self.s.recv(65536)
        if not data:
            raise SystemExit("the server closed the connection")
        self.buf += data

    def until(self, mark):
        while mark not in self.buf:
            self.more()
        head, self.buf = self.buf.split(mark, 1)
        return head

    def take(self, n):
        while len(self.buf) < n:
            self.more()
        out, self.buf = self.buf[:n], self.buf[n:]
        return out

    def request(self, data):
        self.s.sendall(data)
        head = self.until(b"\r\n\r\n").lower()
        if b" 200" not in head[:14]:
            raise SystemExit(f"not a 200: {head[:80]}")
        if b"transfer-encoding: chunked" in head:
            while int(self.until(b"\r\n"), 16):
                self.until(b"\r\n")
            self.until(b"\r\n")
        else:
            self.take(int(re.search(rb"content-length: (\d+)", head).group(1)))

    def upgrade(self, path):
        self.s.sendall(f"GET {path} HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\n"
                       "Connection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n"
                       "Sec-WebSocket-Version: 13\r\n\r\n".encode())
        head = self.until(b"\r\n\r\n")
        if b" 101" not in head[:14]:
            raise SystemExit(f"no upgrade: {head[:80]}")

    def frame(self):
        """The next text frame's payload."""
        while True:
            a, b = self.take(2)
            n = b & 127
            if n == 126:
                n = struct.unpack(">H", self.take(2))[0]
            data = self.take(n)
            if a & 15 == 1:
                return data


def text_frame(payload):
    """A masked text frame, as a client has to send it."""
    n = len(payload)
    size = bytes([128 | n]) if n < 126 else bytes([254]) + struct.pack(">H", n)
    mask = b"\x11\x22\x33\x44"
    return b"\x81" + size + mask + bytes(c ^ mask[i & 3] for i, c in enumerate(payload))


def drive(port, kind, arg, n):
    """`n` requests, messages or deliveries on the server at `port`."""
    if kind in ("get", "post"):
        body = b"" if kind == "get" else b"Content-Length: 5\r\n"
        data = f"{kind.upper()} {arg} HTTP/1.1\r\nHost: 127.0.0.1\r\nAccept: */*\r\n".encode()
        data += body + b"\r\n" + (b"hello" if kind == "post" else b"")
        c = Conn(port)
        for _ in range(n):
            c.request(data)
        return
    conns = [Conn(port) for _ in range(1 if kind == "echo" else arg)]
    for c in conns:
        c.upgrade("/" + kind)
    if kind == "echo":
        data = text_frame(b"x" * arg)
        for _ in range(n):
            conns[0].s.sendall(data)
            conns[0].frame()
        return
    time.sleep(0.3)
    data = text_frame(b"x" * 32)
    for _ in range(n // arg):
        conns[0].s.sendall(data)
        for c in conns:
            c.frame()


def start(exe, wrap=(), err=subprocess.DEVNULL):
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
    p = subprocess.Popen(list(wrap) + [exe, str(port)], env=dict(os.environ, VELT_THREADS="1"),
                         stdout=subprocess.DEVNULL, stderr=err, start_new_session=True)
    for _ in range(1200):
        if p.poll() is not None:
            raise SystemExit(f"{exe} ended with {p.returncode}")
        try:
            socket.create_connection(("127.0.0.1", port), timeout=1).close()
            return p, port
        except OSError:
            time.sleep(0.05)
    os.killpg(p.pid, signal.SIGKILL)
    raise SystemExit(f"{exe} did not listen")


@contextlib.contextmanager
def serving(exe, wrap=(), err=subprocess.DEVNULL):
    """A server and its port, stopped at the end, also when the client's side fails."""
    p, port = start(exe, wrap, err)
    try:
        yield p, port
    finally:
        stop(p)


def stop(p):
    os.killpg(p.pid, signal.SIGTERM)
    try:
        p.wait(60)
    except subprocess.TimeoutExpired:
        os.killpg(p.pid, signal.SIGKILL)
        p.wait()


def instructions(exe, kind, arg, n, log):
    with open(log, "wb") as err:
        with serving(exe, ("valgrind", "--vgdb=no", "--tool=cachegrind", "--cache-sim=no",
                           f"--cachegrind-out-file={log}.cg"), err) as (_, port):
            drive(port, kind, arg, n)
    return int(re.search(r"I\s+refs:\s+([\d,]+)", open(log).read()).group(1).replace(",", ""))


def ran_ns(pid):
    total = 0
    for path in glob.glob(f"/proc/{pid}/task/*/schedstat"):
        total += int(open(path).read().split()[0])
    return total


def rss_kb(pid):
    return int(re.search(r"VmRSS:\s+(\d+)", open(f"/proc/{pid}/status").read()).group(1))


def cpu_us(exe, kind, arg, n):
    """(processor µs per request, resident KB idle, resident KB after them)."""
    with serving(exe) as (p, port):
        drive(port, kind, arg, 200)
        idle, a = rss_kb(p.pid), ran_ns(p.pid)
        drive(port, kind, arg, n)
        b, after = ran_ns(p.pid), rss_kb(p.pid)
    return (b - a) / n / 1000, idle, after


def held_kb(exe, ws, n):
    """Resident KB for each of `n` connections held open and quiet."""
    get = b"GET /plaintext HTTP/1.1\r\nHost: x\r\n\r\n"
    with serving(exe) as (p, port):
        Conn(port).request(get)
        before, conns = rss_kb(p.pid), []
        for _ in range(n):
            c = Conn(port)
            if ws:
                c.upgrade("/echo")
                c.s.sendall(text_frame(b"hello"))
                c.frame()
            else:
                c.request(get)
            conns.append(c)
        time.sleep(5)
        after = rss_kb(p.pid)
    return (after - before) / n


def build(side, name, folder, head, work):
    """The head tree's program in `folder`, laid out beside the side's own http-server package."""
    top = os.path.join(work, "servers", side["name"])
    at = os.path.join(top, folder)
    if os.path.exists(at):
        shutil.rmtree(at)
    os.makedirs(at)
    for f in ("package.velt", "server.velt"):
        shutil.copy(os.path.join(head, folder, f), at)
    pkg = os.path.join(top, "packages/http-server")
    if not os.path.exists(pkg):
        shutil.copytree(os.path.join(side["tree"], "packages/http-server"), pkg,
                        ignore=shutil.ignore_patterns("target"))
    exe = os.path.join(work, "exe", f"server_{name}.{side['name']}")
    err = avr.build(side, os.path.join(at, "server.velt"), exe)
    if err:
        raise SystemExit(f"{folder}, {side['name']}: {err}")
    return exe


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    for a in ("prefix", "ref", "head_tree", "head_velt", "work"):
        ap.add_argument(a)
    ap.add_argument("--runs", type=int, default=7)
    ap.add_argument("--only", nargs="*", default=[])
    args = ap.parse_args()
    most = resource.getrlimit(resource.RLIMIT_NOFILE)[1]
    want = 20000 if most == resource.RLIM_INFINITY else min(20000, most)
    resource.setrlimit(resource.RLIMIT_NOFILE, (want, most))
    work = os.path.abspath(args.work)
    os.makedirs(os.path.join(work, "exe"), exist_ok=True)
    sides, title = avr.setup(args, work)
    folders = {"serve_cost": "bench/http/serve_cost", "techempower": "bench/http/techempower",
               "memory": "bench/http/memory", "ws": "bench/websocket/velt"}
    exe = {(k, s): build(side, k, f, sides["head"]["tree"], work)
           for k, f in folders.items() for s, side in sides.items()}
    log = os.path.join(work, "server.log")

    def ch(a, b):
        return f"{100 * (b - a) / a:+.1f}%"
    out = [title.replace("all_vs", "server_vs"), "",
           "| row | release instr | tree instr | | release µs | tree µs | | release KB after | "
           "tree KB after | |", "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|"]
    for server, kind, arg, name in HTTP + WS:
        if args.only and not any(o in name for o in args.only):
            continue
        instr, cpu, mem = {}, {s: [] for s in sides}, {s: [] for s in sides}
        for s in sides:
            e = exe[server, s]
            instr[s] = statistics.median(
                (instructions(e, kind, arg, 4 * N, log) - instructions(e, kind, arg, N, log))
                / (3 * N) for _ in range(3))
        for i in range(args.runs):
            for s in (("base", "head") if i % 2 == 0 else ("head", "base")):
                us, _, after = cpu_us(exe[server, s], kind, arg, 20 * N)
                cpu[s].append(us)
                mem[s].append(after)
        c = {s: min(v) for s, v in cpu.items()}
        m = {s: statistics.median(v) for s, v in mem.items()}
        out.append(f"| {name} | {instr['base']:,.0f} | {instr['head']:,.0f} | "
                   f"{ch(instr['base'], instr['head'])} | {c['base']:.2f} | {c['head']:.2f} | "
                   f"{ch(c['base'], c['head'])} | {m['base']:,.0f} | {m['head']:,.0f} | "
                   f"{ch(m['base'], m['head'])} |")
        rvr.log(out[-1])
    out += ["", "| held open and quiet | release KB each | tree KB each | |", "|---|---:|---:|---:|"]
    for ws, name in ((False, "http"), (True, "websocket")):
        if args.only and not any(o in name for o in args.only):
            continue
        k = {s: statistics.median(held_kb(exe["ws" if ws else "memory", s], ws, 2000)
                                  for _ in range(3)) for s in sides}
        out.append(f"| {name}, 2,000 connections | {k['base']:.1f} | {k['head']:.1f} | "
                   f"{ch(k['base'], k['head'])} |")
        rvr.log(out[-1])
    text = "\n".join(out) + "\n"
    with open(os.path.join(work, "servers.md"), "w") as f:
        f.write(text)
    print(text)


if __name__ == "__main__":
    main()
