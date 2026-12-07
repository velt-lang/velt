"""std's import graph from the prelude (#2248): for each prelude module (std/prelude/index.velt's
and on_use.velt's), the files and lines that only it brings in, that is, the files that would not
load if that module were not loaded. It follows `import` and `export … from` specifiers in the
source text (`velt/…`, `./…`), not what the loader skips, so the numbers are an upper bound.

    python3 scripts/prelude_graph.py std
"""
import os
import re
import sys

STD = sys.argv[1]
IMP = re.compile(r'^\s*(?:import|export)\b[^;"]*?(?:from\s*)?"([^"]+)"', re.M)


def resolve(spec, here):
    if spec.startswith("velt/"):
        base = os.path.join(STD, spec[5:])
    elif spec.startswith("."):
        base = os.path.normpath(os.path.join(os.path.dirname(here), spec))
    else:
        return None
    for cand in (base + ".velt", os.path.join(base, "index.velt")):
        if os.path.isfile(cand):
            return cand
    return None


deps = {}


def load(f):
    if f in deps:
        return
    src = open(f, errors="replace").read()
    # Comments, roughly: lines starting with //.
    src = "\n".join(l for l in src.split("\n") if not l.lstrip().startswith("//"))
    ds = []
    for m in IMP.finditer(src):
        r = resolve(m.group(1), f)
        if r:
            ds.append(r)
    deps[f] = ds
    for d in ds:
        load(d)


def closure(roots, skip=frozenset()):
    seen = set()
    stack = [r for r in roots if r not in skip]
    while stack:
        f = stack.pop()
        if f in seen or f in skip:
            continue
        seen.add(f)
        stack.extend(deps.get(f, []))
    return seen


def lines(fs):
    return sum(sum(1 for _ in open(f, errors="replace")) for f in fs)


lists = [os.path.join(STD, "prelude", n) for n in ("index.velt", "on_use.velt")]
lists = [l for l in lists if os.path.isfile(l)]
for l in lists:
    load(l)
mods = [m for l in lists for m in deps[l]]
everything = closure(lists)
print(f"prelude closure: {len(everything)} files, {lines(everything)} lines; {len(mods)} prelude modules")
rows = []
for m in mods:
    without = closure(lists, skip={m})
    only = everything - without
    rows.append((lines(only), len(only), os.path.relpath(m, STD)))
rows.sort(reverse=True)
for ln, n, m in rows:
    print(f"{ln:6d} lines {n:4d} files  {m}")
