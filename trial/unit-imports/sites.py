"""Linux, pinned zig. Generate an independent arithmetic example for 1, 2, 3, 4 and 8 sites.
Invoke with an empty scratch root as cwd, SETUPS=base,head and installations at those names.
"""
import os
from pathlib import Path
import re
import subprocess as sp

root = Path.cwd()
program = root / 'sites'
program.mkdir(exist_ok=True)
os.chdir(program)
variants = os.environ.get('SETUPS', 'base,head').split(',')
quiet = Path.home() / 'velt-build/QUIET'
icount = os.environ['ICOUNT']
Path('digits.velt').write_text("""import { vec3f, Vec3f } from "velt/gpu";
export function channels(n: u32): Vec3f {
  const values = vec3f(((n >> 5) & 31) as f32, (n & 31) as f32, ((n >> 10) & 31) as f32);
  return values * 0.125 + 0.5;
}
""")
Path('main.velt').write_text("""import { sample } from "./sample";
let out: f32 = 0;
for (let x: u32 = 1; x <= 8192; x++) {
  out += sample(x);
}
console.log(out);
""")


def make(n):
    uses = [f'  const p{i} = channels(x * {i*10+7} + {i*571});' for i in range(n)]
    terms = [f'p{i}.x * p{i}.z + p{i}.y' for i in range(n)]
    scale = ['  t = t * 0.9375 + p0;' for _ in range(180)]
    Path('sample.velt').write_text('\n'.join([
        'import { channels } from "./digits";',
        'export function sample(x: u32): f32 {', *uses,
        '  let t = p0;', *scale, '  return t.x + ' + ' + '.join(terms) + ';', '}\n']))


def build(variant, units, n):
    if quiet.exists():
        raise SystemExit('quiet')
    folder, _, threshold = variant.partition(':')
    exe = root / folder / 'bin/velt'
    home = root / (variant + '-home')
    tmp = home / 'tmp'
    tmp.mkdir(parents=True, exist_ok=True)
    env = dict(PATH='/usr/bin:/bin', LANG='C.UTF-8', HOME=str(home), TMPDIR=str(tmp),
               VELT_HOME=str(home / 'velt'), VELT_ZIG=os.environ['VELT_ZIG'],
               VELT_CODEGEN_UNITS=str(units), VELT_BUILD_CACHE='off', VELT_LINKER='bundled')
    if threshold:
        env['TRIAL_MIN_SITES'] = threshold
    target = f'{variant}-{n}-{units}'
    with open(target+'.log','wb') as log:
        sp.run([icount, exe, 'build', '--release', '-v', 'main.velt', '-o', target],
               env=env, stdout=log, stderr=sp.STDOUT, check=True, timeout=120)
    log = Path(target+'.log').read_text()
    assert 'warning' not in log and 'compiled by zig' in log, log[:300]
    objects = list(program.glob(target+'*.o'))
    asm = sp.check_output(['objdump','-dr',*objects], text=True)
    sites = len(re.findall(r'R_X86_64_\w+\s+\S*N8channels', asm))
    built = int(re.search('icount (\\d+) instructions$', log, re.M)[1])
    run = sp.run([icount, './'+target], capture_output=True, check=True, timeout=10)
    took = int(re.search(rb'icount (\d+) instructions$', run.stderr, re.M)[1])
    print(n, units, variant, 'calls', sites, 'Ir', took, 'build', built,
          'bytes', Path(target).stat().st_size, run.stdout.strip().decode(), flush=True)
    return run.stdout


for n in [1, 2, 3, 4, 8]:
    make(n)
    assert len({build(v, u, n) for v in variants for u in [1, 4]}) == 1
