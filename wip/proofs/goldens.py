"""Builds goldens for Android and runs them in a bionic root (chroot), comparing stdout and exit code.
With --adb <adb> the programs run on a device or an emulator, <root> is then a local directory for builds.
usage: goldens.py <velt> <tree> <triple> <root> [--adb adb] [--release] [--nth i/n] [--jobs n] [filter,filter]"""
import sys, os, subprocess, re, shutil, time
from concurrent.futures import ThreadPoolExecutor
a = sys.argv[1:]; release = '--release' in a
def opt(n, d):
    if n in a: i = a.index(n); v = a[i+1]; del a[i:i+2]; return v
    return d
nth = opt('--nth', '1/1'); jobs = int(opt('--jobs', '4')); dirs = opt('--dirs', 'std,lang').split(','); adb = opt('--adb', '')
a = [x for x in a if x not in ('--release', '--app')]
velt, tree, triple, root = a[:4]; flt = a[4].split(',') if len(a) > 4 else ['']
i, n = map(int, nth.split('/'))
emu = ['/q'] if triple.startswith('aarch64') else ['/sc'] if '--app' in sys.argv else []
files = []
for d in dirs:
    p = f'{tree}/tests/golden/{d}'
    files += [f'{p}/{f}' for f in sorted(os.listdir(p)) if f.endswith('.velt') and not f.startswith('_') and os.path.exists(f'{p}/{f[:-5]}.out')]
files = [f for f in files if any(x in f for x in flt)][i-1::n]
env = dict(os.environ, VELT_STD=f'{tree}/std')
def run(d, var):
    name = os.path.basename(d)
    if adb:
        there = f'/data/local/tmp/{name}'
        subprocess.run([adb, 'push', d, '/data/local/tmp/'], capture_output=True, check=True)
        sets = ' '.join(f"{k}='{v}'" for k, v in var.items())
        r = subprocess.run([adb, 'shell', f'cd {there} && {sets} timeout 40 ./p'], capture_output=True, stdin=subprocess.DEVNULL)
        subprocess.run([adb, 'shell', f'rm -r {there}'], capture_output=True)
        return r
    return subprocess.run(['/usr/bin/timeout', '-k', '1', '40', '/usr/sbin/chroot', root] + emu + [f'/g/{name}/p'], capture_output=True,
                          env=dict({'PATH': '/system/bin', 'HOME': '/data/local/tmp'}, **var), stdin=subprocess.DEVNULL)
def one(f):
    name = os.path.basename(f)[:-5]; head = ''.join(open(f, encoding='utf8', errors='replace').readlines()[:10])
    if re.search(r'requires-env|requires: windows', head): return name, 'skip', ''
    var = dict(re.findall(r'(\w+)=(\S+)', ' '.join(re.findall(r'// check: only with (.*)', head))))
    d = f'{root}/g/{name}-{os.getpid()}'; os.makedirs(d, exist_ok=True); exe = f'{d}/p'
    b = subprocess.run([velt, 'build', f, '--target', triple, '-o', exe] + (['--release'] if release else []), capture_output=True, env=env)
    if b.returncode: shutil.rmtree(d); return name, 'BUILD', b.stderr.decode(errors='replace')[-700:]
    try:
        r = run(d, dict({'TMPDIR': '/data/local/tmp', 'TZ': 'UTC'}, **var))
    finally: shutil.rmtree(d)
    want = open(f[:-5] + '.out', 'rb').read().replace(b'\r\n', b'\n'); code = int(open(f[:-5] + '.code').read()) if os.path.exists(f[:-5] + '.code') else 0
    if r.stdout == want and r.returncode == code: return name, 'ok', ''
    g = r.stdout.decode(errors='replace').split('\n'); w = want.decode(errors='replace').split('\n')
    diff = next((f'line {k+1}: got {x!r}, want {y!r}' for k, (x, y) in enumerate(zip(g + [None]*len(w), w + [None]*len(g))) if x != y), '')
    err = '\n'.join(l for l in r.stderr.decode(errors='replace').split('\n') if 'linker' not in l)
    return name, 'FAIL', f'exit {r.returncode} (want {code}); {diff[:200]}; {err[-400:]}'
t = time.time(); res = list(ThreadPoolExecutor(jobs).map(one, files)); c = {}
for name, k, why in res:
    c[k] = c.get(k, 0) + 1
    if k in ('FAIL', 'BUILD'): print(f'{k} {name}: {why}')
print(len(files), c, f'{time.time()-t:.0f} s')
