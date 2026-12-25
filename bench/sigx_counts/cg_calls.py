"""usage: python3 -I cg_calls.py <callgrind.out>

Prints the calls into mimalloc's allocation entry points, its reallocations and its frees
(`alloc realloc free`) in a callgrind output file: the program needs its symbols (keepsyms.sh)."""
import re, sys
ALLOC = {"mi_malloc", "mi_zalloc", "mi_malloc_aligned", "mi_heap_zalloc_aligned", "mi_calloc"}
REALLOC = {"mi_realloc", "mi_rezalloc", "mi_realloc_aligned"}
FREE = {"mi_free"}
names = {}
cur = None
tot = {"alloc": 0, "realloc": 0, "free": 0}
for line in open(sys.argv[1], encoding="utf-8", errors="replace"):
    m = re.match(r"cfn=\((\d+)\)(?: (.*))?", line)
    if m:
        if m.group(2):
            names[m.group(1)] = m.group(2).strip()
        cur = names.get(m.group(1))
        continue
    m = re.match(r"fn=\((\d+)\)(?: (.*))?", line)
    if m and m.group(2):
        names[m.group(1)] = m.group(2).strip()
    if line.startswith("calls=") and cur:
        n = int(line.split()[0][6:])
        if cur in ALLOC: tot["alloc"] += n
        elif cur in REALLOC: tot["realloc"] += n
        elif cur in FREE: tot["free"] += n
print(tot["alloc"], tot["realloc"], tot["free"])
