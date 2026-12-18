"""#5066 item 2: strace -ff -ttt -T files of one run (strace5066.sh) as calls a second by kind of thread.
A thread's kind is its name (names-before/after.txt) less trailing digits. Calls are split as in #5066's
0.6.0 table: futex by operation and result, epoll_wait by its timeout (0: a look; -1: until something comes;
else with a time) and whether something came, read/write by what the descriptor is (fds.txt: socket,
eventfd, pipe). The time inside the calls (-T) is summed: for calls that don't block it is their cost,
for waits the wait.  strace5066sum.py <out dir>
"""
import glob
import os
import re
import sys
from collections import defaultdict

out = sys.argv[1]
names = {}
for f in ("names-before.txt", "names-after.txt"):
    p = os.path.join(out, f)
    if os.path.exists(p):
        for line in open(p):
            tid, name = line.split()
            names.setdefault(tid, name)
fds = {}
for line in open(os.path.join(out, "fds.txt")):
    p = line.split()
    if len(p) == 2:
        fds[p[0]] = "socket" if p[1].startswith("socket:") else "eventfd" if "eventfd" in p[1] else "pipe" if p[1].startswith("pipe:") else "other"

CALL = re.compile(r"^(\d+\.\d+) (\w+)\((.*)\) += (-?\d+|\?)(?: \w+ \([^)]*\))? <([\d.]+)>$")


def kind_of(call, args, ret, line):
    a = [x.strip() for x in args.split(",")]
    if call == "futex":
        op = a[1] if len(a) > 1 else "?"
        if "WAIT" in op:
            return "futex wait, woken" if ret == "0" else "futex wait, ran out" if "ETIMEDOUT" in line else "futex wait, other"
        if "WAKE" in op:
            return "futex wake, woke someone" if ret not in ("0", "-1") else "futex wake, nobody"
        return "futex, other"
    if call in ("epoll_wait", "epoll_pwait", "epoll_pwait2"):
        # the events' list has commas of its own: count the timeout from the end
        timeout = a[-1] if call == "epoll_wait" else a[-3] if call == "epoll_pwait" else "?"
        got = ret not in ("0", "-1")
        if timeout == "0":
            return f"epoll, a look, {'something' if got else 'nothing'}"
        if timeout == "-1":
            return "epoll, until something comes"
        return f"epoll, with a time, {'something came' if got else 'ran out'}"
    if call in ("read", "write"):
        return f"{call} {fds.get(a[0], 'other')}"
    return call


def thread_kind(tid):
    return re.sub(r"[-_ ]?\d+$", "", names.get(tid, "ended"))


rates = defaultdict(lambda: defaultdict(lambda: [0, 0.0]))
t_min, t_max = None, None
odd = 0
for f in glob.glob(os.path.join(out, "tr.*")):
    tid = f.rsplit(".", 1)[1]
    tk = thread_kind(tid)
    for line in open(f):
        line = line.rstrip()
        if "<unfinished ...>" in line or "resumed>" in line or line.startswith("+++") or line.startswith("---"):
            odd += 1
            continue
        m = CALL.match(line)
        if not m:
            odd += 1
            continue
        t, call, args, ret, inside = m.groups()
        t = float(t)
        t_min = t if t_min is None else min(t_min, t)
        t_max = t if t_max is None else max(t_max, t)
        r = rates[tk][kind_of(call, args, ret, line)]
        r[0] += 1
        r[1] += float(inside)
secs = (t_max - t_min) if t_min is not None else 0
print(f"{out}: {secs:.1f} s traced; lines not counted (interrupted calls, signals): {odd}")
threads_by_kind = defaultdict(int)
for tid in names:
    threads_by_kind[thread_kind(tid)] += 1
for tk in sorted(rates):
    total = sum(c for c, _ in rates[tk].values())
    print(f"  {tk} ({threads_by_kind.get(tk, 0)} threads): {total / secs:.0f} calls a second")
    for k, (c, inside) in sorted(rates[tk].items(), key=lambda kv: -kv[1][0]):
        print(f"    {k:34} {c / secs:8.1f}/s  {inside / c * 1e6:9.1f} µs each")
