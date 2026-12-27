"""bench.py <rounds> <kinds> <programs> [tag]: 0.6.0, a copy of it (the control), the join, and the join with the
packages' unit, in turn; every program at one path ($D/prog: each side's tree is renamed to it for its turn), each
side its own home, warmed by its own velt. kinds: edit,check. A build's line is new text each time, and the program
is run and must print it. No process of a velt may be left when a turn begins."""
import subprocess,os,sys,json,re,time,resource,shutil,signal,glob,statistics as st
D='/home/user/b9'; N=int(sys.argv[1]); KINDS=sys.argv[2].split(','); PS=sys.argv[3].split(','); TAG=sys.argv[4] if len(sys.argv)>4 else 'x'
R=D+'/r060/velt-0.6.0-x86_64-unknown-linux-gnu/bin/velt'; J=os.environ.get('JOIN',D+'/pk/join')+'/bin/velt'
SIDES=dict(s.split('=') for s in os.environ['SIDES'].split()) if 'SIDES' in os.environ else {'0.6.0':R,'0.6.0b':R,'join':J,'join+p':J}
P={'http_hello':('examples/http_hello.velt',8080),'todo-api':('examples/todo_api.velt',8090),'chat-server':('bench/chat/velt/server.velt',8124),'regex-server':('examples/regex_server.velt',8070),'log-server':('examples/log_server.velt',8060),**{k:(f'small/{k}.velt',0) for k in ('hello','wordfreq','regex','readfile')}}
Z=glob.glob(D+'/zighome/cache/zig/*/*/zig')[0]; PROG=D+'/prog'; BINS=(D+'/r060/',D+'/pk/')
tree=lambda c:f'{D}/T/{c}'; home=lambda c:f'{D}/H/{c}'
def env(c,p,stats=False):
    e={k:os.environ[k] for k in ('PATH','LANG','HTTPS_PROXY','https_proxy','SSL_CERT_FILE','GIT_SSL_CAINFO','CURL_CA_BUNDLE') if k in os.environ}
    e.update(HOME=home(c),TMPDIR=D+'/tmp',VELT_ZIG=Z,VELT_UNITS_SAY='1')
    if stats: e['VELT_STD_OBJECT_STATS']='1'
    if p=='chat-server': e['VELT_NATIVE_FROM_SOURCE']='1'
    if c=='j2one': e['VELT_STD_OBJECT']='1'
    if c=='j2ni': e['VELT_STD_OBJECT']='noinline'
    if c=='j2auto': e['VELT_UNITS']='auto'
    if c=='0.6.0z': e['VELT_CLANG']=D+'/zigclang'
    if c.endswith('-always'): e['VELT_UNITS']='always'
    elif c in ('new+p','fin+p','rx+p','b17+p','j2+p'): e.update(VELT_UNITS_RELEASE='v0.6.0',GIT_CONFIG_GLOBAL=D+'/gitconfig-'+c.split('+')[0])
    elif '+' in c: e.update(VELT_UNITS_PACKAGES='all' if '+a' in c else '1',GIT_CONFIG_GLOBAL=D+('/gitconfig-page' if c.startswith('page') else '/gitconfig-p'))
    e.update(XENV); return e
def left():
    "the velt processes there are"
    out=[]
    for x in os.listdir('/proc'):
        if x.isdigit():
            try: b=os.readlink(f'/proc/{x}/exe')
            except OSError: continue
            if b.startswith(BINS): out.append((x,b,open(f'/proc/{x}/cmdline').read().replace('\0',' ')))
    return out
class turn:
    def __init__(s,c): s.c=c
    def __enter__(s): assert not os.path.exists(PROG); os.rename(tree(s.c),PROG)
    def __exit__(s,*a): os.rename(PROG,tree(s.c))
def run(c,p,cmd,extra=(),stats=False):
    f=f'{PROG}/{P[p][0]}'; a=[SIDES[c],cmd,f,*extra]; l=left(); assert not l,l
    r0=resource.getrusage(resource.RUSAGE_CHILDREN); b=time.perf_counter()
    q=subprocess.Popen(a,cwd=os.path.dirname(f),env=env(c,p,stats),stdout=subprocess.PIPE,stderr=subprocess.STDOUT,text=True); o=q.stdout.read(); q.wait(); w=(time.perf_counter()-b)*1000
    r1=resource.getrusage(resource.RUSAGE_CHILDREN); assert q.returncode==0,(c,p,cmd,q.returncode,o[-3000:])
    r={'wall':w,'cpu':(r1.ru_utime+r1.ru_stime-r0.ru_utime-r0.ru_stime)*1000,'left':len(left())}
    r['stages']={}
    for m in re.finditer(r'^velt: (\S.*?)\s+([\d.]+) ms',o,re.M): r['stages'][m[1]]=r['stages'].get(m[1],0)+float(m[2])
    r['units']=[l for l in o.splitlines() if 'velt-units' in l]; r['obj']=[len([l for l in o.splitlines() if 'object found' in l]),len([l for l in o.splitlines() if 'std cache: links' in l]),[l for l in o.splitlines() if 'left in the program' in l]]; return r,o
def settle(limit=300):
    t=time.time()
    while left():
        assert time.time()-t<limit,left(); time.sleep(.2)
    return round(time.time()-t,1)
XENV={}
SRC={}
def edit(c,p,mark):
    f=f'{PROG}/{P[p][0]}'; s=SRC[c,p]; i=s.index('console.log('); open(f,'w').write(s[:i]+f'console.log("{mark}"); '+s[i:])
def curl(*a): return subprocess.run(['curl','-s','--noproxy','*','-m5',*a],capture_output=True,text=True).stdout
def answers(c,p,mark):
    port=P[p][1]; w=D+'/tmp/run'; shutil.rmtree(w,ignore_errors=True); os.makedirs(w); out=f'{D}/tr/{c}-{p}'
    if not port:
        q=subprocess.run([out],cwd=PROG,capture_output=True,text=True); assert q.returncode==0 and mark in q.stdout,(c,p,mark,q); return q.stdout.replace(mark,'')
    log=open(w+'/log','w'); q=subprocess.Popen([out]+([str(port)] if p=='chat-server' else []),cwd=w,stdout=log,stderr=log,env=dict(os.environ,DB=w+'/chat.db')); time.sleep(.4)
    try:
        if p=='http_hello': ok=curl(f'http://127.0.0.1:{port}/')=='Hello, World!'
        elif p=='regex-server': open(w+'/notes.txt','w').write('from 1999 to 2024, 7 times'); ok=curl(f'http://127.0.0.1:{port}/years/12')=='{"page":"12","years":["1999","2024"],"text":"from N to N, N times"}' and curl(f'http://127.0.0.1:{port}/x')=='not found'
        elif p=='log-server': u=f'http://127.0.0.1:{port}'; curl('-XPUT','-d','a.example  GET /x 200 12ms',u+'/lines'); curl('-XPUT','-d','b.example POST /y 503 90ms',u+'/lines/'); ok=curl('-XPUT','-d','no',u+'/lines')=='not a line' and curl(u+'/counts')=='{"lines":2,"errors":1,"slowest":90,"hosts":["a.example","b.example"]}'
        elif p=='todo-api': ok='"title":"a"' in curl('-XPOST','-H','content-type: application/json','-d','{"title":"a"}',f'http://127.0.0.1:{port}/todos') and '"title":"a"' in curl(f'http://127.0.0.1:{port}/todos')
        else: s=subprocess.run(['python3',PROG+'/bench/chat/smoke.py',str(port)],capture_output=True,text=True,env=dict(os.environ,no_proxy='*')).stdout; ok='56/56 checks passed' in s
        alive=q.poll() is None
    finally: q.send_signal(signal.SIGTERM); q.wait(); log.close()
    said=open(w+'/log').read(); assert ok and alive and mark in said,(c,p,mark,ok,alive,said[-500:])
def quart(x): x=sorted(x); n=len(x); return x[n//4],st.median(x),x[(3*n)//4]
def report(p,k,A):
    b=next(iter(A.values())); print(f'\n{p} {k}, {len(b)} rounds (load {os.getloadavg()[0]:.1f})')
    for c,r in A.items():
        w=[y['wall'] for y in r]; lo,md,hi=quart([y['wall']/x['wall']*100-100 for x,y in zip(b,r)]); print(f"  {c:8} median {st.median(w):6.0f} best {min(w):6.0f} cpu {st.median(y['cpu'] for y in r):6.0f} | against the first: median {(st.median(w)/st.median(x['wall'] for x in b)-1)*100:+6.1f}% best {(min(w)/min(x['wall'] for x in b)-1)*100:+6.1f}% pairs {lo:+.1f} .. {md:+.1f} .. {hi:+.1f}% | makers left {sum(y['left'] for y in r)}")
    for c,r in A.items():
        ss=[]
        for y in r: ss+= [s for s in y['stages'] if s not in ss]
        print(f'  {c:8} '+' '.join(f"{s} {st.median(y['stages'].get(s,0) for y in r):.1f}" for s in ss))
        said={re.sub(r'[0-9a-f]{12,}','#',' / '.join(y['units'])) for y in r}; print('     units said:',len(said),'kinds;',[x[:600] for x in list(said)[:2]])
    sys.stdout.flush()
def main():
    for c in SIDES:
        if not os.path.isdir(home(c)):
            os.makedirs(home(c)); t=time.time(); q=subprocess.run([SIDES[c],'cache','warm'],env=env(c,'',True),capture_output=True,text=True); print(c,'warm-up rc',q.returncode,round(time.time()-t,1),'s, then makers',settle(),'s',q.stderr.strip()[-200:],flush=True); assert q.returncode==0
    for p in PS:
        for c in SIDES: SRC[c,p]=open(f'{tree(c)}/{P[p][0]}').read()
    res={}; stamp=str(int(time.time()))[-6:]
    try:
        for p in PS:
            out=lambda c:('-o',f'{D}/tr/{c}-{p}','--timings')
            for c in SIDES:
                # twice: the first may start a maker of a unit, which is waited for
                for i in range(3):
                    with turn(c): edit(c,p,f'before {i} {stamp}'); r,o=run(c,p,'build',out(c),True); answers(c,p,f'before {i} {stamp}'); s=settle()
                    print(p,c,'before',i,round(r['wall']),'ms; maker',r['left'],s,'s;',r['units'],r['obj'],flush=True)
            for k in KINDS:
                A={c:[] for c in SIDES}; L=list(SIDES)
                for n in range(-1,N):
                    o=L[n%len(L):]+L[:n%len(L)]; o=o[::-1] if (n//len(L))%2 else o
                    for c in o:
                        m=f'{k} {n} {stamp}'
                        with turn(c):
                            edit(c,p,m)
                            if k=='edit': r,_=run(c,p,'build',out(c)); answers(c,p,m)
                            else: r,_=run(c,p,'check')
                            s=settle(); r['settled']=s
                        if n>=0: A[c].append(r)
                res[f'{p}|{k}']=A; json.dump(res,open(f'{D}/out-{TAG}.json','w')); report(p,k,A)
    finally:
        if os.path.exists(PROG): print('PROG left',flush=True)
        for (c,p),s in SRC.items(): open(f'{tree(c)}/{P[p][0]}','w').write(s)
    print('BENCHEND',flush=True)
if __name__=='__main__': main()
