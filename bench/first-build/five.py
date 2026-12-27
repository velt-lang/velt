"""five.py <rounds>: nothing of http-server shipped (it is each tree's ordinary path dependency). (a) empty home: first debug build, first check, a check after an edit; (b) a home warmed with std alone: first
build; (c) that home after one build of ANOTHER server: first build, then (d) an edit with VELT_UNITS_PACKAGES=off, and one without. `start`: head with the start an install step could leave for the package"""
import sys,os; NR=int(sys.argv[1]); R='/home/user/b9/r060/velt-0.6.0-x86_64-unknown-linux-gnu/bin/velt'
os.environ['SIDES']=f'0.6.0={R} 0.6.0b={R} main=/home/user/b9/pk/base-n/bin/velt headn=/home/user/b9/pk/head-n/bin/velt start=/home/user/b9/pk/head-n/bin/velt'; os.environ['NAME']='head-n'
s=open('/home/user/b9/rows.py').read(); i=s.index("for p in os.environ.get("); sys.argv=['x','0']; exec(s[:i])
OTHER={'http_hello':'todo-api','regex-server':'http_hello','todo-api':'http_hello'}; A={}
def newhome():
    global k
    if os.path.exists(W+'/home'): k+=1; os.rename(W+'/home',f'{W}/z-{stamp}-{k}'); shutil.rmtree(f'{W}/z-{stamp}-{k}',ignore_errors=True)
def inst(c,p): q=subprocess.run([SIDES[c],'install'],cwd=f'{PROG}/examples',env=env(c,p),capture_output=True,text=True); assert q.returncode==0,(c,q.stderr[-500:]); settle()
def keep(c,name,make):
    d=f'{W}/five-{name}-{c}'
    if not os.path.isdir(d): newhome(); make(); settle(); os.rename(W+'/home',d)
    newhome(); shutil.copytree(d,W+'/home',symlinks=True)
def run1(c,*a,**e):
    b=time.perf_counter(); q=subprocess.run([SIDES[c],*a],cwd=W,env=dict(env(c,''),**e),capture_output=True,text=True); assert q.returncode==0,(c,a,q.stderr[-900:]); return (time.perf_counter()-b)*1000
def warmstd(c):
    os.makedirs(W+'/home'); run1(c,'cache','warm'); settle()
    if c=='start':
        # what an install step would leave: made by this compiler from the servers of the checkout's warm-up
        h=W+'/home'; os.rename(h,W+'/hx'); os.makedirs(h); run1(c,'cache','warm',VELT_SHARE='/home/user/b9/pk/head/share/velt'); settle(); f=glob.glob(h+'/.velt/build-cache/v*/counted-start')[0]
        to=glob.glob(W+'/hx/.velt/build-cache/v*')[0]+'/counted-start'; shutil.rmtree(to,ignore_errors=True); shutil.copytree(f,to); shutil.rmtree(h); os.rename(W+'/hx',h)
def put(p,x,c,v): A.setdefault((p,x),{}).setdefault(c,[]).append(v)
def fromsrc(c,p,m,**e):
    XENV.clear(); XENV.update(e); r=go(c,p,m)[0]; XENV.clear(); return r
def check(c,p,m): f=f'{PROG}/{P[p][0]}'; edit(c,p,m); return run1(c,'check',f)
for p in ('http_hello','regex-server','todo-api'):
    for c in L:
        for q in {p,OTHER[p]}: SRC[c,q]=open(f'{tree(c)}/{P[q][0]}').read()
    try:
        for n in range(NR):
            for c in L[n%len(L):]+L[:n%len(L)]:
                with turn(c):
                    if c!='start':
                        newhome(); os.makedirs(W+'/home'); inst(c,p); put(p,'(a) empty home, first build',c,fromsrc(c,p,f'a{n}')); settle()
                        newhome(); os.makedirs(W+'/home'); inst(c,p); put(p,'(e) empty home, first check',c,check(c,p,f'e{n}')); settle(); put(p,'(e) a check after an edit',c,check(c,p,f'f{n}')); settle()
                    keep(c,'std',lambda: warmstd(c)); inst(c,p); put(p,'(b) warmed with std alone, first build',c,fromsrc(c,p,f'b{n}')); settle()
                    def other(): keep(c,'std',lambda: warmstd(c)); inst(c,p); go(c,OTHER[p],'other'); settle()
                    keep(c,'after-'+OTHER[p],other); inst(c,p); put(p,'(c) after another server, first build',c,fromsrc(c,p,f'c{n}')); settle()
                    put(p,'(d) an edit, package not in a unit',c,fromsrc(c,p,f'd{n}',VELT_UNITS_PACKAGES='off')); settle(); put(p,'    an edit as it is',c,fromsrc(c,p,f'g{n}')); settle()
    finally:
        for c in L:
            for q in {p,OTHER[p]}: open(f'{tree(c)}/{P[q][0]}','w').write(SRC[c,q])
    for (q,x),v in A.items():
        if q==p: print(f'{p:13}{x:40}'+'  '.join(f'{c} {st.median(v[c]):6.0f} ({min(v[c]):.0f}..{max(v[c]):.0f})' for c in L if c in v),flush=True)
print('FIVEEND')
