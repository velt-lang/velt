"""Linux. python3 groups.py <v0.6.0 compiler> <current compiler> [optional third compiler].
Use unstripped ELF executables of the same target, Rust toolchain, profile and feature set.
"""
from collections import Counter
import re
import subprocess
import sys


def name(s):
    """Keep the method and receiver (including <A as B>), stripping type parameters."""
    s = re.sub(r'\.llvm\.\d+|::h[0-9a-f]{16}$|#\d+', '', s.replace('->', '→'))
    outer = s.startswith('<')
    depth = 0
    kept = []
    for ch in s:
        if ch == '<':
            depth += 1
        elif ch == '>':
            depth -= 1
            if not depth:
                outer = False
        elif depth <= int(outer):
            kept.append(ch)
    return re.sub(r' as [\w:]+::([^:]+)$', r'::\1', ''.join(kept)).rstrip(':')


def bucket(s):
    if s.startswith('core::slice::sort::'):
        if 'codec::values::sorted_by_key' in s or 'codec::values::key_order' in s:
            return 'unit key stable' if '::stable::' in s else 'unit key other sort'
        return 'all other sorts'
    if s.startswith('core::ptr::drop_glue::'):
        return 'drop'
    if 'hashbrown::raw::RawTable' in s:
        return 'raw table'
    for k in ('velt_sema::units::codec', 'velt_vir::vir::codec', 'velt_syntax::codec'):
        if k in s:
            return k
    for k in ('velt_sema::units::', 'velt_sema::', 'velt_vir::', 'veltc::', 'velt_opt::'):
        if k in s:
            return k
    return 'rest'


def read(f):
    sections = {}
    for line in subprocess.check_output(['size', '-A', f], text=True).splitlines():
        p = line.split()
        if p and p[0] in ('.text', '.rodata', '.data.rel.ro', '.rela.dyn'):
            sections[p[0]] = int(p[1])
    print(f, sections)
    seen = set()
    rows = []
    skipped = 0
    for line in subprocess.check_output(['nm', '-nSC', '--defined-only', f], text=True).splitlines():
        p = line.split(maxsplit=3)
        if len(p) != 4 or p[2] not in ('t', 'T'):
            continue
        n = int(p[1], 16)
        if p[0] in seen:
            skipped += n
            continue
        seen.add(p[0])
        s = p[3]
        rows.append((s, name(s), n))
    print(len(rows), sum(n for s, k, n in rows), 'alias bytes excluded', skipped)
    return rows


def group(rows, by):
    count, size = Counter(), Counter()
    for s, path, n in rows:
        k = by(s, path)
        count[k] += 1
        size[k] += n
    return count, size


def report(sides, title, by, top=30):
    print(title)
    groups = [group(r, by) for r in sides]
    labels = sorted(set().union(*(s.keys() for c, s in groups)), key=lambda k: -groups[1][1][k])
    for k in labels[:top]:
        print(*('%d/%d' % (c[k], s[k]) for c, s in groups), k[:110])


sides = [read(f) for f in sys.argv[1:]]
report(sides, 'largest families (copies/bytes)', lambda s, k: k)
report(sides, 'disjoint buckets, first matching bucket wins', lambda s, k: bucket(s))
for rows in sides:
    copies, sizes = group(rows, lambda s, k: k)
    print('one / 2-9 / 10+', *[sum(n for k, n in sizes.items() if lo <= copies[k] < hi)
                                for lo, hi in [(1, 2), (2, 10), (10, 10**9)]])
    sorts = Counter()
    for s, _, n in rows:
        if s.startswith('core::slice::sort::'):
            m = re.search(r'(velt\w*::[\w:]+)', s)
            sorts[m[1] if m else 'other'] += n
    print('sort', sum(sorts.values()), sorts.most_common(4))
old = set(k for s, k, n in sides[0])
for rows in sides[1:]:
    print('absent names in old (includes moves and different inlining)',
          sum(n for s, k, n in rows if k not in old))
    print('key sort only', sum(n for s, k, n in rows if bucket(s).startswith('unit key ')))
    print('unit codec incl helpers', sum(n for s, k, n in rows if 'velt_sema::units::codec' in s))
