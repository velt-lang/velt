"""warm5.py: the installer's warm-up alone, 5 times each in turn, an empty home every time"""
import subprocess,os,shutil,time,statistics as st,re
D='/home/user/b9'; V={'0.6.0':D+'/r060/velt-0.6.0-x86_64-unknown-linux-gnu/bin/velt','#7683':D+'/pk/r7683/bin/velt'}; A={v:[] for v in V}
for n in range(5):
    for v in (list(V) if n%2 else list(V)[::-1]):
        h=D+'/tmp/w5'; shutil.rmtree(h,ignore_errors=True); os.makedirs(h); e={k:os.environ[k] for k in ('PATH','VELT_ZIG')}; e['HOME']=h
        t=time.time(); q=subprocess.run([V[v],'cache','warm'],env=e,capture_output=True,text=True); A[v].append(time.time()-t); assert q.returncode==0,q.stderr[-500:]
        size=sum(os.path.getsize(os.path.join(d,f)) for d,_,fs in os.walk(h) for f in fs); print(v,round(A[v][-1],1),'s',size//2**20,'MB',q.stderr.strip()[-80:],flush=True)
for v in V: print(v,'median',round(st.median(A[v]),1),'from',round(min(A[v]),1),'to',round(max(A[v]),1))
