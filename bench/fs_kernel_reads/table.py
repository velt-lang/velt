"""Table of bench/fs_kernel_reads/rows.sh: per load (busy/idle), setting (free/lite), file and version, the median over runs of
each run's median and max time of READS sequential readFile calls, and the busy task's ticks."""
import glob, os, re, statistics, sys
rows = {}
for f in glob.glob(os.path.join(sys.argv[1], "*.out")):
    v, b, mode, kind, rep = os.path.basename(f)[:-4].split("-")
    t = open(f).read()
    m = re.search(r"RESULT median ([\d.]+) max ([\d.]+)", t)
    k = re.search(r"busy ticks (\d+)", t)
    rows.setdefault((b, mode, kind, v), []).append((float(m.group(1)) if m else None, float(m.group(2)) if m else None, int(k.group(1)) if k else None))
print("load | mode | file | version | runs | median ms (per run) | max ms (per run) | busy ticks")
for key in sorted(rows):
    r = rows[key]
    med = [x[0] for x in r if x[0] is not None]
    mx = [x[1] for x in r if x[1] is not None]
    ticks = [x[2] for x in r if x[2] is not None]
    print(f"{key[0]} | {key[1]} | {key[2]} | {key[3]} | {len(r)} | {statistics.median(med) if med else '-'} ({', '.join(str(x) for x in med)}) | {statistics.median(mx) if mx else '-'} ({', '.join(str(x) for x in mx)}) | {', '.join(str(x) for x in ticks)}")
