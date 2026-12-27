"""step1.py <rounds>: a first build in a copy of the warmed home, as it is and with another program's `counted` entry put under
this program's key; then the edit after it. Passes and ms per pass (VELT_LOWER_PROFILE=1), build ms without it, size, counted types."""
import subprocess,os,sys,re,time,shutil,glob,statistics as st
D='/home/user/b/s1'; V=os.environ.get('VELT','/home/user/b/base/velt'); N=int(sys.argv[1]); PS=sys.argv[2].split(','); DONORS=sys.argv[3].split(',')
Z=glob.glob('/home/user/b/zighome/cache/zig/*/*/zig')[0]; T=D+'/tree'; H=D+'/home'; WH=D+'/warm-'+os.path.basename(os.path.dirname(V))
def env(prof=False):
    e={k:os.environ[k] for k in ('PATH','LANG','HTTPS_PROXY','https_proxy','SSL_CERT_FILE','GIT_SSL_CAINFO','CURL_CA_BUNDLE') if k in os.environ}
    e.update(VELT_NATIVE_FROM_SOURCE='1',HOME=H,TMPDIR=D+'/tmp',VELT_ZIG=Z,VELT_STD=T+'/std',VELT_UNITS_SAY='1')
    if prof: e['VELT_LOWER_PROFILE']='1'
    return e
def left(): 
    o=[]
    for x in os.listdir('/proc'):
        if x.isdigit():
            try: b=os.readlink(f'/proc/{x}/exe')
            except OSError: continue
            if b==V: o.append(x)
    return o
def settle():
    t=time.time()
    while left(): assert time.time()-t<200; time.sleep(.1)
def fresh():
    shutil.rmtree(H,ignore_errors=True); shutil.copytree(WH,H,symlinks=True)
def build(p,mark,prof=False,extra=(),src=None):
    for x in glob.glob(f'{D}/out-*'): shutil.rmtree(x) if os.path.isdir(x) else os.remove(x)
    f=f'{T}/examples/{p}.velt'; s=src or SRC[p]; i=s.index('console.log('); open(f,'w').write(s[:i]+f'console.log("{mark}"); '+s[i:])
    b=time.perf_counter(); q=subprocess.run([V,'build',f,'-o',f'{D}/out-{os.path.basename(p)}',*extra],cwd=T+'/examples',env=env(prof),capture_output=True,text=True); w=(time.perf_counter()-b)*1000
    open(f,'w').write(SRC[p]); assert q.returncode==0,q.stderr[-2000:]
    settle(); return w,q.stderr
def counted(): return set(f for f in glob.glob(H+'/**/counted/**',recursive=True) if os.path.isfile(f))
def passes(o): return [float(m) for m in re.findall(r'^velt-lower: pass \d+: ([\d.]+) ms, \d+ functions',o,re.M)]
SRC={p:open(f'{T}/examples/{p}.velt').read() for p in set(PS+DONORS)}
if __name__=='__main__':
    if not os.path.isdir(WH):
        shutil.rmtree(H,ignore_errors=True); os.makedirs(H); t=time.time(); q=subprocess.run([V,'cache','warm'],env=env(),capture_output=True,text=True); settle(); print('warm',q.returncode,round(time.time()-t,1),q.stderr[-400:]); assert q.returncode==0; os.rename(H,WH)
    # The key is the compiler, target, std and the entry file's path: a donor's source built at the program's path leaves its entry there.
    for p in PS:
        for d in set(PS+DONORS):
            k=f'{D}/counted-{p}-from-{d}'
            if d!=p and d not in DONORS or os.path.isdir(k): continue
            fresh(); build(p,'x',src=SRC[d]); shutil.copytree(glob.glob(H+'/.velt/build-cache/v*/counted')[0],k)
    for p in PS:
        for how in ['none']+[d for d in DONORS if d!=p]+[p]:
            def put():
                fresh()
                c=glob.glob(H+'/.velt/build-cache/v*/counted')[0]
                if how!='none': shutil.rmtree(c); shutil.copytree(f'{D}/counted-{p}-from-{how}',c)
            put(); _,o=build(p,'prof',True); open(f'{D}/prof-{p}-{how}.txt','w').write(o); size=os.path.getsize(f'{D}/out-{os.path.basename(p)}')
            _,o2=build(p,'edit',True)
            ws=[]
            for n in range(N): put(); ws.append(build(p,f'r{n}')[0])
            print(f'{p:13} start {how:13} passes {passes(o)} then an edit {passes(o2)} | size {size} | build ms',round(st.median(ws)) if ws else '',[round(w) for w in ws],flush=True)
