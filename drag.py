"""drag.py <velt> <std> <small|big|const> <saves>: one value dragged; memory, time a save, time of a caught panic, state."""
import subprocess, sys, time, os, threading, re
velt, std, kind, saves = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4])
W = '/tmp/c868/r7480/w%d' % os.getpid(); os.makedirs(W)
lines = 3000 if kind == 'big' else 3
body = ''.join(f'  if (n === {i}) {{ s += xs[{i % 7}] * {i} + Math.max(n, {i}); xs[{i % 5}] = s % 97; }}\n' for i in range(lines))
SRC = '''
const xs: number[] = [1, 2, 3, 4, 5, 6, 7, 8];
CONST
function f(n: number): number {
  let s = VALUE;
%s  return s;
}
function bad(i: number): number { return ([1] as number[])[i]! + 1; }
let turns = 0;
async function timed(): Promise<number> {
  const t = performance.now();
  for (let i = 0; i < 2; i++) { await null; }
  return Math.round((performance.now() - t) * 500);
}
async function turn(): Promise<void> { turns++; const t = turns; const v = f(-1); const us = await timed(); console.log("v", v, "turn", t, "us", us); setTimeout(() => { void turn(); }, 15); }
void turn();
''' % body
def text(v): return (SRC.replace('CONST', 'const D = %d;' % v).replace('VALUE', 'D') if kind == 'const' else SRC.replace('CONST', '').replace('VALUE', str(v)))
open(W + '/m.velt', 'w').write(text(1))
env = dict(os.environ, VELT_STD=std, VELT_HOME=W + '/home', NO_COLOR='1', VELT_DEV_WARM='1')
p = subprocess.Popen([velt, 'dev', 'm.velt'], cwd=W, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, start_new_session=True)
log = []; threading.Thread(target=lambda: [log.append(l.rstrip()) for l in p.stdout], daemon=True).start()
def wait(v, limit=60):
    n = max(0, len(log) - 2); end = time.time() + limit
    while time.time() < end:
        for l in log[n:]:
            if l.startswith('v %d ' % v): return l
        time.sleep(0.004)
    print('NO LINE for', v, log[-6:]); os.killpg(p.pid, 9); sys.exit(1)
def host():
    out = subprocess.run(['ps', '-o', 'pid=,rss=', '-g', str(p.pid)], capture_output=True, text=True).stdout.split('\n')
    return max((int(l.split()[1]), int(l.split()[0])) for l in out if l.strip())
last = wait(1); marks = {0, 50, 100, 200, 300, 400, 600, 800, 1000, 1500, 2000, saves}; t0 = time.time(); prev = 0
for i in range(saves + 1):
    if i: open(W + '/m.velt', 'w').write(text(i + 1)); last = wait(i + 1)
    if i in marks:
        time.sleep(0.4); rss, pid = host(); maps = sum(1 for _ in open(f'/proc/{pid}/maps')); us = [int(l.split()[-1]) for l in log[-8:] if l.startswith('v ')]
        print(f'saves {i}: {rss // 1024} MB, {maps} maps, {1000 * (time.time() - t0) / max(1, i - prev):.0f} ms a save, caught panic {min(us)} us, {last}', flush=True); t0 = time.time(); prev = i
print('restarts', [l for l in log if 'restarted' in l][:3], 'swaps', sum('hot-swapped' in l for l in log)); os.killpg(p.pid, 9)
