"""How well do training-time reads cluster in the guided ELF? Arguments: compiler profile."""
import re
import subprocess
import sys
from collections import Counter

binary, profile = sys.argv[1:]
reads = {}
lines = subprocess.check_output(['llvm-profdata', 'show', '--all-functions', '--counts', profile], text=True)
for line in lines.splitlines():
    if line.startswith('  ') and not line.startswith('   ') and line.endswith(':'):
        fn = line.strip()[:-1].split(';')[-1]
    if line.startswith('    Block counts: ['):
        reads[fn] = max((int(n) for n in re.findall(r'\d+', line)), default=0)

locations = {}
symbols = subprocess.check_output(['nm', '-nS', '--defined-only', binary], text=True)
for line in symbols.splitlines():
    p = line.split(maxsplit=3)
    if len(p) != 4 or p[2] not in ('T', 't'):
        continue
    addr, n = int(p[0], 16), int(p[1], 16)
    fn = p[3].split('.llvm.')[0]
    prev = locations.get(addr, (0, -1))
    locations[addr] = max(n, prev[0]), max(prev[1], reads.get(fn, -1))
print('peak block count in profile: functions, bytes, pages by region')
start = min(locations)
end = max(a + s for a, (s, _) in locations.items())
for low, high in [(-1, -1), (0, 0), (1, 999), (1000, 99999), (100000, 10**15), (1, 10**15)]:
    sel = [(a, n) for a, (n, h) in locations.items() if low <= h <= high]
    touched = {i for a, n in sel for i in range(a // 4096, (a + n - 1) // 4096 + 1)}
    bins = Counter(int((a - start) * 10 / (end - start)) for a, n in sel)
    print(low, high, len(sel), sum(n for a, n in sel), len(touched), [bins[i] for i in range(10)])
