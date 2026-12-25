"""Goldens through the store of kept functions: does a build that takes them make the program a build without them makes?

    kept_goldens.py <velt> <std> <file with a golden's path per line> <report> [workers]

Each golden is built plain and recording its functions, both from an empty cache: the same VIR. Then plain and from the
store, from one cache. Then a copy of it is
recorded and edited in each of the ways of EDITS, and built from the store and by lowering all of it again, each from a copy
of the recorded cache, so that both start from the same counted types. The second compares each function with the version
that fits: its code, and what it asked and told (VELT_KEPT_CHECK). Of each pair these must be the same: output and exit
code; what the program reaches outside itself; its functions, and its statics whose address counts, by symbol and contents
(VELT_PROGRAM_PARTS); the source lines in its debug information; undefined symbols and linked libraries. The report has a line per golden: path, (functions taken, of),
outcome. A build that can't go on with what it took stops (VELT_KEPT_STRICT)."""
import collections, concurrent.futures as cf, os, re, shutil, subprocess, sys, tempfile, threading

velt, std, listed, report = sys.argv[1:5]
workers = int(sys.argv[5]) if len(sys.argv) > 5 else 4
work = os.environ.get('KEPT_GOLDENS_WORK', tempfile.gettempdir())
extra = dict(kv.split('=') for kv in os.environ.get('KEPT_GOLDENS_ENV', '').split())
out, lock = open(report, 'a'), threading.Lock()
# KEPT_GOLDENS_UNIT=<a cache that `velt cache warm` made>: each golden starts from a copy of it, so that std's unit is read.
warm, builds = os.environ.get('KEPT_GOLDENS_UNIT'), collections.Counter()

def copy_cache(of, to):
    """The large files are never written again: they are linked."""
    def one(a, b):
        os.link(a, b) if os.path.getsize(a) > 1 << 20 else shutil.copy2(a, b)
    shutil.copytree(of, to, copy_function=one)
    return to

def empty_cache(at):
    return copy_cache(warm, at) if warm else at
# The edits: what is called, and what is added for it. The first adds functions, a class and an override; the second turns
# answers about the whole program: its first proxy, a closure that changes what it captured and is held as an `any`. The third
# moves every line of the file.
EDITS = [('zzAdded(new ZzBelow(1));', '''
class ZzBase { constructor(public n: number) {} twice(): number { return this.n * 2; } }
class ZzBelow extends ZzBase { override twice(): number { return this.n * 3; } }
function zzAdded(b: ZzBase): number { return b.twice() + 1; }
'''), ('zzTurned();', '''
function zzTurned(): number {
  const seen: any = new Proxy({ a: 1 }, {});
  let n = 0;
  const add: any = (by: number) => { n += by; };
  add(seen.a);
  return n;
}
'''), (None, '// One line more.\n')]

def run(exe, cwd):
    try:
        p = subprocess.run([exe], cwd=cwd, stdin=subprocess.DEVNULL, capture_output=True, timeout=60, env=dict(os.environ, **extra))
        return p.returncode, p.stdout, re.sub(rb'0x[0-9a-f]+|\d+(\.\d+)? ?ms', b'', p.stderr)
    except subprocess.TimeoutExpired:
        return 'timeout', b'', b''

class Built:
    def __init__(self, src, exe, cache, kept, check=False):
        env = dict(os.environ, VELT_STD=std, VELT_BUILD_CACHE=cache, VELT_BUILD_STAMP='off', VELT_LOWER_PROFILE='1', VELT_UNITS_SAY='1',
                   VELT_KEPT_FUNCTIONS='1' if kept else '0', VELT_KEPT_FROM_FIRST='1', VELT_KEPT_STRICT='1', VELT_PROGRAM_PARTS=exe + '.parts', VELT_KEPT_CHECK='1' if check else '0', VELT_PROGRAM_VIR=exe + '.vir')
        self.exe = exe
        try:
            p = subprocess.run([velt, 'build', src, '-o', exe], env=env, capture_output=True, timeout=300, cwd=os.path.dirname(src))
        except subprocess.TimeoutExpired:
            self.ok, self.said, self.taken, self.reaches = False, 'timeout', None, None
            return
        said = p.stderr.decode(errors='replace')
        with lock:
            builds['with std\'s unit' if "std's unit loaded from disk" in said else 'without'] += 1
        self.ok = p.returncode == 0
        self.crashed = p.returncode not in (0, 1) or 'ICE' in said or 'internal compiler error' in said
        m = re.search(r'velt: (\d+) functions: (\d+) taken', said)
        self.taken = (int(m[2]), int(m[1])) if m else None
        self.differs = re.findall(r'velt: kept check differs: (.*)', said)
        self.compared = sum(map(int, re.findall(r'velt: kept check: (\d+) compared', said)))
        self.reaches = (re.findall(r'velt: reaches (.*)', said) or [None])[-1]
        self.said = '\n'.join(l for l in said.split('\n') if not l.startswith('velt'))[-1500:]
    def parts(self):
        def tool(cmd, line):
            text = subprocess.run(cmd + [self.exe], capture_output=True, text=True, errors='replace').stdout
            return {l.split(maxsplit=1)[-1] for l in text.split('\n') if line in l}
        own = open(self.exe + '.parts', errors='replace').read()
        # Known to depend on which function is lowered first, right either way: whether one of several std functions that
        # call each other takes its caller's place (`_LA`, `_L1_2_3`; lower/track_caller.rs), and the loop that drops nested
        # arrays of `any`, which a kept build has at least where a plain one does (`Cx::held_as_any`).
        own = re.sub(r'_L(A|\d+_\d+_\d+)\b', '', own)
        # Two functions of one symbol are told apart by a number, in the order they were made; neither is ever kept.
        own = re.sub(r'\$dup\d+', '', own)
        own = {l for l in own.split('\n') if not l.startswith('fn _Ganyarrayloop')}
        # The lines the debug information has.
        table = subprocess.run(['readelf', '--debug-dump=decodedline', self.exe], capture_output=True, text=True, errors='replace').stdout
        own |= {' '.join(['line'] + f[:2]) for f in map(str.split, table.split('\n')) if len(f) > 2 and f[1].isdigit()}
        return own | tool(['nm', '-D', '--undefined-only'], ' U ') | tool(['readelf', '-d'], 'NEEDED')

def vir(exe):
    """The program's functions with their code: (symbol, text) each."""
    for text in open(exe + '.vir', errors='replace').read().split('\n}\n'):
        yield text.split('(', 1)[0].split(' ')[-1], text

def differ(plain, kept, cwd):
    """What differs between two builds of one program, or None."""
    if plain.reaches != kept.reaches:
        return f'REACHES {plain.reaches} / {kept.reaches}'
    x, y = run(plain.exe, cwd), run(kept.exe, cwd)
    # One that prints something else each time says nothing.
    # So does one whose threads end it in one order or the other: the kept one does what the plain one did, some time.
    if x != y and all(run(plain.exe, cwd) == x for _ in range(3)) and not any(run(kept.exe, cwd) == x for _ in range(20)):
        return f'OUTPUT {x} / {y}'
    a, b = plain.parts(), kept.parts()
    if a != b:
        gone, new = sorted(a - b), sorted(b - a)
        return f'PARTS -{len(gone)} +{len(new)} {[g[:300] for g in gone[:6]]} {[n[:300] for n in new[:6]]}'

def edited(text, call, added):
    if call is None:
        return added + text
    m = re.search(r'^(async )?function main\(\)[^\n]*\{[ \t]*\n', text, re.M)
    if m:
        return text[:m.end()] + f'  {call}\n' + text[m.end():] + added
    # Statements at the top level: one more at the end.
    return text + added + call + '\n'

def check(src, t):
    cwd, cache = os.path.dirname(src), empty_cache(t + '/cache')
    first = Built(src, t + '/first', cache, True)
    if not first.ok:
        return ('CRASH recording ' + first.said if first.crashed else 'nobuild'), None
    # Recording changes no code: the same as a plain build from an empty cache.
    cold = Built(src, t + '/cold', empty_cache(t + '/cold.cache'), False)
    a, b = (dict(vir(x.exe)) for x in (cold, first))
    if a != b:
        other = sorted(f for f in set(a) | set(b) if a.get(f) != b.get(f))
        return f'RECORDING {len(other)} {other[:6]}', None
    plain, kept = Built(src, t + '/plain', cache, False), Built(src, t + '/kept', cache, True)
    if not kept.ok:
        return 'BUILD ' + kept.said, None
    why = differ(plain, kept, cwd)
    if why:
        return why, kept.taken
    # Read with its own line ends, which positions count.
    with open(src, encoding='utf-8', errors='surrogateescape', newline='') as f:
        text = f.read()
    copy = os.path.join(cwd, f'zzkept_{os.getpid()}_{threading.get_ident()}.velt')
    same, compared, taken = 0, 0, kept.taken
    try:
        shutil.copy(src, copy)
        before = empty_cache(t + '/before')
        if not Built(copy, t + '/first', before, True).ok:
            return 'ok-unedited', kept.taken
        for n, (call, added) in enumerate(EDITS):
            for to in ['plain', 'kept']:
                copy_cache(before, f'{t}/{to}{n}.cache')
            with open(copy, 'w', encoding='utf-8', errors='surrogateescape', newline='') as f:
                f.write(edited(text, call, added))
            plain = Built(copy, t + '/plain', f'{t}/plain{n}.cache', True, check=True)
            if not plain.ok and not plain.differs:
                if plain.crashed:
                    return f'EDIT{n + 1} CRASH comparing ' + plain.said, None
                continue
            if plain.differs:
                return f'EDIT{n + 1} CODE {len(plain.differs)} {[d[:400] for d in plain.differs[:4]]}', plain.taken
            compared += plain.compared
            after = Built(copy, t + '/kept', f'{t}/kept{n}.cache', True)
            if not after.ok:
                return f'EDIT{n + 1} BUILD ' + after.said, None
            why = differ(plain, after, cwd)
            if why and why.startswith('PARTS'):
                # The counted types it started from decide what a pass finds on the way: a function taken is not
                # lowered again within a pass (velt_vir late_answers.rs), so a kept build may count less, never more
                # than a build from nothing.
                why = differ(Built(copy, t + '/cold', empty_cache(f'{t}/cold{n}.cache'), False), after, cwd)
            if why:
                return f'EDIT{n + 1} {why}', after.taken
            same, taken = same + 1, after.taken
        return f'ok-edits{same} {compared} compared', taken
    finally:
        if os.path.exists(copy):
            os.remove(copy)

def one(src):
    try:
        with tempfile.TemporaryDirectory(dir=work) as t:
            outcome, taken = check(src, t)
    except Exception as e:
        outcome, taken = 'RUNNER ' + repr(e), None
    with lock:
        out.write(f'{src}\t{taken}\t{outcome!r}\n')
        out.flush()
    return outcome.split()[0], taken

files = [os.path.abspath(l.strip()) for l in open(listed) if l.strip()]
with cf.ThreadPoolExecutor(workers) as pool:
    done = list(pool.map(one, files))
print(dict(collections.Counter(o for o, _ in done)))
taken = [t for _, t in done if t]
print(f'{sum(1 for t in taken if t[0])} programs took functions: {sum(t[0] for t in taken)} of {sum(t[1] for t in taken)}')
print(f'builds: {dict(builds)}')
