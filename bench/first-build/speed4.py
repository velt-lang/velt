"""speed.py <N>: instructions a request of the executables a FIRST debug build gives in each side's warmed home, one worker; cachegrind at N and 4N requests on one connection, the difference over 3N"""
import sys,os,http.client; NQ=int(sys.argv[1]); s=open('/home/user/b9/rows.py').read(); i=s.index("for p in os.environ.get("); sys.argv=['x','0']; exec(s[:i])
E1=env
def env(c,p,stats=False):
    e=E1(c,p,stats); e.update({'VELT_COUNTED_START':'off'} if c=='headoff' and FIRST else {}); return e
FIRST=True
SIDES['headoff']=SIDES['head']; L=['head','headoff']
K={c:sorted(glob.glob(W+'/keep-*-head'))[-1] for c in L}
def count(exe,p,n,w):
    port=P[p][1]; q=subprocess.Popen(['valgrind','--tool=cachegrind','--cache-sim=no','--cachegrind-out-file=/dev/null',exe],cwd=w,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE,text=True,env=dict(os.environ,VELT_THREADS='1'))
    path={'http_hello':'/','regex-server':'/years/12','log-server':'/counts'}[p]
    for _ in range(200):
        try: h=http.client.HTTPConnection('127.0.0.1',port,timeout=60); h.request('GET',path); h.getresponse().read(); break
        except OSError: time.sleep(.1)
    for _ in range(n): h.request('GET',path); r=h.getresponse(); b=r.read(); assert r.status==200,(r.status,b)
    q.send_signal(signal.SIGTERM); e=q.communicate()[1]; return int(re.search(r'I\s+refs:\s+([\d,]+)',e)[1].replace(',',''))
for p in os.environ['PROGS'].split(','):
    for c in L:
        SRC[c,p]=open(f'{tree(c)}/{P[p][0]}').read()
        if os.path.exists(W+'/home'): k+=1; os.rename(W+'/home',f'{W}/s-{stamp}-{k}')
        shutil.copytree(K[c],W+'/home',symlinks=True)
        try:
            with turn(c): subprocess.run([SIDES[c],'install'],cwd=f'{PROG}/examples',env=env(c,p),capture_output=True); settle(); FIRST=True; [os.remove(x) for x in glob.glob(f'{D}/tr/{c}-{p}*') if os.path.isfile(x)]; go(c,p,'speed'); settle(); shutil.copy2(f'{D}/tr/{c}-{p}',f'{D}/tr/first-{c}-{p}'); FIRST=False; go(c,p,'after an edit'); settle()
        finally: open(f'{tree(c)}/{P[p][0]}','w').write(SRC[c,p])
        exe=f'{D}/tr/{c}-{p}'; w=D+'/tmp/sp'; os.makedirs(w,exist_ok=True); open(w+'/notes.txt','w').write('from 1999 to 2024, 7 times'); open(w+'/access.log','w').write('a.example GET /x 200 12ms\nb.example POST /y 503 90ms\n')
        for what,exe in (('first build',f'{D}/tr/first-{c}-{p}'),('after an edit',exe)):
            v=[(count(exe,p,4*NQ,w)-count(exe,p,NQ,w))/(3*NQ) for _ in range(3)]; print(p,c,what,'instructions a request',[round(x) for x in v],'size',os.path.getsize(exe),flush=True)
