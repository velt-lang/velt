"""Linux. From the directory holding old/ and new/ executables and *-count.out files."""
from pathlib import Path
import json,os,random,signal,statistics,subprocess as sp,time
from statistics import median,mean
assert len(os.sched_getaffinity(0))==1
def expired(*args): raise TimeoutError
signal.signal(signal.SIGALRM,expired)
def run(exe,expected):
    t=time.perf_counter_ns()
    child=sp.Popen([exe],start_new_session=True,stdout=sp.PIPE,stderr=sp.PIPE)
    assert child.pid>1
    signal.alarm(12)
    try: result,err=child.communicate()
    except TimeoutError:
        os.killpg(child.pid,signal.SIGKILL)
        child.wait()
        raise
    finally:signal.alarm(0)
    dt=(time.perf_counter_ns()-t)/1e6
    assert (child.returncode,result,err)==(0,expected,b''),(exe,child.returncode,err)
    return dt
out=Path(os.environ.get("DEST","clock")).resolve()
out.mkdir()
names=[p+'-'+b for p in os.getenv('CASES','w_castslot w_anyslot w_casthot any_subclass_calls').split() for b in os.getenv('BACKENDS','cranelift llvm').split()]
rng=random.Random(2921)
expected={}
for name in names:
    expected[name]=Path('old',name+'-count.out').read_bytes()
    assert expected[name] and expected[name]==Path('new',name+'-count.out').read_bytes()
    for side in 'ABC':
        source=Path('new' if side=='B' else 'old',name)
        exe=out/(side+name)
        exe.write_bytes(source.read_bytes())
        exe.chmod(0o755)
        assert exe.read_bytes()==source.read_bytes()
print(os.getloadavg(),os.sched_getaffinity(0))
times={n:{s:[] for s in 'ABC'} for n in names}
with (out/'turns.jsonl').open('x') as f:
    for i in range(-2,41):
        order=names.copy()
        rng.shuffle(order)
        for name in order:
            sides=list('ABC')
            rng.shuffle(sides)
            for s in sides:
                if (Path.home()/'velt-build/QUIET').exists():raise RuntimeError('quiet')
                ms=run(out/(s+name),expected[name])
                if i>=0:
                    times[name][s].append(ms)
                    print(json.dumps([i,name,s,ms]),file=f,flush=True)
for name in names:
    a,b,c=[times[name][s] for s in 'ABC']
    print(name,'A C B',*[f'{median(t):.2f} ({min(t):.2f})' for t in (a,c,b)],'delta %+.2f%% noise %+.2f%%'%(100*(median(b)/mean([median(a),median(c)])-1),100*(median(c)/median(a)-1)))
print(os.getloadavg())
