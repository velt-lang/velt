"""Linux, same directory as trace.sh. python3 pages.py hello.cg readFile.cg
Count 4 KiB instruction pages of the compiler, ignoring shared libraries and
Callgrind's inclusive costs for edges. Simulate one link layout with shared
functions first, then each command's own functions, retaining original order
within a group and 16-byte alignment. No measurements of time or data pages.
"""
import bisect
import subprocess
import sys
from pathlib import Path

image = Path('trace/bin/veltc').resolve()
sizes = {}
for line in subprocess.check_output(['nm', '-nS', '--defined-only', image], text=True).splitlines():
    p = line.split(maxsplit=3)
    if len(p) == 4 and p[2] in ('T', 't') and int(p[1], 16):
        addr = int(p[0], 16)
        sizes[addr] = max(sizes.get(addr, 0), int(p[1], 16))
starts = sorted(sizes)


def collect(path):
    ours = False
    matched, other = {}, set()
    with open(path) as f:
        for line in f:
            if line.startswith('ob='):
                ours = line.rstrip() == 'ob=' + str(image)
            elif line.startswith('calls='):
                next(f)
            elif ours and line.startswith('0x'):
                ip, count = line.split()
                if int(count) <= 0:
                    continue
                pc = int(ip, 16)
                i = bisect.bisect_right(starts, pc) - 1
                addr = starts[i]
                if i < 0 or pc >= addr + sizes[addr]:
                    other.add(pc // 4096)
                else:
                    matched.setdefault(addr, set()).add(pc - addr)
    assert matched
    return matched, other


samples = [collect(path) for path in sys.argv[1:]]
layout = {}
end = 0
for addr in sorted(set.union(*(set(m) for m, _ in samples)),
                   key=lambda a: (tuple(a not in m for m, _ in samples), a)):
    layout[addr] = end
    end = (end + sizes[addr] + 15) // 16 * 16


def report(label, row):
    matched, other = row
    here = {(a + off) // 4096 for a, ips in matched.items() for off in ips}
    packed = {(layout[a] + off) // 4096 for a, ips in matched.items() for off in ips}
    n = sum(sizes[a] for a in matched)
    print(label, 'symbols', len(matched), 'bytes', n, 'pages if contiguous', (n+4095)//4096,
          'pages by PC', len(here), 'incl unnamed', len(here | other),
          'reordered PCs, named only', len(packed), 'change %', round(100*(len(packed)/len(here)-1), 2))


merged = {}
unknown = set()
for label, row in zip(sys.argv[1:], samples):
    report(label, row)
    for a, ips in row[0].items():
        merged.setdefault(a, set()).update(ips)
    unknown.update(row[1])
report('union', (merged, unknown))
