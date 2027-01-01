"""Linux. From a directory holding old, train and candidate builds, on one processor."""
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
assert os.getloadavg()[0] < 4, os.getloadavg()
out=Path(os.environ["DEST"]).resolve()
out.mkdir()
names=[p+'-'+b for p in 'w_castslot w_anyslot w_casthot any_subclass_calls'.split() for b in ['cranelift','llvm']]
sides={'A':'old','B':'train','D':'candidate','C':'train'}
rng=random.Random(2921)
expected={}
for name in names:
    expected[name]=Path('old',name+'-count.out').read_bytes()
    for s,src in sides.items():
        assert expected[name] and expected[name]==Path(src,name+'-count.out').read_bytes()
        exe=out/(s+name)
        exe.write_bytes(Path(src,name).read_bytes())
        exe.chmod(0o755)
print(os.getloadavg(),os.sched_getaffinity(0))
times={n:{s:[] for s in sides} for n in names}
with (out/'turns.jsonl').open('x') as f:
    for i in range(-2,41):
        order=names.copy()
        rng.shuffle(order)
        for name in order:
            seq=list(sides)
            rng.shuffle(seq)
            for s in seq:
                if not (Path.home()/'velt-build/QUIET').samefile(os.environ['MINE']):raise RuntimeError('quiet')
                assert os.getloadavg()[0]<4,os.getloadavg()
                ms=run(out/(s+name),expected[name])
                if i>=0:
                    times[name][s].append(ms)
                    print(json.dumps([i,name,s,ms,os.getloadavg()[0]]),file=f,flush=True)
for name in names:
    a,b,c,d=[times[name][s] for s in 'ABCD']
    ref=mean([median(b),median(c)])
    print(name,'A B D C',*[f'{median(t):.2f} ({min(t):.2f})' for t in (a,b,d,c)],'vs old %+.2f%% vs train %+.2f%% noise %+.2f%%'%(100*(median(d)/median(a)-1),100*(median(d)/ref-1),100*(median(c)/median(b)-1)))
print(os.getloadavg())
