# ab.py <exeA> <stdA> <exeB> <stdB> <list> <out> [jobs]: runs each golden of the list with both, compares exit code and output; a line for each to <out>
import sys,os,subprocess,concurrent.futures as cf
xa,sa,xb,sb,L,O=sys.argv[1:7]; J=int(sys.argv[7]) if len(sys.argv)>7 else 2; G='/home/user/w/rlv/tests/golden'; Z=open('/home/user/w/zigpath').read().strip()
done={l.split()[1] for l in open(O)} if os.path.exists(O) else set()
def run(x,s,f,k):
    try: p=subprocess.run([x,'run',os.path.basename(f)],cwd=os.path.join(G,os.path.dirname(f)),capture_output=True,stdin=subprocess.DEVNULL,timeout=120,env=dict(os.environ,VELT_ZIG=Z,VELT_HOME='/home/user/w/ab/home',VELT_STD=s,VELT_BUILD_CACHE=f'/home/user/w/ab/cache-{k}',VELT_BUILD_STAMP='off')); return p.returncode,p.stdout,p.stderr
    except subprocess.TimeoutExpired: return 'timeout',b'',b''
def one(f):
    if os.path.exists('/home/user/w/ab/stop'): return
    b=run(xb,sb,f,'b'); o=os.path.join(G,f[:-5]+'.out'); w=open(o,'rb').read() if os.path.exists(o) else None
    a=b if b[1]==w and b[0]==0 else run(xa,sa,f,'a')
    r='same' if a[:2]==b[:2] else 'OTHER'
    open(O,'a').write(f"{r} {f} {a[0]} {b[0]} {'out' if w is None else 'right' if b[1]==w else 'NOTout'} {'' if r=='same' else repr(b[2][-200:])}\n")
fs=[l.strip() for l in open(L)]; fs=[f for f in fs if f not in done]
with cf.ThreadPoolExecutor(J) as e: list(e.map(one,fs))
