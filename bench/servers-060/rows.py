"""rows.py rows <rounds> <secs> <workers> <conns,..> <row,..|all> <tag>   |   rows.py mem <rounds> <workers> <tag>   |   rows.py table <tag>..
SIDES=a0,b0,n7. Server on cores 0..workers-1 (VELT_THREADS=workers), generator (one thread) on core 3.
Each round starts every side's servers anew; for each row the sides run one after the other in a new random order."""
import os,sys,time,json,subprocess,random,re,hashlib,signal,statistics as st,urllib.request,ssl
R='/root/r'; S=R+'/s'; SIDES=os.environ.get('SIDES','a0,b0,n7').split(',')
GENCPU='3'
ROWS={'plaintext':('bench','/plaintext'),'json':('bench','/json'),'page':('bench','/page'),'page-const':('bench','/page-const'),
 'post':('bench','/order'),'file':('bench','/file'),'shop-product':('shop-api','/products/123'),
 'shop-list':('shop-api','/products?q=waterproof&inStock=true&category=coffee'),'todo-list':('todo-api','/todos?done=false'),
 'shop-one':('shop-api','/products/1'),'ws':('bench','/ws'),'tls':('tls','/plaintext'),'tls-new':('tls','/plaintext'),'new':('bench','/plaintext')}
port=[12000+random.randrange(18000)]
def stat(pid):
    u=s=0
    f=open(f'/proc/{pid}/stat').read().rsplit(')',1)[1].split(); u,s=int(f[11]),int(f[12])
    ns=0
    for t in os.listdir(f'/proc/{pid}/task'):
        try: ns+=int(open(f'/proc/{pid}/task/{t}/schedstat').read().split()[0])
        except OSError: pass
    return ns,u,s
def start(side,prog,w):
    port[0]=12000+(port[0]-11999)%20000; p=port[0]; exe='bench' if prog=='tls' else prog
    env={'PATH':os.environ['PATH'],'VELT_THREADS':str(w),'PORT':str(p),'TODO_DB':f'{S}/{side}/tmp/todo-{p}.json','HOME':S+'/'+side+'/home',**{k:v for k,v in os.environ.items() if k.startswith(('SHOP_','VELT_SCHED'))}}
    a=[f'{S}/{side}/run/{exe}']
    if exe=='bench': a+=[str(p),R+'/load/file.css']
    if prog=='tls': a+=[R+'/pem/cert.pem',R+'/pem/key.pem']
    q=subprocess.Popen(['taskset','-c','0-%d'%(w-1) if w>1 else '0',*a],env=env,stdout=subprocess.DEVNULL,stderr=open(f'{S}/{side}/tmp/err-{prog}','w'),start_new_session=True)
    for i in range(200):
        try: fetch(prog,p,'/health' if prog!='todo-api' else '/todos'); break
        except OSError: time.sleep(.05)
    else: raise SystemExit(f'{side} {prog} did not start')
    if prog=='todo-api':
        for i in range(20): fetch(prog,p,'/todos',json.dumps({'title':f'Write the report {i}','priority':'high','tags':['work','week']}).encode())
    return q,p
CTX=ssl.create_default_context(); CTX.check_hostname=False; CTX.verify_mode=ssl.CERT_NONE
def fetch(prog,p,path,data=None):
    h='https' if prog=='tls' else 'http'
    try:
        r=urllib.request.urlopen(urllib.request.Request(f'{h}://127.0.0.1:{p}{path}',data=data,headers={'content-type':'application/json'}),timeout=5,context=CTX if h=='https' else None); return r.status,r.read()
    except urllib.error.HTTPError as e: return e.code,e.read()
ORDER=re.search(r"wrk.body = '(.*)'",open(R+'/load/order.lua').read()).group(1).encode()
def load(row,p,conns,secs):
    prog,path=ROWS[row]
    if row=='ws':
        o=subprocess.run(['taskset','-c',GENCPU,R+'/load/wsload',str(p),str(conns),str(secs)],capture_output=True,text=True).stdout.split()
        return dict(n=int(o[0]),rps=float(o[1]),p50=int(o[2]),p99=int(o[3]),err=int(o[4]))
    c=['taskset','-c',GENCPU,'wrk','-t1',f'-c{conns}',f'-d{secs}s','--latency','--timeout','5s']
    if row=='post': c+=['-s',R+'/load/order.lua']
    if row in('new','tls-new'): c+=['-H','Connection: close']
    o=subprocess.run(c+[f"{'https' if prog=='tls' else 'http'}://127.0.0.1:{p}{path}"],capture_output=True,text=True).stdout
    def us(x): m=re.search(x+r'%\s+([\d.]+)(us|ms|s)\b',o); return float(m[1])*{'us':1,'ms':1e3,'s':1e6}[m[2]]
    n=int(re.search(r'(\d+) requests in',o)[1]); e=re.search(r'Socket errors: (.*)',o); bad=re.search(r'Non-2xx.*: (\d+)',o)
    return dict(n=n,rps=float(re.search(r'Requests/sec:\s+([\d.]+)',o)[1]),p50=us('50'),p99=us('99'),err=int(bad[1]) if bad else 0,sock=e[1] if e else '')
def stop(q):
    os.killpg(q.pid,signal.SIGKILL); q.wait()
def rows(rounds,secs,w,conns,names,tag):
    names=[n for n in ROWS if n!='shop-one'] if names=='all' else names.split(','); out=open(f'{R}/rows-{tag}.jsonl','a')
    progs=sorted({ROWS[n][0] for n in names})
    for r in range(rounds):
        sv={(s,g):start(s,g,w) for s in SIDES for g in progs}
        if r==0:
            for n in names:
                if n=='ws': continue
                g,path=ROWS[n]; h={}
                for s in SIDES:
                    c,b=fetch(g,sv[s,g][1],path,ORDER if n=='post' else None); h[s]=(c,len(b),hashlib.sha256(b).hexdigest()[:8])
                print(n,h[SIDES[0]] if len(set(h.values()))==1 else ('DIFFERENT',h),flush=True)
        for n in names:
            g=ROWS[n][0]
            for c in conns:
                for s in random.sample(SIDES,len(SIDES)):
                    q,p=sv[s,g]; time.sleep(.05)
                    b=stat(q.pid); g0=os.times(); t0=time.time(); x=load(n,p,c,secs); t=time.time()-t0; g1=os.times(); e=stat(q.pid)
                    x.update(row=n,conns=c,workers=w,side=s,round=r,cpu=(e[0]-b[0])/1e3/max(1,x['n']),sys=(e[2]-b[2])/max(1,e[1]+e[2]-b[1]-b[2]),busy=(e[0]-b[0])/1e9/t,gen=(g1[2]+g1[3]-g0[2]-g0[3])/t)
                    out.write(json.dumps(x)+'\n'); out.flush()
        for q,_ in sv.values(): stop(q)
def pss(pid):
    d=dict(re.findall(r'^(\w+):\s+(\d+) kB',open(f'/proc/{pid}/smaps_rollup').read(),re.M)); return int(d['Pss']),int(d['Pss_Anon'])
def mem(rounds,w,tag):
    out=open(f'{R}/mem-{tag}.jsonl','a')
    for r in range(rounds):
        for g,row in(('bench','plaintext'),('shop-api','shop-product'),('bench','ws'),('tls','tls')):
            for s in random.sample(SIDES,len(SIDES)):
                q,p=start(s,g,w); time.sleep(.4); x=dict(prog=row,side=s,workers=w,round=r,idle=pss(q.pid))
                for c in(64,1000):
                    L=subprocess.Popen([sys.executable,'-I',__file__,'load',row,str(p),str(c)],stdout=subprocess.DEVNULL); time.sleep(1.8); x[f'load{c}']=pss(q.pid); L.wait()
                time.sleep(3); x['after']=pss(q.pid); stop(q); out.write(json.dumps(x)+'\n'); out.flush()
def ci(d,n=4000):
    d=list(d); m=sorted(st.median(random.choices(d,k=len(d))) for _ in range(n)); return st.median(d),m[int(.025*n)],m[int(.975*n)]
def table(tags):
    random.seed(1); D={}
    for t in tags:
        for l in open(f'{R}/rows-{t}.jsonl'):
            x=json.loads(l); D.setdefault((x['workers'],x['row'],x['conns']),{}).setdefault(x['side'],{})[(t,x['round'])]=x
    A=SIDES[0]; print('| row | workers | conns | v0.6.0 req/s | '+' | '.join(f'{s} req/s' for s in SIDES[1:])+' | v0.6.0 CPU us | '+' | '.join(f'{s} CPU' for s in SIDES[1:])+' | p99 us '+'/'.join(SIDES)+' | generator busy |\n|'+'---|'*(7+2*len(SIDES)-2))
    for k in sorted(D):
        d=D[k]; md=lambda s,f:st.median(x[f] for x in d[s].values()); c=[]
        for f in('rps','cpu'):
            c.append(f'{md(A,f):,.0f}' if f=='rps' else f'{md(A,f):.2f}')
            for s in SIDES[1:]:
                a,l,h=ci((d[s][r][f]/d[A][r][f]-1)*100 for r in d[A] if r in d[s]); c.append(f'{a:+.1f} % ({l:+.1f} to {h:+.1f})')
        bad=sum(x['err'] for s in d for x in d[s].values())
        print(f"| {k[1]} | {k[0]} | {k[2]} | "+' | '.join(c)+' | '+'/'.join(f"{md(s,'p99'):.0f}" for s in SIDES)+f" | {'/'.join('%.0f'%(100*md(s,'gen')) for s in SIDES)} %{' ERR %d'%bad if bad else ''} |")
def memtable(tags):
    D={}
    for t in tags:
        for l in open(f'{R}/mem-{t}.jsonl'):
            x=json.loads(l); D.setdefault((x['workers'],x['prog'],x['side']),[]).append(x)
    for k in sorted(D): print(k,len(D[k]),{f:'%d (own %d)'%tuple(st.median(x[f][i] for x in D[k]) for i in(0,1)) for f in('idle','load64','load1000','after')})
if __name__=='__main__':
    a=sys.argv
    if a[1]=='rows': rows(int(a[2]),int(a[3]),int(a[4]),[int(c) for c in a[5].split(',')],a[6],a[7])
    elif a[1]=='mem': mem(int(a[2]),int(a[3]),a[4])
    elif a[1]=='load': load(a[2],int(a[3]),int(a[4]),3)
    elif a[1]=='table': table(a[2:])
    elif a[1]=='memtable': memtable(a[2:])
