"""edits.py <rounds>: builds after one edited line inside a function, the compilers in turn; each program run and its answer checked"""
import subprocess, os, sys, json, re, statistics as st, time, resource, shutil, signal
D='/home/user/b9'; rounds=int(sys.argv[1]); R=D+'/r060/velt-0.6.0-x86_64-unknown-linux-gnu'
P={'http_hello':('examples/http_hello.velt',8080),'todo-api':('examples/todo_api.velt',8090),'chat-app':('examples/apps/chat/src/main.velt',8123),'chat-server':('bench/chat/velt/server.velt',8124)}
# name: compiler, launcher, tree, std, share, cache, environment
C={'0.6.0':(R+'/bin/velt',None,D+'/v060tree',R+'/std',R+'/share/velt','e-060',{}),
 'main':(D+'/rmain/velt',D+'/tr/cli-main',D+'/maintree',D+'/maintree/std',D+'/maintree/share/velt','e-main',{'VELT_UNITS':'off'}),
 'main+unit':(D+'/rmain/velt',D+'/tr/cli-main',D+'/maintree',D+'/maintree/std',D+'/maintree/share/velt','e-mainu',{'VELT_UNITS':'auto'}),
 'trial+unit':(D+'/rtrial/velt',D+'/tr/cli-trial',D+'/tip',D+'/tip/std',D+'/tip/share/velt','e-trialu',{'VELT_UNITS':'auto'}),
 'trial+pkgs':(D+'/rtrial/velt',D+'/tr/cli-trial',D+'/tip',D+'/tip/std',D+'/tip/share/velt','e-trialp',{'VELT_UNITS':'auto','VELT_UNITS_PACKAGES':'all'})}
S=('parse','sema','lower','verify','std cache','optimize','compile','codegen','link')
def env(c,more={}):
    v,cli,tree,std,share,cache,e=C[c]
    x={k:w for k,w in os.environ.items() if not k.startswith('VELT_') or k=='VELT_ZIG'}
    if cli: x.update(VELT_CLI=cli,VELT_COMPILER=v)
    return dict(x,VELT_STD=std,VELT_SHARE=share,VELT_BUILD_CACHE=f'{D}/{cache}',VELT_HOME=f'{D}/{cache}-home',VELT_NATIVE_FROM_SOURCE='1',VELT_UNITS_SAY='1',VELT_STD_OBJECT_STATS='1',**{**e,**more})
def build(c,p,more={}):
    v,_,tree=C[c][:3]; out=f'{D}/tr/e-{c}-{p}'
    r0=resource.getrusage(resource.RUSAGE_CHILDREN); b=time.perf_counter()
    q=subprocess.run([v,'build',f'{tree}/{P[p][0]}','-o',out,'--timings'],cwd=tree,env=env(c,more),capture_output=True,text=True)
    w=(time.perf_counter()-b)*1000; r1=resource.getrusage(resource.RUSAGE_CHILDREN)
    assert q.returncode==0,(c,p,q.stderr[-1500:])
    r={'wall':w,'cpu':(r1.ru_utime+r1.ru_stime-r0.ru_utime-r0.ru_stime)*1000,'size':os.path.getsize(out)}
    for s in S:
        m=re.findall(r'^velt: '+s+r'\s+([\d.]+) ms',q.stderr,re.M); r[s]=float(m[-1]) if m else 0.
    u=re.findall(r"std's unit loaded from disk \((\d+)",q.stderr); r['unit']=int(u[-1]) if u else 0
    r['no_pkgs']="no unit on disk with the program's packages" in q.stderr
    r['tls']=len(re.findall(r'std/net/tls/\S+: object found',q.stderr)); r['made']=len(re.findall(r'object (?:made|missing|not found)',q.stderr))
    m=re.search(r'(\d+) of (\d+) functions from the build cache',q.stderr); r['kept']=m[0].split(' functions')[0] if m else '-'
    return r,q.stderr
def curl(*a): return subprocess.run(['curl','-s','--noproxy','*','-m5',*a],capture_output=True,text=True).stdout
WS='const w=new WebSocket("ws://127.0.0.1:8123/chat?name=ann");w.onmessage=m=>{console.log(m.data);process.exit()};w.onopen=()=>w.send("hi");w.onerror=()=>process.exit(1);setTimeout(()=>process.exit(2),4000)'
def answers(c,p,mark):
    "the program is started, asked, and stopped; what it printed has the edited line"
    port=P[p][1]; w=f'{D}/tmp/run'; shutil.rmtree(w,ignore_errors=True); os.makedirs(w); a=[f'{D}/tr/e-{c}-{p}']+{'chat-app':['serve','--port',str(port)],'chat-server':[str(port)]}.get(p,[])
    log=open(w+'/log','w'); q=subprocess.Popen(a,cwd=w,stdout=log,stderr=log,env=dict(os.environ,DB=w+'/chat.db')); time.sleep(.7)
    try:
        if p=='http_hello': ok=curl(f'http://127.0.0.1:{port}/')=='Hello, World!'
        elif p=='todo-api':
            one=curl('-XPOST','-H','content-type: application/json','-d','{"title":"a"}',f'http://127.0.0.1:{port}/todos'); ok='"title":"a"' in one and '"title":"a"' in curl(f'http://127.0.0.1:{port}/todos')
        elif p=='chat-app': ok='is not valid JSON' in subprocess.run(['node','-e',WS],capture_output=True,text=True).stdout or 'error' in subprocess.run(['node','-e',WS],capture_output=True,text=True).stdout
        else: ok='56/56 checks passed' in subprocess.run(['python3',C[c][2]+'/bench/chat/smoke.py',str(port)],capture_output=True,text=True,env=dict(os.environ,no_proxy='*')).stdout
        alive=q.poll() is None
    finally: q.send_signal(signal.SIGTERM); q.wait(); log.close()
    said=open(w+'/log').read(); assert ok and alive and mark in said,(c,p,mark,ok,alive,said[-500:])
def edited(c,p,mark):
    f=f'{C[c][2]}/{P[p][0]}'; s=T[f]; i=s.index('console.log('); assert s[s.rindex('\n',0,i)+1:i].strip()=='' and s[i-1]==' ',f
    open(f,'w').write(s[:i]+f'console.log("{mark}"); '+s[i:])
if __name__=='__main__':
    T={f'{t}/{p}':open(f'{t}/{p}').read() for t in {c[2] for c in C.values()} for p,_ in P.values()}; res={}; names=list(C)
    try:
        for p in P:
            R_={c:[] for c in C}
            for c in C:
                if c=='trial+pkgs': build(c,p,{'VELT_UNITS':'2','VELT_UNITS_DISK':f'{D}/{C[c][5]}/v5/std-unit/own','VELT_UNITS_MAKE':'1'})
                build(c,p); edited(c,p,'before'); build(c,p); answers(c,p,'before')
            for n in range(rounds):
                for c in names[n%len(names):]+names[:n%len(names)]:
                    edited(c,p,f'edit {n}'); r,_=build(c,p); R_[c].append(r); answers(c,p,f'edit {n}')
            res[p]=R_; json.dump(res,open(D+'/edits.json','w'))
            for c in C:
                r=R_[c]; m=lambda k: st.median(x[k] for x in r)
                print(f"{p:12}{c:11} n={len(r)} wall {m('wall'):5.0f} best {min(x['wall'] for x in r):5.0f} cpu {m('cpu'):5.0f} | "+' '.join(f'{k} {m(k):.0f}' for k in S)+f" | {r[-1]['size']//1024} KB unit {sorted({x['unit'] for x in r})} pkgs-missing {any(x['no_pkgs'] for x in r)} tls {r[-1]['tls']} kept {r[-1]['kept']}",flush=True)
    finally:
        for f,s in T.items(): open(f,'w').write(s)
    print('done')
