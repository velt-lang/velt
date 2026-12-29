from pathlib import Path
from statistics import median,mean
import os,subprocess as sp,time,shutil,signal,sys,json,random
root=Path.cwd()
old=Path(os.environ['REFERENCE'])
mode=os.getenv('TEST_MODE','1')
assert len(os.sched_getaffinity(0))==1
print(os.sched_getaffinity(0),os.getloadavg())
out=root/('times-'+mode)
out.mkdir(exist_ok=True)
names=[prog+'-'+b for prog in sys.argv[1:] for b in ('cranelift','llvm')]
runs=int(os.environ.get('ROUNDS','41'))
vals={}
cases={}
for name in names:
    expected=(root/'0'/(name+'-count.out')).read_bytes()
    assert expected and expected==(root/mode/(name+'-count.out')).read_bytes()
    for side,source in [('A',root/'0'),('C',root/'0'),('B',root/mode),('R',old)]:
        if side=='R' and not (source/name).is_file(): continue
        exe=out/(name+'-'+side)
        shutil.copy2(source/name,exe)
        assert exe.read_bytes()==(source/name).read_bytes()
        cases.setdefault(name,{})[side]=(exe,expected)
        vals.setdefault(name,{})[side]=[]
def expired(sig,frame):
    raise TimeoutError
signal.signal(signal.SIGALRM,expired)
def clock(exe,expected):
    start=time.perf_counter_ns()
    p=sp.Popen([exe],stdout=sp.PIPE,stderr=sp.PIPE,start_new_session=True)
    signal.alarm(10)
    try: result,err=p.communicate()
    except TimeoutError:
        if p.pid>1: os.killpg(p.pid,signal.SIGKILL)
        p.wait()
        raise
    finally: signal.alarm(0)
    elapsed=(time.perf_counter_ns()-start)/1e6
    assert p.returncode==0 and result==expected and not err,(exe,result,err)
    return elapsed
rng=random.Random(7661)
with open(out/(names[0]+'.jsonl'),'w') as stream:
    for r in range(-2,runs):
        order=names.copy()
        rng.shuffle(order)
        for name in order:
            sides=list(cases[name])
            rng.shuffle(sides)
            for s in sides:
                t=clock(*cases[name][s])
                if r>=0:
                    vals[name][s].append(t)
                    print(json.dumps([r,name,s,t]),file=stream,flush=True)
print('ms median (best), A=memory C=control B=register R=9317237')
for name,v in vals.items():
    a=mean([median(v[s]) for s in 'AC'])
    b=median(v['B'])
    print(name,*['%s %.3f (%.3f)'%(s,median(y),min(y)) for s,y in v.items()],
          'vs A,C %+.2f%%'%(100*(b/a-1)), 'vs R %+.2f%%'%(100*(b/median(v['R'])-1)) if 'R' in v else '')
print(os.getloadavg())
