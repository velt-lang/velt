#!/usr/bin/env python3
"""Clock and resident size of built programs, interleaved: clock.py <rounds> <exe>... (several sides of one
program). Prints best and median milliseconds and the largest resident size. Give a copy of the first
executable as well: what the copy differs by is the noise."""
import os, resource, statistics, sys, time
rounds, exes = int(sys.argv[1]), sys.argv[2:]
ms, rss = {e: [] for e in exes}, {}
env = dict(os.environ, VELT_THREADS="1")
null = os.open(os.devnull, os.O_RDWR)
for r in range(rounds):
    for e in (exes if r % 2 else exes[::-1]):
        t = time.perf_counter()
        pid = os.posix_spawn(e, [e], env, file_actions=[(os.POSIX_SPAWN_DUP2, null, 1)])
        _, st, ru = os.wait4(pid, 0)
        ms[e].append((time.perf_counter() - t) * 1000)
        rss[e] = max(rss.get(e, 0), ru.ru_maxrss)
        if st: sys.exit(f"{e}: status {st}")
for e in exes:
    print(f"{min(ms[e]):8.1f} {statistics.median(ms[e]):8.1f} ms {rss[e] / 1024:8.1f} MB  {e}")
