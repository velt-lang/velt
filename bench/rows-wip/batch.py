"""batch.py <homes> <edits> <firsts> <checks> name=layout=tree ... : nine programs as a user has them (nothing set), 0.6.0 twice and the named heads in turn; first build after the warm-up, after an edited line, `velt check` after an edited line. IR=1: instructions (cachegrind), one run each, instead of the clock."""
import sys; HM,NE,NF,NC=sys.argv[1],*map(int,sys.argv[2:5]); HEADS=[a.split('=') for a in sys.argv[5:]]; src=open('/home/user/b9/user.py').read(); sys.argv=['x','0','0']; exec(src[:src.index("try:\n    for c in CF:\n")])
SV=dict(P); SMALL={k:(k+'.velt',0) for k in ('hello','wordfreq','regex','json','readfile')}; P={**SV,**SMALL}
def at(tree,small): return lambda p: f'{D}/{small}/{P[p][0]}' if p in SMALL else f'{D}/{tree}/{P[p][0]}'
CF={'0.6.0':(R+'/bin/velt',at('v060tree','sm060')),'0.6.0 b':(R+'/bin/velt',at('v060tree','sm060'))}; TREE={'0.6.0':V6,'0.6.0 b':V6}
for n,l,t in HEADS: CF[n]=(f'{D}/pk/{l}/bin/velt',at(t,'st/small')); TREE[n]=f'{D}/{t}'
C={c:(None,None,TREE[c]) for c in CF}; L=list(CF); home=lambda c:f'{D}/{HM}/{c.replace(" ","")}'
T={CF[c][1](p):open(CF[c][1](p)).read() for c in CF for p in P}
def fresh(c): shutil.rmtree(home(c),ignore_errors=True); shutil.copytree(home(c)+'-warm',home(c),symlinks=True); [open(g,'w').write(str(int(time.time()))) for g in glob.glob(home(c)+'/.velt/build-cache/v5/gc-stamp',include_hidden=True) if len(open(g).read())==10]
def runs(c,p,mark):
    if p in SV: return answers(c,p,mark)
    q=subprocess.run([f'{D}/tr/e-{c}-{p}'],cwd=D+'/tip',capture_output=True,text=True); assert q.returncode==0 and mark in q.stdout,(c,p,mark,q); return q.stdout.replace(mark,'')
def check(c,p,pre=()):
    v,f=CF[c]; r0=resource.getrusage(resource.RUSAGE_CHILDREN); b=time.perf_counter(); q=subprocess.run([*pre,v,'check',f(p)],cwd=os.path.dirname(f(p)),env=E(c),capture_output=True,text=True); w=(time.perf_counter()-b)*1000; r1=resource.getrusage(resource.RUSAGE_CHILDREN); assert q.returncode==0,(c,p,q.stderr[-800:])
    return {'wall':w,'cpu':(r1.ru_utime+r1.ru_stime-r0.ru_utime-r0.ru_stime)*1000}
def prep():
    for c in L:
        if os.path.isdir(home(c)+'-warm'): continue
        os.makedirs(home(c)); t=time.time(); q=subprocess.run([CF[c][0],'cache','warm'],env=E(c),capture_output=True,text=True); assert q.returncode==0,q.stderr[-400:]; print(c,'warm-up',round(time.time()-t,1),'s',flush=True)
        # sqlite's C library, which any first program with it builds, is no part of the rows
        n=TREE[c]+'/bench/chat/velt/native.velt'; open(n,'w').write('import { open } from "'+('sqlite' if c[0]=='0' else 'velt/db/sqlite')+'";\nconst db = open(":memory:");\ndb.close();\nconsole.log("ok");\n')
        q=subprocess.run([CF[c][0],'build',n,'-o',D+'/tr/native'],cwd=os.path.dirname(n),env=E(c),capture_output=True,text=True); os.replace(n,D+'/tmp/native.velt'); assert q.returncode==0,q.stderr[-600:]
        if c[-2:] in ('+p','+h'):
            # the unit with a program's packages, made by hand: one check of each server that waits for it
            for p in [p for p in (SV if c.endswith('+p') else ['chat-server']) if p in P]:
                f=CF[c][1](p); t=time.time(); q=subprocess.run([CF[c][0],'check',f],cwd=os.path.dirname(f),env={**E(c),'VELT_UNITS':'2','VELT_UNITS_DISK':glob.glob(home(c)+'/.velt/build-cache/v5/std-unit/own',include_hidden=True)[0],'VELT_UNITS_MAKE':'1','VELT_UNITS_SAY':'1'},capture_output=True,text=True); assert q.returncode==0,q.stderr[-600:]
                print(c,p,'unit made by hand',round(time.time()-t,1),'s',[l for l in q.stderr.splitlines() if 'velt-units' in l][-2:],flush=True)
            for p in [p for p in (SV if c.endswith('+p') else ['chat-server']) if p in P]:
                f=CF[c][1](p); q=subprocess.run([CF[c][0],'build',f,'-o',D+'/tr/made'],cwd=os.path.dirname(f),env={**E(c),'VELT_UNITS_SAY':'1'},capture_output=True,text=True); print(c,p,'then',[l for l in q.stderr.splitlines() if 'velt-units' in l],flush=True)
            print(c,'units',[(os.path.basename(f)[-14:],os.path.getsize(f)) for f in glob.glob(home(c)+'/**/*.unit',recursive=True,include_hidden=True)],flush=True)
        shutil.copytree(home(c),home(c)+'-warm',symlinks=True)
if os.environ.get('ONLY'): P={k:P[k] for k in os.environ['ONLY'].split(',')}
_E=E
def E(c,*a):
    "a head whose name ends in +u: std's unit on (VELT_UNITS=auto)"
    e=_E(c,*a); return {**e,'VELT_UNITS':'auto'} if c.endswith('+u') else {**e,'VELT_UNITS_PACKAGES':'all'} if c.endswith('+p') else {**e,'VELT_UNITS_PACKAGES':'1'} if c.endswith('+h') else {**e,'VELT_UNITS':'always'} if c.endswith('+a') else e
def pct(a,b): return f'{(a/b-1)*100:+.0f}%'
def clock():
    for p in P:
        for k,m1 in (('first',NF),('edit',NE),('check',NC),('again',NC)):
            A={c:[] for c in L}
            if k!='first':
                for c in L: fresh(c); ed(c,p,'warm'); velt(c,p); restore()
            for n in range(m1):
                for c in L[n%len(L):]+L[:n%len(L)]:
                    if k=='first': fresh(c)
                    if k!='again': ed(c,p,f'{k} {n} {c}')
                    elif n==0: check(c,p)
                    if k in ('check','again'): A[c].append(check(c,p))
                    else: r,_=velt(c,p); A[c].append(r); runs(c,p,f'{k} {n} {c}')
                    restore()
            res[f'{p}|{k}']=A; json.dump(res,open(f'{D}/batch-{HM}{os.environ.get('TAG','')}.json','w')); z=(st.median(y['wall'] for y in A['0.6.0'])+st.median(y['wall'] for y in A['0.6.0 b']))/2
            for c in L:
                r=A[c]; m=lambda x: st.median(y.get(x,0) for y in r); print(f"{p:11}{k:6}{c:9} n={len(r)} wall {m('wall'):5.0f} {pct(m('wall'),z):>5} best {min(y['wall'] for y in r):5.0f} cpu {m('cpu'):5.0f}"+('' if k in ('check','again') else ' | '+' '.join(f'{s} {m(s):.0f}' for s in S+('generate',))),flush=True)
def ir():
    "one run each: several at once, which instructions don't mind; a home for each"
    from concurrent.futures import ThreadPoolExecutor
    def one(a):
        c,p,k=a; h=f'{D}/{HM}/ir-{c.replace(" ","")}-{p}-{k}'; shutil.copytree(home(c)+'-warm',h,symlinks=True); v,f=CF[c]; e={**E(c),'HOME':h}; w=f'{D}/{HM}/w-{c.replace(" ","")}-{p}-{k}'
        # a copy of the program's folder can't be made (its packages are by path): the edit is in a file of its own beside it
        f0=f(p); g=f'{os.path.dirname(f0)}/ir_{k}_{c.replace(".","")}_{os.path.basename(f0)}'; s=T[f0]; i=s.index('console.log('); put=lambda m: open(g,'w').write(s[:i]+f'console.log("{m}"); '+s[i:])
        def b(cmd,pre=()): q=subprocess.run([*pre,v,cmd,g]+(['-o',w] if cmd=='build' else []),cwd=os.path.dirname(g),env=e,capture_output=True,text=True); assert q.returncode==0,(a,cmd,q.stderr[-600:])
        try:
            if k!='first': put('warm'); b('build')
            put(k); logs=f'{w}.cg'; b('check' if k=='check' else 'build',('valgrind','--tool=cachegrind','--cache-sim=no','--trace-children=yes','--cachegrind-out-file=/dev/null',f'--log-file={logs}.%p'))
        finally: os.path.exists(g) and os.replace(g,D+f'/tmp/{os.path.basename(g)}.{c.replace(" ","")}')
        n=sum(int(re.search(r'I\s+refs:\s+([\d,]+)',open(x).read())[1].replace(',','')) for x in glob.glob(logs+'.*') if 'refs' in open(x).read()); shutil.rmtree(h); return a,n
    J=[(c,p,k) for p in P for k in ('edit','first','check') for c in L if c!='0.6.0 b']
    G={}
    with ThreadPoolExecutor(3) as x:
        for a,n in x.map(one,J): G[a]=n; json.dump({'|'.join(q):w for q,w in G.items()},open(f'{D}/batch-ir-{HM}.json','w'))
    H=[h[0] for h in HEADS]
    for k in ('edit','first','check'):
        for p in P: print(f'{k:6}{p:11} M instructions '+'  '.join(f"{c} {G[c,p,k]/1e6:.0f}" for c in ['0.6.0']+H)+'  | '+f"{H[-1]} against 0.6.0 {pct(G[H[-1],p,k],G['0.6.0',p,k])}, against {H[0]} {(G[H[-1],p,k]/G[H[0],p,k]-1)*100:+.1f}%",flush=True)
try: prep(); (ir if os.environ.get('IR') else clock)()
finally: restore()
print('batchend',flush=True)
