"""Linux, two matched installs base/ and test/, test recognizes TRIAL_MIN_SITES.
Run in fresh directory. ICOUNT counts user instructions including descendants.
Use absolute paths to VELT_ZIG, VELT_REPO, SIGX_KIT from bench/sigx_page/check.sh
and SERVICE pointing to the generated 99,000-line case. E.g. run with 04 for
base and the four-site rule. ONLY accepts comma-separated names.
"""
import csv
import os
from pathlib import Path
import re
import statistics
import subprocess as sp
import sys

root = Path.cwd()
repo = Path(os.environ["VELT_REPO"])
quiet = Path.home() / "velt-build/QUIET"
icount = os.environ["ICOUNT"]
programs = {
    'url': (repo, 'bench/stdport/url_parse_wide.velt', 4),
    'race': (repo, 'bench/async/race_select.velt', 4),
    'page': (Path(os.environ["SIGX_KIT"]), 'check/page.tsx', None),
    'service': (Path(os.environ["SERVICE"]), 'main.velt', None),
    'url_auto': (repo, 'bench/stdport/url_parse_wide.velt', None),
    'race_auto': (repo, 'bench/async/race_select.velt', None),
}
rows = []
out_file = root / 'prices.csv'


def price(name, limit, turn):
    if quiet.exists():
        raise SystemExit('quiet')
    cwd, src, units = programs[name]
    variant = 'base' if limit == 0 else 'test'
    home = root / (variant + '-home')
    tmp = home / 'tmp'
    tmp.mkdir(parents=True, exist_ok=True)
    tag = f'{name}-{limit}-{turn}'
    out = root / tag
    env = dict(PATH='/usr/bin:/bin', LANG='C.UTF-8', HOME=str(home), TMPDIR=str(tmp),
               VELT_HOME=str(home / 'velt'), VELT_ZIG=os.environ['VELT_ZIG'],
               VELT_BUILD_CACHE='off', VELT_LINKER='bundled', TRIAL_MIN_SITES=str(limit))
    if units:
        env['VELT_CODEGEN_UNITS'] = str(units)
    log = root / (tag+'.log')
    with log.open('wb') as stream:
        cmd = ['timeout', '-k', '12', '3600', icount, root/variant/'bin/velt', 'build',
               '--release', '-v', src, '-o', out]
        proc = sp.Popen(cmd, cwd=cwd, env=env, stdout=stream, stderr=sp.STDOUT)
        _, status, usage = os.wait4(proc.pid, 0)
        proc.returncode = os.waitstatus_to_exitcode(status)
    text = log.read_text(errors='replace')
    (root / (tag+'.peak')).write_text(str(usage.ru_maxrss))
    warnings = [s for s in text.splitlines() if 'warning' in s]
    allowed = ('component-types.ts:289:47: warning:', 'render-core.ts:647:9: warning:',
               'render-core.ts:648:9: warning:')
    if name == 'page':
        warnings = [s for s in warnings if not any(w in s for w in allowed)]
    if proc.returncode or warnings or 'compiled by zig' not in text:
        raise RuntimeError((tag, text[-500:]))
    ir = int(re.search(r'^icount (\d+) instructions$', text, re.M)[1])
    objects = [out.with_suffix('.o'), *root.glob(tag+'.cgu*.o')]
    assert all(p.exists() for p in objects)
    if not name.endswith('_auto'):
        assert len(objects) >= 2, 'expected a split'
    size = int(sp.check_output(['size', out], text=True).splitlines()[1].split()[0])
    row = dict(name=name, limit=limit, turn=turn, ir=ir, peakKiB=usage.ru_maxrss,
               objects=len(objects), file=out.stat().st_size, text=size)
    print(row, flush=True)
    rows.append(row)
    with out_file.open('a') as f:
        writer = csv.DictWriter(f, fieldnames=row)
        if f.tell() == 0:
            writer.writeheader()
        writer.writerow(row)


def report():
    with out_file.open() as f:
        data = list(csv.DictReader(f))
    for name in programs:
        fields = ['ir', 'peakKiB', 'text', 'file']
        base = None
        for limit in [0, 4, 3, 2]:
            group = [r for r in data if r['name'] == name and int(r['limit']) == limit]
            if not group:
                continue
            med = [statistics.median(int(r[f]) for r in group) for f in fields]
            base = base or med
            print(name, limit, len(group), med, [round(100*(x/y-1),3) for x,y in zip(med,base)])


if __name__ == '__main__':
    if len(sys.argv) > 1:
        for i, sequence in enumerate(sys.argv[1:], int(os.environ.get("FIRST", "0"))):
            for name in programs:
                if os.environ.get('ONLY') and name not in os.environ['ONLY'].split(','):
                    continue
                for limit in sequence:
                    price(name, int(limit), i)
    report()
