# qgold.py <bin> <tree> <list file> [args…]: `velt run` of each golden with an .out, its output compared
import sys,subprocess,os,tempfile
from concurrent.futures import ThreadPoolExecutor
velt,tree,lst,*args=sys.argv[1:]
env=dict(os.environ,VELT_STD=tree+'/std',VELT_PREBUILT_HOOKS='0',VELT_DEBUG_ALLOC='1',VELT_BUILD_CACHE='off',VELT_BUILD_STAMP='off',VELT_SUPPORT_LIB=os.path.dirname(velt)+'/libvelt_support.a')
import threading
lock=threading.Lock(); made=[]
def one(f):
    base=f[:-5]
    if not os.path.exists(base+'.out'): return None
    with tempfile.TemporaryDirectory(dir=os.environ.get('TMPDIR','/tmp')) as d:
        try:
            r=subprocess.run([velt,'run',*args,f],env=env,cwd=d,capture_output=True,text=True,timeout=120)
            if env.get("VELT_UNITS")=="2" and "not on disk or does not load" in r.stderr:
                with lock: made.append(f); subprocess.run([velt,'check',f],env=dict(env,VELT_UNITS_MAKE='1'),cwd=d,capture_output=True,timeout=300)
                r=subprocess.run([velt,'run',*args,f],env=env,cwd=d,capture_output=True,text=True,timeout=120)
        except subprocess.TimeoutExpired: return f,'timeout'
    if env.get("VELT_UNITS")=="2" and ("whole-program" in r.stderr or "t serve" in r.stderr or "loaded from disk" not in r.stderr): return f,"NOT BY UNITS: "+r.stderr[-300:]
    if 'debug-alloc:' in r.stderr: return f,'DEBUG-ALLOC: '+' / '.join(l for l in r.stderr.splitlines() if 'debug-alloc:' in l)[:400]
    want=open(base+'.out',errors='replace').read()
    if r.stdout.strip()!=want.strip(): return f,(r.stdout[:150]+' | '+r.stderr[-300:])
    code=int(open(base+'.code').read().strip() or 0) if os.path.exists(base+'.code') else 0
    if r.returncode!=code: return f,f'EXIT {r.returncode} not {code}: '+r.stderr[-300:]
    return f,''
fs=[l.strip() for l in open(lst)]
with ThreadPoolExecutor(3) as p: rs=[r for r in p.map(one,fs) if r]
bad=[r for r in rs if r[1]]; print(sum(r[1].startswith("NOT BY") for r in rs),"not by units;",len(made),"made a unit first")
print(sum(r[1].startswith('DEBUG-ALLOC') for r in rs),'with a debug-alloc line'); print(len(rs),'run',len(bad),'differ')
for f,w in bad: print(f,repr(w)[:500])
