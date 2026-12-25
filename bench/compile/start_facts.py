#!/usr/bin/env python3
"""edit1.py <compiler> <program> <edits> [seed]: checks <program>, keeps what its last round began with, then for each
of <edits> removals of a line, a statement or a brace block compares a cold check of the edited program with one
that starts from the kept facts: the messages and the lowered code. One line of result per edit."""
import hashlib, os, random, re, subprocess, sys, tempfile, shutil
comp, prog, n = sys.argv[1], os.path.abspath(sys.argv[2]), int(sys.argv[3])
W = '/home/user/w'
env = dict(os.environ, VELT_HOME=f'{W}/run/home-{comp}', VELT_STD=f'{W}/warm/std', VELT_BUILD_CACHE='off', VELT_THREADS='1', VELT_SEMA_TIMINGS='1')
def check(path, **more):
    e = dict(env, **more)
    try:
        p = subprocess.run([f'{W}/{comp}/velt', 'build', '--emit', 'vir', path], env=e, capture_output=True, timeout=120)
    except subprocess.TimeoutExpired:
        return ('timeout', '', '', 0, 0.0)
    err = p.stderr.decode(errors='replace')
    says = '\n'.join(l for l in err.split('\n') if not l.startswith('velt-sema'))
    rounds = sum(int(m) for m in re.findall(r'^velt-sema:   round: .*x(\d+)$', err, re.M))
    ms = re.findall(r'^velt-sema:   check +([\d.]+) ms +x', err, re.M)
    return (p.returncode, says, hashlib.sha1(p.stdout).hexdigest(), rounds, float(ms[-1]) if ms else 0.0)
src = open(prog, encoding='utf-8').read()
lines = src.split('\n')
rnd = random.Random(f'{os.path.basename(prog)}{sys.argv[4] if len(sys.argv) > 4 else ""}')
def edits():
    idx = [i for i, l in enumerate(lines) if l.strip() and not l.strip().startswith(('//', '}', '*', '/*'))]
    rnd.shuffle(idx)
    for i in idx:
        l = lines[i]
        j = i
        if l.rstrip().endswith(('{', '(', '[')):      # the whole block
            ind = len(l) - len(l.lstrip())
            j = next((k for k in range(i + 1, len(lines)) if lines[k].strip() and len(lines[k]) - len(lines[k].lstrip()) <= ind), None)
            if j is None: continue
        yield i, j, lines[:i] + lines[j + 1:]
d = os.path.dirname(prog)
f = tempfile.NamedTemporaryFile(mode='w', dir=d, prefix='.warm_', suffix='.velt', delete=False, encoding='utf-8'); f.close()
facts = f.name + '.facts'
name = os.path.relpath(prog, f'{W}/warm')
try:
    open(f.name, 'w', encoding='utf-8').write(src)
    first = check(f.name, VELT_START_SAVE=facts)
    same = check(f.name, VELT_START_FROM=facts) if os.path.exists(facts) else first
    r = 'same' if same[:3] == first[:3] else 'DIFF'
    print(f'{r} {name} unchanged exit {first[0]} rounds {first[3]} {same[3]} ms {first[4]:.0f} {same[4]:.0f}', flush=True)
    done = 0
    if os.path.exists(facts):
        for i, j, text in edits():
            if done == n: break
            open(f.name, 'w', encoding='utf-8').write('\n'.join(text))
            cold = check(f.name)
            if cold[0] != 0 and re.search(r'expected|unexpected|parse', cold[1][:400]): continue
            warm = check(f.name, VELT_START_FROM=facts)
            done += 1
            r = 'same' if warm[:3] == cold[:3] else ('DIFF-says' if warm[:2] != cold[:2] else 'DIFF-code')
            print(f'{r} {name} -{i+1}..{j+1} exit {cold[0]} {warm[0]} rounds {cold[3]} {warm[3]} ms {cold[4]:.0f} {warm[4]:.0f}', flush=True)
finally:
    os.unlink(f.name)
    if os.path.exists(facts): os.unlink(facts)
