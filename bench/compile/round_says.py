#!/usr/bin/env python3
"""roundsays.py: reads the sayings of each round (VELT_START_SAYS=/dev/stderr through a pipe) and tells per round how many
bodies say what they said in the round before."""
import sys, re, collections
def keyed(cur):
    t, out = collections.Counter(), {}
    for p in cur: t[p[0]] += 1; out[(p[0], t[p[0]])] = p[1:]
    return out
cur, prev, n, after = [], None, 0, False
def close():
    global prev, cur, n
    n += 1; b = keyed(cur); cur = []
    if prev is None: print(f'round {n}: {len(b)} bodies', flush=True)
    else:
        both = [k for k in b if k in prev]; same = sum(b[k] == prev[k] for k in both); head = sum(b[k][0] != prev[k][0] for k in both)
        tail = sum(b[k][1:] != prev[k][1:] for k in both); items = sum(map(len, b.values()))
        ch = sum(sum((collections.Counter(b[k]) - collections.Counter(prev[k])).values()) for k in both)
        print(f'round {n}: {len(b)} bodies; the same as in round {n-1}: {same} ({100*same/len(b):.1f} %); not the same {len(both)-same} (signature or errors {head}, inside {tail}), new or gone {len(b)-len(both)}/{len(prev)-len(both)}; {ch} of {items} things said are new', flush=True)
    prev = b
for l in sys.stdin:
    l = l.rstrip('\n')
    if l.startswith('= '): after = True; continue
    p = l.split(' ')
    if '::' in p[0] and len(p) > 1 and re.fullmatch(r'[0-9a-f]+', p[1]):
        if after: close(); after = False
        cur.append(p)
if cur: close()
