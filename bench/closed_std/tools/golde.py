"""gold.py <side> <debug|release> [filter]: every golden that uses a regex, built and run by pk/<side>, against its .out/.code/.stderr"""
import sys,os,re,subprocess,glob,shutil,concurrent.futures as F
D='@WORK@'; S,M=sys.argv[1:3]; FL=sys.argv[3] if len(sys.argv)>3 else ''; G=os.environ.get('GOLD','@TREES@/rv/tests/golden'); Z=glob.glob(D+'/zighome/cache/zig/*/*/zig')[0]
U=re.compile(r'RegExp|regex|(?:\(|= |return |, )/[^/*\s][^\n]*/[dgimsuvy]*[.,;)]')
L=[f for f in sorted(glob.glob(G+'/**/*.velt',recursive=True)) if FL in f and not os.path.basename(f).startswith('_') and (re.search(os.environ['PAT'],open(f).read()) if 'PAT' in os.environ else U.search(open(f).read())) and os.path.exists(f[:-5]+'.out')]
L=L[int(os.environ.get('AT','0'))::int(os.environ.get('EVERY','1'))]; os.makedirs(f'{D}/gw',exist_ok=True); H=f'{D}/H/g-{S}'
if not os.path.isdir(H): shutil.copytree(f'{D}/H/keep-{S}',H,symlinks=True)
def go(f):
    b=f[:-5]; o=f"{D}/gw/{S}-{M}-{os.path.relpath(b,G).replace('/','_')}"; e={k:os.environ[k] for k in ('PATH','LANG','VELT_DEBUG_ALLOC','VELT_UNITS') if k in os.environ}; e.update(HOME=H,VELT_ZIG=Z); S=='dbg' and e.update(VELT_STD='@TREES@/rv/std',VELT_DEBUG_ALLOC='1',VELT_LIVE_CHECK='1')
    q=subprocess.run([(f'{D}/dv/debug/velt' if S=='dbg' else f'{D}/pk/{S}/bin/veltc'),'build',*(['--release'] if M=='release' else []),f,'-o',o],capture_output=True,text=True,env=e,cwd=os.path.dirname(f))
    if q.returncode: return f,'BUILD '+q.stderr[-500:]
    try: r=subprocess.run([o],capture_output=True,text=True,env=e,cwd=os.path.dirname(f),timeout=60,stdin=subprocess.DEVNULL)
    except subprocess.TimeoutExpired: return f,'TIMEOUT'
    finally: os.path.exists(o) and os.remove(o)
    c=int(open(b+'.code').read()) if os.path.exists(b+'.code') else 0
    if 'debug-alloc:' in r.stderr: return f,'ALLOC '+r.stderr[-300:]
    if r.stdout!=open(b+'.out').read(): return f,'OUT '+r.stdout[-300:]+r.stderr[-200:]
    return f,'' if r.returncode==c else f'CODE {r.returncode} {r.stderr[-200:]}'
bad=0
with F.ThreadPoolExecutor(3) as x:
    for f,w in x.map(go,L):
        if w: bad+=1; print(os.path.relpath(f,G),w.replace('\n',' | ')[:500],flush=True)
print(S,M,len(L),'goldens,',bad,'not as expected')
