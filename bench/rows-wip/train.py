"""train.py <packaged velt> <home> <set 1|2>: what a user does with velt, on programs no row measures: checks, debug builds, builds after an edit, release builds, the language server"""
import subprocess,os,sys,glob,re,time,json,random
D='/home/user/b9'; T=D+'/'+os.environ.get('TREE','tb15'); V,H,SET=sys.argv[1:4]; SET=int(SET); os.makedirs(H,exist_ok=True)
E={k:os.environ[k] for k in ('PATH','LLVM_PROFILE_FILE') if k in os.environ}; E.update(HOME=H)
G=sorted(glob.glob(T+'/tests/golden/**/*.velt',recursive=True)); G=[g for g in G if os.path.exists(g[:-5]+'.out')]; random.Random(1).shuffle(G); G=G[(SET-1)*50:]  # nothing shared between the sets
AP={1:['log-pipeline/src/main','notes-cli/src/main','markdown/src/main','bank'],2:['redis-clone/src/main','shop-api/src/main','actors/src/main','parallel-stats/src/main']}[SET]
apps=[f for a in AP for f in ([f'{T}/examples/{a}.velt'] if a=='bank' else [f'{T}/examples/apps/{a}.velt']) if os.path.exists(f)]
apps+=[T+'/packages/velt-cli/src/main.velt'] if SET==1 else [T+'/packages/vpm/src/main.velt'] if os.path.exists(T+'/packages/vpm/src/main.velt') else []
print('apps',[a.replace(T,'') for a in apps]); C={'ok':0,'bad':0}
def v(*a): q=subprocess.run([V,*a],env=E,cwd=T,capture_output=True,text=True,timeout=1500); C['ok' if q.returncode==0 else 'bad']+=1; q.returncode and print(' bad',a[0],a[-1 if a[0]=='check' else -3].replace(T,''),q.stderr.strip()[:160].replace('\n',' | ')); return q
t=time.time()
q=v('cache','warm'); print('warm',q.returncode,q.stderr[-200:],round(time.time()-t),'s',flush=True)
def twice(f,kinds):
    o=H+'/out'; s=open(f).read()
    try:
        for k in kinds:
            if k=='check': v('check',f)
            elif k=='build': v('build',f,'-o',o)
            elif k=='release': v('build','--release',f,'-o',o)
            elif k=='edit' and 'console.log(' in s: i=s.index('console.log('); open(f,'w').write(s[:i]+f'console.log("t{time.time()}"); '+s[i:]); v('build',f,'-o',o); v('check',f)
    finally: open(f,'w').write(s)
for u in ('','auto'):
    E['VELT_UNITS']=u
    for f in apps: twice(f,('check','build','edit','edit'))
print('apps',round(time.time()-t),'s',C,flush=True)
for i,g in enumerate(G[:45]): E['VELT_UNITS']=('','auto')[i%2]; twice(g,('check','build','edit'))
E['VELT_UNITS']=''
print('goldens',round(time.time()-t),'s',C,flush=True)
for f in apps[:2]+G[45:50]: twice(f,('release',))
print('release',round(time.time()-t),'s',C,flush=True)
# the language server: open a program, ask for hovers, completions and symbols, change it
def lsp(f):
    p=subprocess.Popen([V,'lsp'],env=E,cwd=T,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL); s=open(f).read(); n=[0]; u='file://'+f
    def send(m,params,rq=True):
        d={'jsonrpc':'2.0','method':m,'params':params}
        if rq: n[0]+=1; d['id']=n[0]
        b=json.dumps(d).encode(); p.stdin.write(b'Content-Length: %d\r\n\r\n'%len(b)+b); p.stdin.flush()
        while rq:
            h=0
            while True:
                l=p.stdout.readline().strip()
                if not l: break
                if l.lower().startswith(b'content-length'): h=int(l.split(b':')[1])
            r=json.loads(p.stdout.read(h)); 
            if r.get('id')==n[0] and 'method' not in r: return r
    try:
        send('initialize',{'processId':None,'rootUri':'file://'+T,'capabilities':{}}); send('initialized',{},False); send('textDocument/didOpen',{'textDocument':{'uri':u,'languageId':'velt','version':1,'text':s}},False)
        L=s.split('\n')
        for k in range(3):
            for ln in range(5,min(len(L),60),9): pos={'textDocument':{'uri':u},'position':{'line':ln,'character':min(8,len(L[ln]))}}; send('textDocument/hover',pos); send('textDocument/completion',pos)
            send('textDocument/documentSymbol',{'textDocument':{'uri':u}}); send('textDocument/didChange',{'textDocument':{'uri':u,'version':k+2},'contentChanges':[{'text':s+f'\n// {k}\n'}]},False)
        send('shutdown',None); send('exit',None,False); p.wait(60); C['ok']+=1
    except Exception as x: C['bad']+=1; print('lsp',repr(x)[:200]); p.kill()
try: [lsp(f) for f in apps[:2]]
except Exception as x: print('lsp',x)
print('all',round(time.time()-t),'s',C,flush=True)
