"""Count relative relocations and identify the hook table by its first three name fields."""
import re
import subprocess
import sys
from pathlib import Path

def inspect(name):
    exe = Path(name)
    binary = exe.read_bytes()
    rels = {}
    sections = []
    for line in subprocess.check_output(['readelf', '-SW', name], text=True).splitlines():
        m = re.match(r'\s*\[\s*\d+\]\s+\.(?:rodata|data.rel.ro)\s+\S+\s+([0-9a-f]+)\s+([0-9a-f]+)\s+([0-9a-f]+)', line)
        if m:
            start, off, length = (int(x, 16) for x in m.groups())
            sections.append((start, start + length, off))
    def data(addr, n):
        for start, end, off in sections:
            if start <= addr and addr + n <= end:
                return binary[off + addr - start:off + addr - start + n]
        return b''
    for line in subprocess.check_output(['readelf', '-rW', name], text=True).splitlines():
        p = line.split()
        if len(p) >= 4 and p[2] == 'R_X86_64_RELATIVE':
            rels[int(p[0], 16)] = int(p[3], 16)
    def field(a):
        if a not in rels:
            return b''
        length = int.from_bytes(data(a + 8, 8), 'little')
        return data(rels[a], length) if 0 < length < 256 else b''
    bases = [a for a in rels if field(a) == b'array_filled'
             and field(a + 16) == b'lang_hooks_array' and field(a + 32) == b'arrayFilled']
    assert bases, 'check Hook layout or first row'
    print(name, 'relative', len(rels), 'pages', len({a // 4096 for a in rels}),
          'bytes', len(binary), 'hook tables', len(bases))
    stride = next(n for n in range(64, 512, 8) if field(bases[0] + n) == b'array_one')
    print('stride', stride)
    def rows(base):
        return [(field(a), field(a + 16), field(a + 32)) for a in range(base, base + stride * 2000, stride)]
    reference = []
    for row in rows(bases[0]):
        if not all(row):
            break
        reference.append(row)
    print('rows', len(reference))
    for base in bases:
        assert reference == rows(base)[:len(reference)]
for name in sys.argv[1:]:
    inspect(name)
