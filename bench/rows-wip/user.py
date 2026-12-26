"""user.py <edits> <first>: as a user has it: a home folder of its own, the `velt` command, nothing of the cache or the units set. Install's warm-up, a program's first build, an edit at once, then the wait for the unit with packages, then <edits> edits in turn. <first> first builds more, each in a fresh copy of the home after the warm-up."""
import sys; N,F=int(sys.argv[1]),int(sys.argv[2]); sys.argv=['x','0']; exec(open('/home/user/b9/edits.py').read().split("if __name__")[0])
import glob
V6=D+'/v060tree'; SM={'http_hello':'hello/main.velt','todo-api':'todo/main.velt','chat-app':'capp/src/main.velt','chat-server':'chat/server.velt'}
CF={'0.6.0':(R+'/bin/velt',lambda p:f'{V6}/{P[p][0]}'),'0.6.0 b':(R+'/bin/velt',lambda p:f'{V6}/{P[p][0]}'),'trial 3':(D+'/pk/trial4/bin/velt',lambda p:f'{D}/st/{SM[p]}')}
C={c:(None,None,V6 if c[0]=='0' else D+'/st') for c in CF}
home=lambda c:f'{D}/u/{c.replace(" ","")}'
def E(c,say=False):
    e={k:os.environ[k] for k in ('PATH','VELT_ZIG','TMPDIR','LANG','HTTPS_PROXY','SSL_CERT_FILE','GIT_SSL_CAINFO') if k in os.environ}; e.update(HOME=home(c),VELT_NATIVE_FROM_SOURCE='1')
    if say: e.update(VELT_UNITS_SAY='1')
    return e
def velt(c,p,say=False):
    v,f=CF[c]; out=f'{D}/tr/e-{c}-{p}'; r0=resource.getrusage(resource.RUSAGE_CHILDREN); b=time.perf_counter()
    q=subprocess.run([v,'build',f(p),'-o',out,'--timings'],cwd=os.path.dirname(f(p)),env=E(c,say),capture_output=True,text=True); w=(time.perf_counter()-b)*1000; r1=resource.getrusage(resource.RUSAGE_CHILDREN)
    assert q.returncode==0,(c,p,q.stderr[-1500:])
    r={'wall':w,'cpu':(r1.ru_utime+r1.ru_stime-r0.ru_utime-r0.ru_stime)*1000}
    for s in S+('generate',): m=re.findall(r'^velt: '+s+r'\s+([\d.]+) ms',q.stderr,re.M); r[s]=float(m[-1]) if m else 0.
    return r,q.stderr
def ed(c,p,mark):
    f=CF[c][1](p); s=T[f]; i=s.index('console.log('); open(f,'w').write(s[:i]+f'console.log("{mark}"); '+s[i:])
units=lambda c:{f:os.path.getsize(f) for f in glob.glob(home(c)+'/**/*.unit',recursive=True,include_hidden=True)}
def makers():
    "is a unit being made: its lock is held"
    import fcntl
    for f in glob.glob(home('trial 3')+'/**/making.lock',recursive=True,include_hidden=True):
        with open(f) as h:
            try: fcntl.flock(h,fcntl.LOCK_EX|fcntl.LOCK_NB); fcntl.flock(h,fcntl.LOCK_UN)
            except OSError: return True
    return False
T={CF[c][1](p):open(CF[c][1](p)).read() for c in CF for p in P}; res={}
def restore():
    for f,s in T.items(): open(f,'w').write(s)
try:
    for c in CF:
        assert not os.path.exists(home(c)); os.makedirs(home(c)); t=time.time()
        q=subprocess.run([CF[c][0],'cache','warm'],env=E(c),capture_output=True,text=True); print(c,'warm-up',q.returncode,round(time.time()-t,1),'s',q.stderr.strip()[-90:].replace('\n',' '),flush=True); assert q.returncode==0
    for c in CF: shutil.copytree(home(c),home(c)+'-warm',symlinks=True)
    for p in P:
        A={}
        for c in CF:
            ed(c,p,'one'); t0=time.time(); r1,_=velt(c,p); ed(c,p,'two'); r2,_=velt(c,p); answers(c,p,'two'); u0=set(units(c)); line=f"{p} {c}: first {r1['wall']:.0f}, an edit at once {r2['wall']:.0f}"
            if c=='trial 3':
                ed(c,p,'three'); _,said=velt(c,p,True)
                while 'loaded from disk' not in said or "no unit on disk with the program's packages" in said:
                    if time.time()-t0>240: line+=' | NO unit with packages after 240 s: '+' / '.join(l for l in said.splitlines() if 'velt-units' in l)[-300:]; break
                    time.sleep(.5); k=int(time.time()*10); restore(); ed(c,p,f'wait {k}'); _,said=velt(c,p,True)
                else: line+=f" | with its packages' unit: written {max(os.path.getmtime(f) for f in set(units(c)))-t0:.1f} s, first used {time.time()-t0:.1f} s after the first build began: "+' / '.join(re.findall(r'loaded from disk \(\d+',said))
                time.sleep(3)
            print(line,flush=True); restore()
        for c in CF: A[c]=[]
        L=list(CF)
        for n in range(N):
            for c in L[n%3:]+L[:n%3]: ed(c,p,f'edit {n}'); r,_=velt(c,p); A[c].append(r); answers(c,p,f'edit {n}'); restore()
        _,said=velt('trial 3',p,True); res[p]=A
        for c in CF:
            if not N: break
            r=A[c]; m=lambda x: st.median(y[x] for y in r); print(f"{p:12}edit  {c:9} n={len(r)} wall {m('wall'):5.0f} best {min(y['wall'] for y in r):5.0f} cpu {m('cpu'):5.0f} | "+' '.join(f'{s} {m(s):.0f}' for s in S),flush=True)
        print('   ',[l for l in said.splitlines() if 'velt-units' in l],flush=True)
    for p in P if F else []:
        A={c:[] for c in CF}; L=list(CF)
        for n in range(F):
            for c in L[n%3:]+L[:n%3]:
                shutil.rmtree(home(c)); shutil.copytree(home(c)+'-warm',home(c),symlinks=True); ed(c,p,f'first {n}'); r,_=velt(c,p); A[c].append(r); answers(c,p,f'first {n}'); restore()
                if c=='trial 3':
                    k=time.time()
                    while makers() and time.time()-k<120: time.sleep(.5)
        for c in CF: r=A[c]; m=lambda x: st.median(y[x] for y in r); print(f"{p:12}first {c:9} n={len(r)} wall {m('wall'):5.0f} best {min(y['wall'] for y in r):5.0f} cpu {m('cpu'):5.0f} | "+' '.join(f'{s} {m(s):.0f}' for s in S+('generate',)),flush=True)
finally: restore()
print('userend',flush=True)
