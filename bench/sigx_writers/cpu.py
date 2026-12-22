"""cpu.py [rounds]: CPU milliseconds per render of the rows' driver (main.ts), Velt (sigx's walk and
writers) and Node 22 (walk), interleaved; each value is (CPU of B renders - CPU of A renders) / (B - A),
so start-up and Node's warm-up are left out. Median and range over the rounds."""
import os, resource, statistics, subprocess, sys
S = os.path.expanduser('~/velt-build/s704'); R = S + '/rows'; OUT = R + '/cpu-out'
NODE = os.path.expanduser('~/velt-build/s611/node22/node-v22.24.0-linux-x64/bin/node')
os.makedirs(OUT, exist_ok=True)
VELT = [R + '/main']; NODEC = [NODE, R + '/main.mjs']
# (label, command, variant, renders A, renders B)
RUNS = {'large-table-1k': [('node walk', NODEC, 'walk', 100, 300), ('velt walk', VELT, 'walk', 2, 12), ('velt writers', VELT, 'writers', 10, 110)],
        'deep-tree': [('node walk', NODEC, 'walk', 3, 8), ('velt walk', VELT, 'walk', 1, 3), ('velt writers', VELT, 'writers', 2, 12)]}
def cpu(cmd):
    a = resource.getrusage(resource.RUSAGE_CHILDREN)
    subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL, timeout=300)
    b = resource.getrusage(resource.RUSAGE_CHILDREN)
    return (b.ru_utime + b.ru_stime) - (a.ru_utime + a.ru_stime)
rounds = int(sys.argv[1]) if len(sys.argv) > 1 else 3
res = {}
for _ in range(rounds):
    for sc, runs in RUNS.items():
        for cfg in ('0', '1'):
            for label, cmd, var, a, b in runs:
                t = [cpu(cmd + [OUT, sc, str(n), var, cfg]) for n in (a, b)]
                res.setdefault((sc, cfg, label), []).append(1000 * (t[1] - t[0]) / (b - a))
for (sc, cfg, label), v in res.items():
    print(f'{sc} config={cfg} {label}: {statistics.median(v):.2f} ms ({min(v):.2f}-{max(v):.2f})')
print('load', os.getloadavg())
