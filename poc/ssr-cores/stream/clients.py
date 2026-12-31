#!/usr/bin/env python3
"""Streaming: is the head of the page out before its late data, and what does a waiting request cost?

clients.py "<server command>" <workers> <waiting requests>...
Bytes: the whole streamed body is checked. Memory: the server's resident set (VmRSS, and its peak
VmHWM) with that many requests waiting for 4 s, against the same connections idle after one request.
"""
import os
import resource
import signal
import socket
import subprocess
import sys
import time

server, workers, counts = sys.argv[1], sys.argv[2], [int(x) for x in sys.argv[3:]]
soft, hard = resource.getrlimit(resource.RLIMIT_NOFILE)
resource.setrlimit(resource.RLIMIT_NOFILE, (hard, hard))
here = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
page = subprocess.run(["node", f"{here}/node/pages.mjs", "print", "small"], capture_output=True, check=True).stdout[:-1]
HEAD = b"<!DOCTYPE html><html><head><title>Late</title></head><body><p>Loading</p>"
WHOLE = HEAD + page + b"</body></html>"


def rss(pid, key="VmRSS"):
    return next(int(l.split()[1]) for l in open(f"/proc/{pid}/status") if l.startswith(key))


def ask(s, path):
    s.sendall(f"GET {path} HTTP/1.1\r\nHost: a\r\n\r\n".encode())


def chunks(raw):
    out, at = b"", 0
    while True:
        end = raw.index(b"\r\n", at)
        n = int(raw[at:end], 16)
        if n == 0:
            return out
        out += raw[end + 2 : end + 2 + n]
        at = end + 2 + n + 2


def rest(s, raw):
    while not raw.endswith(b"0\r\n\r\n"):
        raw += s.recv(65536)
    return raw


def start():
    with socket.socket() as free:
        free.bind(("127.0.0.1", 0))
        port = free.getsockname()[1]
    p = subprocess.Popen([*server.split(), str(port)], env={**os.environ, "VELT_THREADS": workers},
                         stdout=subprocess.PIPE, start_new_session=True)
    p.stdout.readline()
    return p, port


p, port = start()
s = socket.create_connection(("127.0.0.1", port))
s.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
firsts, ends = [], []
for _ in range(20):
    t = time.perf_counter()
    ask(s, "/late/50")
    raw = s.recv(65536)
    while HEAD not in raw:
        raw += s.recv(65536)
    firsts.append(time.perf_counter() - t)
    raw = rest(s, raw)
    ends.append(time.perf_counter() - t)
    if chunks(raw.split(b"\r\n\r\n", 1)[1]) != WHOLE:
        sys.exit("other bytes than expected")
print(f"late data after 50 ms: head at {1e3 * sorted(firsts)[10]:.2f} ms, end at {1e3 * sorted(ends)[10]:.2f} ms (medians of 20)")
os.killpg(p.pid, signal.SIGKILL)
p.wait()

for n in counts:
    p, port = start()
    idle0 = rss(p.pid)
    socks = [socket.create_connection(("127.0.0.1", port)) for _ in range(n)]
    for s in socks:
        ask(s, "/late/0")
    for s in socks:
        rest(s, b"")
    idle = rss(p.pid)
    for s in socks:
        ask(s, "/late/2500")
    raws = [s.recv(65536) for s in socks]
    probe = socket.create_connection(("127.0.0.1", port))
    ask(probe, "/open")
    waiting = int(probe.recv(4096).split(b"\r\n\r\n")[1])
    now = rss(p.pid)
    for s, raw in zip(socks, raws):
        if chunks(rest(s, raw).split(b"\r\n\r\n", 1)[1]) != WHOLE:
            sys.exit("other bytes than expected")
    print(f"{n} connections, {waiting} waiting: at start {idle0} KB; connected and idle {idle} KB "
          f"({(idle - idle0) / n:.1f} KB each); all waiting {now} KB ({(now - idle0) / n:.1f} KB each); peak {rss(p.pid, 'VmHWM')} KB")
    os.killpg(p.pid, signal.SIGKILL)
    p.wait()
