"""starts.py <zig> <seconds>: starts zig again and again, four at a time, and says which starts stood still for 60 s, with their processor time."""
import subprocess,sys,time,threading,os,tempfile,collections
zig,secs=sys.argv[1],float(sys.argv[2]); d=tempfile.mkdtemp(); src=os.path.join(d,'t.c'); open(src,'w').write('int f(int x){return x+1;}\n')
N=collections.Counter(); T=collections.defaultdict(list); lock=threading.Lock(); end=time.time()+secs
def one(kind,k):
    out=os.path.join(d,f'{k}.o')
    a={'version':[zig,'version'],'clang':[zig,'clang','--version'],'cc':[zig,'cc','-target','aarch64-linux-gnu','-c',src,'-o',out]}[kind]
    e=dict(os.environ,ZIG_GLOBAL_CACHE_DIR=os.path.join(d,'g'),ZIG_LOCAL_CACHE_DIR=os.path.join(d,'l'))
    t=time.time(); p=subprocess.Popen(a,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.PIPE,env=e)
    try: _,err=p.communicate(timeout=60); r='ok' if p.returncode==0 else 'FAILED'; more='' if r=='ok' else err.decode(errors='replace')[-300:]
    except subprocess.TimeoutExpired:
        q=subprocess.run(['powershell','-NoProfile','-Command',f'(Get-Process -Id {p.pid}).TotalProcessorTime.TotalMilliseconds'],capture_output=True,text=True); p.kill(); p.communicate(); r='STOOD STILL'; more=f'processor time {q.stdout.strip()} ms'
    with lock:
        N[kind,r]+=1; r=='ok' and T[kind].append(time.time()-t)
        if r!='ok': print(kind,k,r,more,flush=True)
def work(w):
    k=0
    while time.time()<end: one(('version','clang','cc')[k%3],f'{w}-{k}'); k+=1
ts=[threading.Thread(target=work,args=(w,)) for w in range(4)]; [t.start() for t in ts]; [t.join() for t in ts]
print(os.path.basename(os.path.dirname(zig)))
for k,v in sorted(N.items()): print(*k,v)
for k,v in T.items(): v.sort(); print(k,'median',round(v[len(v)//2]*1000),'ms, longest',round(v[-1],1),'s')
