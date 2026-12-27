#!/usr/bin/env python3
# tree.py <callgrind out> <min M> <depth> <function part>...: direct callees with inclusive instructions, recursively
import re, sys, collections
F, MIN, DEP, W = sys.argv[1], float(sys.argv[2]) * 1e6, int(sys.argv[3]), sys.argv[4:]
names, self_, edges, inc = {}, collections.Counter(), collections.defaultdict(collections.Counter), {}
def nm(s):
    m = re.match(r"\((\d+)\)(?: (.*))?", s)
    if m[2]: names[m[1]] = m[2]
    return m[1]
cur = callee = None; pend = False
for l in open(F, errors="replace"):
    l = l.rstrip("\n")
    if l.startswith("fn="): cur = nm(l[3:])
    elif l.startswith("cfn="): callee = nm(l[4:])
    elif l.startswith("calls="): pend = True
    elif l and (l[0].isdigit() or l[0] in "+-*"):
        c = int(l.split()[1]) if len(l.split()) > 1 else 0
        if pend: edges[cur][callee] += c; pend = False
        else: self_[cur] += c
def short(n):
    n = names.get(n, n); n = re.sub(r"'\d+$", "", n); n = re.sub(r"<[^<>]*(<[^<>]*(<[^<>]*>[^<>]*)*>[^<>]*)*>", "<>", n) if len(n) > 90 else n
    return n[:110]
tot = lambda n: self_[n] + sum(c for k, c in edges[n].items() if k != n)
def show(n, c, d, seen):
    print("  " * d + f"{c/1e6:6.1f}  {short(n)}  (itself {self_[n]/1e6:.1f})")
    if d >= DEP or n in seen: return
    for k, v in edges[n].most_common():
        if v >= MIN and k != n: show(k, v, d + 1, seen | {n})
for w in W:
    c = [n for n in names if names[n].endswith(w) or names[n] == w]
    n = max(c, key=tot) if c else None
    print("==", w); n and show(n, tot(n), 0, frozenset())
