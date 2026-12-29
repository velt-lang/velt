"""Count code bytes by changed caller and disappearing call relocations on x86-64 ELF."""
from collections import Counter, defaultdict
import re
import subprocess as sp
from pathlib import Path
import sys


def inspect(tag):
    files = sorted(Path.cwd().glob(tag+'.cgu*.o')) + [Path(tag+'.o')]
    sizes = Counter()
    refs = Counter()
    owners = {}
    for i, f in enumerate(files):
        for line in sp.check_output(['nm', '-S', '-P', '--defined-only', f], text=True).splitlines():
            part = line.rsplit(' ', 3)
            if len(part) == 4 and part[1] in ('t', 'T'):
                name = part[0]
                sizes[name] += int(part[-1], 16)
                owners[name] = i
        caller = ''
        for line in sp.check_output(['objdump', '-r', f], text=True).splitlines():
            if line.startswith('RELOCATION RECORDS'):
                caller = re.match(r'^RELOCATION RECORDS FOR \[\.text\.(?:(?:unlikely|hot|startup)\.)?(.+)\]:', line)
                caller = caller[1] if caller else ''
            elif caller and 'R_X86_64_PLT32' in line:
                callee = line.split()[2].split('-0x')[0].removeprefix('.text.')
                refs[caller,callee] += 1
    print(tag, len(files), len(sizes), sum(sizes.values()), sum(refs.values()))
    return sizes, refs, owners


def group(f):
    return re.split(r'_\d+|_T\d+', f, maxsplit=1)[0][:85]


def main(before, after):
    a, old, own = inspect(before)
    b, new, own2 = inspect(after)
    grow = Counter()
    losses = Counter()
    lost_by = defaultdict(Counter)
    pairs = defaultdict(set)
    gone = defaultdict(set)
    for (f,g), n in (old-new).items():
        if f in a and f in b and g in own and own[f] != own[g]:
            losses[group(g)] += n
            lost_by[f][g] = n
            pairs[group(g)].add((own[f],g))
            gone[group(g)].add(g)
    costs = Counter()
    for f in set(a)|set(b):
        grow[group(f)] += b[f]-a[f]
        if len(lost_by[f]) == 1:
            costs[group(next(iter(lost_by[f])))] += b[f]-a[f]
    print('top caller groups',grow.most_common(10))
    print('lost calls, callee names, (receiving unit,callee) pairs, growth of callers losing only that edge')
    out = defaultdict(Counter)
    for (f,g),n in old.items():
        out[f][group(g)] += n
    for g,n in losses.most_common(20):
        x = sorted(gone[g])[0]
        print(g, n,len(gone[g]),len(pairs[g]),costs[g],x[:65],out[x].most_common(3))
    print("single lost targets by cost",costs.most_common(10))
    for f in sorted(a, key=lambda x:b[x]-a[x], reverse=True)[:8]:
        print(a[f], b[f], f[:66], [(g[:48],n) for g,n in lost_by[f].most_common(3)])
    print('overall growth',sum(b.values())-sum(a.values()), 'counted',sum(costs.values()))
    print('new edges',Counter(group(g) for f,g in new-old).most_common(6))


main(*sys.argv[1:])
