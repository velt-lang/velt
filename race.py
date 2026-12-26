"""race.py build|run <minutes>: the goldens that spawn, on 8 threads with the checking allocator, one at a time.

RACE_TREE=<checkout> RACE_WORK=<empty dir> VELT_ZIG=<pinned zig> python3 -I race.py build
RACE_TREE=...        RACE_WORK=<the same>                         python3 -I race.py run 30

Red without a fault: std/fetch_abort_custom_reason (#3005, OUTPUT, every round). It shows that outputs are
compared. No code is instrumented, so a race shows only by what it breaks (output, exit code, hang, report).
Don't set VELT_RESCUE=0: std/atomic_frozen and std/atomic_ref_sections then hang by design."""
import os, re, subprocess, sys, time, signal
from concurrent.futures import ThreadPoolExecutor
R=os.environ['RACE_TREE'].rstrip('/')  # the checkout, built: target/debug/velt and its runtime
W=os.environ.get('RACE_WORK','/tmp/race'); os.makedirs(W,exist_ok=True)
E=dict(os.environ, VELT_STD_OBJECT='0', VELT_STD=R+'/std', VELT_HOME=W+'/home', NO_COLOR='1', VELT_ZIG=os.environ.get('VELT_ZIG',''))
def goldens():
    for d,_,fs in os.walk(R+'/tests/golden'):
        if '/_' in d[len(R):]: continue
        for f in sorted(fs):
            p=d+'/'+f
            if not f.endswith('.velt') or f[0]=='_' or not os.path.exists(p[:-5]+'.out'): continue
            s=open(p).read()
            if not re.search(r'\bspawn\s*\(',s): continue
            head='\n'.join(s.split('\n')[:12])
            if re.search(r'// requires: windows|// check: only with .*VELT_THREADS|// requires-env',head): continue
            yield p
def exe(p): return W+'/bin/'+re.sub(r'[/.]','_',p[len(R)+14:-5])
def build(p):
    if os.path.exists(exe(p)): return None
    r=subprocess.run([R+'/target/debug/velt','build',p,'-o',exe(p)],env=E,cwd=R,capture_output=True,text=True)
    return None if r.returncode==0 else (p,r.stderr[:300])
def run(p,env):
    only=re.search(r'// check: only with (.*)',open(p).read()[:1500]); e=dict(E,**env)
    if only: e.update(a.split('=',1) for a in only[1].split() if '=' in a)
    c=subprocess.Popen([exe(p)],env=e,cwd=R,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.PIPE,start_new_session=True)
    try: o,err=c.communicate(timeout=60)
    except subprocess.TimeoutExpired:
        os.killpg(c.pid,signal.SIGKILL); c.communicate(); return 'HANG 60 s'
    o=o.decode(errors='replace').replace('\r\n','\n'); err=err.decode(errors='replace')
    code=int(open(p[:-5]+'.code').read()) if os.path.exists(p[:-5]+'.code') else 0
    if 'velt debug-alloc:' in err: return 'ALLOC '+[l for l in err.split('\n') if 'debug-alloc:' in l][0]
    if c.returncode!=code: return f'EXIT {c.returncode} for {code}: '+err[-250:].replace('\n',' | ')
    if o!=open(p[:-5]+'.out').read().replace('\r\n','\n'): return 'OUTPUT differs'
if __name__=='__main__':
    os.makedirs(W+'/bin',exist_ok=True); ps=list(goldens())
    if sys.argv[1]=='build':
        with ThreadPoolExecutor(4) as x: bad=[b for b in x.map(build,ps) if b]
        print(len(ps),'goldens,',len(bad),'not built',flush=True); [print('NOBUILD',b) for b in bad]; sys.exit()
    ps=[p for p in ps if os.path.exists(exe(p))]
    end=time.time()+60*float(sys.argv[2]); n=0; k=0; fails={}
    while time.time()<end:
        env={'VELT_THREADS':'8','VELT_DEBUG_ALLOC':'1'}
        for p in ps:
            if time.time()>end: break
            n+=1; w=run(p,env)
            if w:
                fails.setdefault(p,[]).append((k,w))
                if len(fails[p])<=2: print('RED',p[len(R)+14:],'round',k,w,flush=True)
        k+=1; print('round',k,'runs',n,'red programs',len(fails),flush=True)
    for p,f in sorted(fails.items()): print('SUM',p[len(R)+14:],f'{len(f)} of {k} rounds',f[0][1][:160])
    print('racedone runs',n)
