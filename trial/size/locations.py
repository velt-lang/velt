"""Approximate Rust panic location data in linked Linux x64 PIEs. Arguments as in groups.py."""
import re
import subprocess
import sys
from pathlib import Path


def locations(exe):
    binary = Path(exe).read_bytes()
    spans = {}
    for line in subprocess.check_output(['readelf', '-SW', exe], text=True).splitlines():
        m = re.match(r'\s*\[\s*\d+\]\s+(\.rodata|\.data.rel.ro)\s+\S+\s+([0-9a-f]+)\s+([0-9a-f]+)\s+([0-9a-f]+)', line)
        if m:
            start, off, length = (int(x, 16) for x in m.groups()[1:])
            spans[m[1]] = (start, start + length, off - start)
    r, rend, ro = spans['.rodata']
    d, dend, data = spans['.data.rel.ro']
    files = set()
    locations = set()
    total = set()
    for line in subprocess.check_output(['readelf', '-rW', exe], text=True).splitlines():
        p = line.split()
        if len(p) < 4 or p[2] != 'R_X86_64_RELATIVE':
            continue
        a, t = int(p[0], 16), int(p[3], 16)
        total.add(a)
        if not (d <= a <= dend - 24 and r <= t < rend):
            continue
        at = a + data
        length = int.from_bytes(binary[at + 8:at + 16], 'little')
        if not (0 < length < 4096 and t + length <= rend):
            continue
        path = binary[t + ro:t + ro + length]
        if not path.endswith(b'.rs'):
            continue
        line = int.from_bytes(binary[at + 16:at + 20], 'little')
        col = int.from_bytes(binary[at + 20:at + 24], 'little')
        if 0 < line < 10000000 and 0 < col < 65536:
            files.add(path)
            locations.add(a)
    print(exe, 'relative', len(total), 'pages', len({a // 4096 for a in total}),
          'source locations', len(locations), 'record bytes', len(locations)*24,
          'distinct file name bytes', sum(map(len, files)))

for exe in sys.argv[1:]:
    locations(exe)
