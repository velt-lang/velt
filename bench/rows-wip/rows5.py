"""rows2.py <rounds> [set] [program ...]: compilers laid out as packages, in turn; first build (fresh copy of a warm cache), after an edited line, check after an edited line, after an edit that changes a type (a new field in a record that is sent). Every built program run, its answer checked."""
import sys; R0=int(sys.argv[1]); SET=(sys.argv[2:] or ['trial'])[0]; ONLY=sys.argv[3:]; sys.argv=['x','0']; exec(open('/home/user/b9/edits.py').read().split("if __name__")[0])
PK=D+'/pk/'; U={'VELT_UNITS':'auto'}
def cfg(pk,tree,cache,e): return (f'{PK}{pk}/bin/veltc',f'{PK}{pk}/bin/velt',f'{D}/{tree}',None,None,cache,e)
SETS={'trial':{'0.6.0':(R+'/bin/velt',None,D+'/v060tree',None,None,'r-060',{}),'main':cfg('main','maintree','r-main',{'VELT_UNITS':'off'}),'main+unit':cfg('main','maintree','r-mainu',U),
  'trial+unit':cfg('trial','tip','r-trialu',U),'trial+pkgs':cfg('trial','tip','r-trialp',{**U,'VELT_UNITS_PACKAGES':'all'})},
 'tls':{'object':cfg('tls','tlstree','r-tls',U),'no object':cfg('tlsno','tlstree','r-tlsno',U),'all off':cfg('tls','tlstree','r-tlsoff',{**U,'VELT_PREBUILT_HOOKS':'0'})}}
SETS['store']={'0.6.0':SETS['trial']['0.6.0'],'path':cfg('trial','tip','r-stpath',{**U,'VELT_UNITS_PACKAGES':'all'}),'store':cfg('trial','st','r-store',{**U,'VELT_UNITS_PACKAGES':'1'})}
SETS['head']={'0.6.0':SETS['trial']['0.6.0'],'t2+pkgs':cfg('trial2','tip','r-t2p',{**U,'VELT_UNITS_PACKAGES':'all'})}
SETS['headstore']={'0.6.0':SETS['trial']['0.6.0'],'store':cfg('trial2','st','r-t2s',{**U,'VELT_UNITS_PACKAGES':'1'})}
SETS['warm']={'0.6.0':SETS['trial']['0.6.0'],'0.6.0 b':(*SETS['trial']['0.6.0'][:5],'r-060b',{}),'t3+pkgs':cfg('trial3','tip','r-t3p',{**U,'VELT_UNITS_PACKAGES':'all'})}
SETS['warmstore']={'0.6.0':SETS['trial']['0.6.0'],'0.6.0 b':(*SETS['trial']['0.6.0'][:5],'r-060b',{}),'store':cfg('trial3','st','r-t3s',{**U,'VELT_UNITS_PACKAGES':'1'})}
SETS['edits']=SETS['warm']; SETS['editsstore']=SETS['warmstore']
C=SETS[SET]
if SET=='edits': P={k:P[k] for k in ('http_hello','todo-api','chat-app')}
if SET=='editsstore': P={'chat-server':P['chat-server']}
if SET=='warm': P={k:P[k] for k in ('http_hello','todo-api','chat-app')}
if SET=='warmstore': P={'chat-server':P['chat-server']}
if SET=='head': P={k:P[k] for k in ('http_hello','todo-api','chat-app')}
if SET=='headstore': P={'chat-server':P['chat-server']}
if SET=='store': P={'http_hello':P['http_hello'],'chat-server':P['chat-server']}
SRC=lambda c,p: P[p][0] if c!='store' else {'http_hello':'hello/main.velt','chat-server':'chat/server.velt'}[p]
def env(c,more={}):
    v,cli,tree,_,_,cache,e=C[c]; x={k:w for k,w in os.environ.items() if not k.startswith('VELT_') or k=='VELT_ZIG'}
    if cli: x.update(VELT_CLI=cli,VELT_COMPILER=v)
    return {**x,'VELT_BUILD_CACHE':f'{D}/{cache}','VELT_HOME':f'{D}/{cache}-home','VELT_NATIVE_FROM_SOURCE':'1','VELT_UNITS_SAY':'1','VELT_STD_OBJECT_STATS':'1',**e,**more}
_b=build
def build(c,p,more={}):
    if c!='store': return _b(c,p,more)
    q0=P[p]; P[p]=(SRC(c,p),q0[1])
    try: return _b(c,p,more)
    finally: P[p]=q0
_e=edited
def edited(c,p,mark):
    if c!='store': return _e(c,p,mark)
    q0=P[p]; P[p]=(SRC(c,p),q0[1])
    try: return _e(c,p,mark)
    finally: P[p]=q0
def base(c): return f'{D}/{C[c][5]}-base'
def warm(c,v,tree,e):
    t=time.time(); q=subprocess.run([v,'cache','warm'],cwd=tree,env=e,capture_output=True,text=True); print(c,'warm',q.returncode,round(time.time()-t),'s',q.stderr.strip()[-120:].replace('\n',' '),flush=True); assert q.returncode==0
    f=tree+'/bench/chat/velt/native.velt'; open(f,'w').write('import { open } from "'+('sqlite' if c.startswith('0.6.0') else 'velt/db/sqlite')+'";\nconst db = open(":memory:");\ndb.close();\nconsole.log("ok");\n')
    q=subprocess.run([v,'build',f,'-o',D+'/tr/native'],cwd=tree,env=e,capture_output=True,text=True); os.replace(f,D+'/tmp/native.velt'); assert q.returncode==0,q.stderr[-600:]
def prep(c):
    if os.path.isdir(base(c)): return
    v,_,tree=C[c][:3]; e=env(c); d=e['VELT_BUILD_CACHE']; assert not os.path.isdir(d),d; assert e.get('VELT_ZIG')
    of={'main':'main+unit','trial+pkgs':'trial+unit','no object':'object','all off':'object'}.get(c)
    if c=='store' and SET in ('headstore','warmstore'): of=None; W='/r-t2p' if SET=='headstore' else '/r-t3p'; shutil.copytree(D+W+'-warm',d,symlinks=True); shutil.copytree(D+W+'-home',e['VELT_HOME'],symlinks=True,dirs_exist_ok=True)
    if SET=='store': of=None; shutil.copytree(D+'/r-trialu-base',d,symlinks=True); shutil.copytree(D+'/r-trialu-home',e['VELT_HOME'],symlinks=True,dirs_exist_ok=True)
    if of: prep(of); shutil.copytree(base(of),d,symlinks=True); shutil.copytree(f'{D}/{C[of][5]}-home',e['VELT_HOME'],symlinks=True,dirs_exist_ok=True); print(c,'copied from',of,flush=True)
    elif SET!='store' and c!='store':
        warm(c,v,tree,e)
        if c in ('t2+pkgs','t3+pkgs'): shutil.copytree(d,d+'-warm',symlinks=True)
    if c in ('trial+pkgs','path','store','t2+pkgs','t3+pkgs'):
        # In a cache of their own, so that nothing of the programs but the units is there before a first build.
        own=d+'/v5/std-unit/own'; os.makedirs(own,exist_ok=True)
        for p in P: build(c,p,{'VELT_UNITS':'2','VELT_UNITS_DISK':own,'VELT_UNITS_MAKE':'1','VELT_BUILD_CACHE':d+'-mk'})
        print(c,'units',sorted((f,os.path.getsize(own+'/'+f)) for f in os.listdir(own) if f.endswith('.unit')),flush=True)
    if c=='no object':
        import glob; k=[m for m in glob.glob(d+'/warm/hooks/*') if os.path.isfile(m) and any('engine_' in l and not l.startswith('file') for l in open(m,errors='ignore'))]
        for m in k: os.unlink(m)
        print(c,'manifests taken out of the cache',len(k),flush=True)
    os.rename(d,base(c))
def fresh(c):
    d=f'{D}/{C[c][5]}'
    if os.path.isdir(d): shutil.rmtree(d)
    shutil.copytree(base(c),d,symlinks=True)
    g=d+'/v5/gc-stamp'
    if os.path.exists(g) and len(open(g).read())==10: open(g,'w').write(str(int(time.time())))
def check(c,p):
    v,_,tree=C[c][:3]; r0=resource.getrusage(resource.RUSAGE_CHILDREN); b=time.perf_counter()
    q=subprocess.run([v,'check',f'{tree}/{SRC(c,p)}'],cwd=tree,env=env(c),capture_output=True,text=True); w=(time.perf_counter()-b)*1000; r1=resource.getrusage(resource.RUSAGE_CHILDREN)
    assert q.returncode==0,(c,p,q.stderr[-800:]); return {'wall':w,'cpu':(r1.ru_utime+r1.ru_stime-r0.ru_utime-r0.ru_stime)*1000}
PROTO='examples/apps/chat/src/'
FIELD={'todo-api':[('examples/todo_api.velt','  title: string;\n  done: bool;\n','  title: string;\n  done: bool;\n  x@: i64;\n'),('examples/todo_api.velt','done: false }','done: false, x@: @ }')],
 'chat-app':[(PROTO+'protocol.velt','{ type: "error"; message: string }','{ type: "error"; x@: number; message: string }'),(PROTO+'server.velt','{ type: "error", ','{ type: "error", x@: @, ')],
 'chat-server':[('bench/chat/velt/server.velt','history: Row[] };\ntype Message','history: Row[]; x@: i64 };\ntype Message'),('bench/chat/velt/server.velt','history: rows }','history: rows, x@: @ }')]}
def field(c,p,n):
    for f,a,b in FIELD[p]:
        f=C[c][2]+'/'+(f if c!='store' else 'chat/server.velt'); s=open(f).read(); assert a in s,(f,a); open(f,'w').write(s.replace(a,b.replace('@',str(n))))
def told(c,p,n):
    "the new field is in what the program sends"
    port=P[p][1]; w=f'{D}/tmp/run'; shutil.rmtree(w,ignore_errors=True); os.makedirs(w); a=[f'{D}/tr/e-{c}-{p}']+{'chat-app':['serve','--port',str(port)],'chat-server':[str(port)]}.get(p,[])
    log=open(w+'/log','w'); q=subprocess.Popen(a,cwd=w,stdout=log,stderr=log,env=dict(os.environ,DB=w+'/chat.db')); time.sleep(.7)
    try:
        if p=='todo-api': o=curl('-XPOST','-H','content-type: application/json','-d','{"title":"a"}',f'http://127.0.0.1:{port}/todos'); ok=f'"x{n}":{n}' in o
        elif p=='chat-app': o=subprocess.run(['node','-e',WS],capture_output=True,text=True).stdout; ok=f'"x{n}":{n}' in o
        else: o=subprocess.run(['python3',C[c][2]+'/bench/chat/smoke.py',str(port)],capture_output=True,text=True,env=dict(os.environ,no_proxy='*')).stdout; ok='55/56' in o and f"x{n}" in o
    finally: q.send_signal(signal.SIGTERM); q.wait(); log.close()
    assert ok,(c,p,n,o[-700:])
def restore():
    for f,s in T.items(): open(f,'w').write(s)
trees={c[2] for c in C.values()}
if SET=='tls': P={k:P[k] for k in ('chat-app','chat-server')}
T={f:open(f).read() for f in {f'{C[c][2]}/{SRC(c,p)}' for c in C for p in P}|({f'{t}/{f}' for t in trees for v in FIELD.values() for f,_,_ in v} if SET in ('trial','tls') else set())}
KIND=('edit',) if SET in ('edits','editsstore') else ('first',) if SET in ('warm','warmstore') else ('empty','first','edit') if SET=='head' else ('first','edit') if SET=='headstore' else ('empty','first','edit','check','type') if SET=='trial' else ('first','edit','check','type') if SET=='store' else ('first','edit')
names=list(C); res={}; done=0
try:
    for c in names: prep(c)
    print('prepared',time.strftime('%T'),flush=True)
    for p in (ONLY or P) if R0 else []:
        A={(k,c):[] for k in KIND for c in C}
        if KIND==('edit',):
            for c in names: fresh(c); build(c,p); edited(c,p,'before'); build(c,p); answers(c,p,'before'); restore()
            for n in range(R0):
                for c in names[n%len(names):]+names[:n%len(names)]:
                    edited(c,p,f'edit {n}'); r,_=build(c,p); A['edit',c].append(r); answers(c,p,f'edit {n}'); restore(); done+=1
        else:
            for n in range(R0):
                for c in names[n%len(names):]+names[:n%len(names)]:
                    if 'empty' in KIND and p!='chat-server':
                        # As right after an install or an update without a warm-up: the toolchain's files, an empty cache.
                        d=f'{D}/{C[c][5]}'
                        if os.path.isdir(d): shutil.rmtree(d)
                        edited(c,p,f'empty {n}'); r,_=build(c,p); A['empty',c].append(r); answers(c,p,f'empty {n}'); done+=1; restore(); time.sleep(1)
                    fresh(c); N=700+n
                    edited(c,p,f'first {n}'); r,_=build(c,p); A['first',c].append(r); answers(c,p,f'first {n}')
                    if SET=='tls': assert (r['tls']>0)==(c=='object'),(c,r['tls'])
                    done+=1
                    if 'edit' in KIND: edited(c,p,f'edit {n}'); r,_=build(c,p); A['edit',c].append(r); answers(c,p,f'edit {n}'); done+=1
                    if 'check' in KIND: edited(c,p,f'check {n}'); A['check',c].append(check(c,p))
                    if 'type' in KIND and p in FIELD: field(c,p,N); r,_=build(c,p); A['type',c].append(r); told(c,p,N); done+=1
                    restore()
        res[p]={f'{k}|{c}':v for (k,c),v in A.items()}; json.dump(res,open(f'{D}/rows2-{SET}.json','w'))
        for k in KIND:
            for c in C:
                r=A[k,c]
                if not r: continue
                m=lambda x: st.median(y.get(x,0) for y in r); z=r[-1]
                print(f"{p:12}{k:6}{c:11} n={len(r)} wall {m('wall'):5.0f} best {min(x['wall'] for x in r):5.0f} cpu {m('cpu'):5.0f}"+(' | '+' '.join(f'{s} {m(s):.0f}' for s in S)+f" | {z['size']//1024} KB unit {sorted({x['unit'] for x in r})} no-pkgs {any(x['no_pkgs'] for x in r)} tls {z['tls']} kept {z['kept']}" if k!='check' else ''),flush=True)
finally: restore()
print('done',done,'programs run and answered',flush=True)
