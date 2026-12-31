#!/usr/bin/env python3
"""Where a request's time goes: samples of `perf script` by part, in % and us a request.

parts.py <perf data> <us of CPU a request>     (perf record -e cpu-clock -g on a server built with -g)
"""
import subprocess
import sys

perf, data, cost = "/usr/lib/linux-tools/6.8.0-163-generic/perf", sys.argv[1], float(sys.argv[2])
SYSTEM = [("sendto", "kernel: write"), ("recvfrom", "kernel: read"), ("epoll", "kernel: wait for input"), ("writev", "kernel: write")]
USER = [
    ("render: escape", ["html", "utf8Length"]),
    ("render", ["pages", "N7integer", "strAppend", "strbuf", "plainN", "N5plain"]),
    ("parse the request", ["head__parser", "P6parser", "byte__class", "P4head", "http1P7request"]),
    ("heap", ["mi_", "heapAlloc", "heap_", "rawFree"]),
    ("write the head", ["write__head", "http1P3out", "http1P8response", "date__value", "checkField", "head__parts"]),
    ("Request, Response, Headers objects", ["fetchP", "standard", "received", "url"]),
    ("server: connection and handler", ["P4httpP6server", "V4main"]),
    ("scheduler", ["sched", "task", "catchPanic", "park", "reactor"]),
    ("socket calls (std, libc)", ["P3net", "send", "recv", "epoll", "syscall"]),
    ("clock", ["clock"]),
    ("copying bytes (libc)", ["memmove", "memcpy", "memset"]),
]
count, total = {}, 0
text = subprocess.run([perf, "script", "-i", data, "-F", "ip,sym,dso"], capture_output=True, text=True).stdout
for sample in text.split("\n\n"):
    frames = [l.split(None, 1)[1] for l in sample.splitlines() if len(l.split(None, 1)) > 1]
    if not frames:
        continue
    total += 1
    top, chain = frames[0], " ".join(frames)
    if "kernel" in top:
        part = next((p for k, p in SYSTEM if f"_sys_{k}" in chain), "kernel: other")
        if part == "kernel: write" and "sock_def_readable" in chain:
            part = "kernel: write, waking the client (loopback)"
    else:
        part = next((p for p, keys in USER if any(k in top for k in keys)), "program: other")
    count[part] = count.get(part, 0) + 1
print("| part | share | us/request |\n|---|---:|---:|")
for part, n in sorted(count.items(), key=lambda x: -x[1]):
    print(f"| {part} | {100 * n / total:.1f}% | {cost * n / total:.2f} |")
print(f"{total} samples")
