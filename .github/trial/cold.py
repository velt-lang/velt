"""cold.py <zig> <seconds>: as a CI job meets zig: a new copy of zig.exe and empty caches each time, which builds the C runtime, six at a time; which stood still for 240 s, with their processor time."""
import subprocess,sys,time,threading,os,tempfile,collections,shutil
zig,secs=sys.argv[1],float(sys.argv[2]); lib=os.path.join(os.path.dirname(zig),'lib'); base=tempfile.mkdtemp(); N=collections.Counter(); T=collections.defaultdict(list); lock=threading.Lock(); end=time.time()+secs
def run(kind,a,e,name):
    t=time.time(); p=subprocess.Popen(a,stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE,env=e)
    try: _,err=p.communicate(timeout=240); r='ok' if p.returncode==0 else 'FAILED'; more='' if r=='ok' else err.decode(errors='replace')[-300:]
    except subprocess.TimeoutExpired:
        q=subprocess.run(['powershell','-NoProfile','-Command',"Get-Process zig | ForEach-Object { \"$($_.Id) $($_.TotalProcessorTime.TotalMilliseconds) ms $($_.Path)\" }"],capture_output=True,text=True); p.kill(); p.communicate(); r='STOOD STILL'; more=f'pid {p.pid}; zig processes: '+q.stdout.strip().replace('\n',' | ')
    with lock:
        N[kind,r]+=1; r=='ok' and T[kind].append(time.time()-t)
        if r!='ok': print(kind,name,r,more,flush=True)
def work(w):
    k=0
    while time.time()<end:
        d=os.path.join(base,f'{w}-{k}'); os.makedirs(d); exe=os.path.join(d,'zig.exe'); shutil.copyfile(zig,exe); src=os.path.join(d,'t.c'); open(src,'w').write('#include <stdio.h>\nint main(void){puts("x");return 0;}\n')
        e=dict(os.environ,ZIG_LIB_DIR=lib,ZIG_GLOBAL_CACHE_DIR=os.path.join(d,'g'),ZIG_LOCAL_CACHE_DIR=os.path.join(d,'l'))
        run('first start',[exe,'version'],e,d)
        run('C runtime',[exe,'cc','-target','aarch64-windows-gnu',src,'-o',os.path.join(d,'t.exe')],e,d)
        for i in range(4): run('cc',[exe,'cc','-target','aarch64-linux-gnu','-c',src,'-o',os.path.join(d,'t.o')],e,d)
        shutil.rmtree(d,ignore_errors=True); k+=1
ts=[threading.Thread(target=work,args=(w,)) for w in range(6)]; [t.start() for t in ts]; [t.join() for t in ts]
print(os.path.basename(os.path.dirname(zig)))
for k,v in sorted(N.items()): print(*k,v)
for k,v in T.items(): v.sort(); print(k,'median',round(v[len(v)//2],2),'s, longest',round(v[-1],1),'s')
