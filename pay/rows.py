# the rows of http-server's unit in the download: a user's empty cache each time, in turn.  rows.py <n> [programs]
import subprocess as sp,os,shutil,time,sys,re,statistics as S
P='/home/user/r/pay'; T={'0.6.0':('/home/user/r/v6/dl/velt-0.6.0-x86_64-unknown-linux-gnu','old'),'without':(P+'/tw','new'),'with':(P+'/tc','new')}
base={k:v for k,v in os.environ.items() if not k.startswith('VELT_') and k!='CI'}
def env(t,c): return {**base,'VELT_HOME':P+'/home.'+('old' if t=='0.6.0' else 'new'),'VELT_BUILD_CACHE':c,'GIT_CONFIG_GLOBAL':P+'/gitconfig','VELT_CACHE_WARM':os.environ.get('PAYWARM','off')}
def run(t,c,args,d):
    a=time.perf_counter(); o=sp.run([T[t][0]+'/bin/velt',*args],cwd=d,env=env(t,c),stdout=sp.PIPE,stderr=sp.STDOUT,text=True); ms=(time.perf_counter()-a)*1000
    if o.returncode: sys.exit(f'{t} {args}: {o.stdout[-1500:]}')
    return ms
n=int(sys.argv[1]); progs=sys.argv[2:] or ['hello','todo']; res={}
def add(p,k,t,ms): res.setdefault((p,k),{}).setdefault(t,[]).append(ms)
for i in range(-1,n):
    for p in progs:
        ts=list(T); ts=ts[i%3:]+ts[:i%3]
        for t in ts:
            d=f'{P}/{T[t][1]}/{p}'; c=f'{P}/c/{t}'
            def fresh():
                assert c.startswith(P+'/c/'); shutil.rmtree(c,ignore_errors=True); os.makedirs(c)
            def m(k,*a):
                ms=run(t,c,a,d)
                if i>=0: add(p,k,t,ms)
            fresh(); m('first check','check','main.velt')
            fresh(); m('first debug build','build','main.velt','-o',P+'/x.'+t)
            f=d+'/main.velt'; s=re.sub(r'\nconst edit_ = \d+;\n$','\n',open(f).read()); open(f,'w').write(s+f'\nconst edit_ = {time.time_ns()%10**9};\n')
            m('build after an edit','build','main.velt','-o',P+'/x.'+t)
            fresh(); m('first release build','build','--release','main.velt','-o',P+'/x.'+t)
for (p,k),r in res.items():
    md={t:S.median(v) for t,v in r.items()}
    print(f"{p:6} {k:20} "+'  '.join(f"{t} {md[t]:6.0f} [{min(r[t]):.0f}-{max(r[t]):.0f}]" for t in T)+f"   with/without {md['with']/md['without']:.3f}")
