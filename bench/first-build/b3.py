"""five.py <rounds>: nothing of http-server shipped (it is each tree's ordinary path dependency). (a) empty home: first debug build, first check, a check after an edit; (b) a home warmed with std alone: first
build; (c) that home after one build of ANOTHER server: first build, then (d) an edit with VELT_UNITS_PACKAGES=off, and one without. `start`: head with the start an install step could leave for the package"""
import sys,os; NR=int(sys.argv[1]); R='/home/user/b9/r060/velt-0.6.0-x86_64-unknown-linux-gnu/bin/velt'
os.environ['SIDES']=f'0.6.0={R} 0.6.0b={R} std=/home/user/b9/pk/base-s/bin/velt roots=/home/user/b9/pk/base-r/bin/velt hand=/home/user/b9/pk/base/bin/velt'; os.environ['NAME']='head-n'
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
    os.makedirs(W+'/home'); T1=[]
    for i in range(3):
        shutil.rmtree(W+'/home'); os.makedirs(W+'/home'); T1.append(run1(c,'cache','warm')/1000); bg=settle()
    print(f'{c}: warm-up {min(T1):.1f}..{max(T1):.1f} s, then background {bg} s, home',subprocess.run(['du','-sm','--apparent-size',W+'/home'],capture_output=True,text=True).stdout.split()[0],'MB',flush=True)
    if c=='start':
        # what an install step would leave: made by this compiler from the servers of the checkout's warm-up
        h=W+'/home'; os.rename(h,W+'/hx'); os.makedirs(h); run1(c,'cache','warm',VELT_SHARE='/home/user/b9/pk/head/share/velt'); settle(); f=glob.glob(h+'/.velt/build-cache/v*/counted-start')[0]
        to=glob.glob(W+'/hx/.velt/build-cache/v*')[0]+'/counted-start'; shutil.rmtree(to,ignore_errors=True); shutil.copytree(f,to); shutil.rmtree(h); os.rename(W+'/hx',h)
def put(p,x,c,v): A.setdefault((p,x),{}).setdefault(c,[]).append(v)
def fromsrc(c,p,m,**e):
    XENV.clear(); XENV.update(e); r=go(c,p,m)[0]; XENV.clear(); return r
def check(c,p,m): f=f'{PROG}/{P[p][0]}'; edit(c,p,m); return run1(c,'check',f)
import os as _o; TAG=_o.environ['TAG']
for p in ('http_hello','regex-server','todo-api'):
    for c in L:
        for q in {p,OTHER[p]}: SRC[c,q]=open(f'{tree(c)}/{P[q][0]}').read()
    M={}
    try:
        for n in range(NR):
            for c in L[n%len(L):]+L[:n%len(L)]:
                with turn(c):
                    keep(c,TAG,lambda: warmstd(c)); inst(c,p); put(p,'(b) warmed with std, first build',c,fromsrc(c,p,f'b{n}')); settle()
                    if n==0 and not c.startswith('0.6'):
                        keep(c,TAG,lambda: 0); inst(c,p); f=f'{PROG}/{P[p][0]}'; edit(c,p,'miss'); q=subprocess.run([SIDES[c],'build',f,'-o',f'{D}/tr/{c}-{p}','-v'],cwd=os.path.dirname(f),env=env(c,p),capture_output=True,text=True); settle(); M[c]=re.findall(r'\((\d+) of (\d+) functions from the build cache',q.stderr)
                    def other(): keep(c,TAG,lambda: warmstd(c)); inst(c,p); go(c,OTHER[p],'other'); settle()
                    keep(c,TAG+'after-'+OTHER[p],other); inst(c,p); put(p,'(c) after another server',c,fromsrc(c,p,f'c{n}')); settle()
    finally:
        for c in L:
            for q in {p,OTHER[p]}: open(f'{tree(c)}/{P[q][0]}','w').write(SRC[c,q])
    for (q,x),v in A.items():
        if q==p: print(f'{p:13}{x:34}'+'  '.join(f'{c} {st.median(v[c]):6.0f} ({min(v[c]):.0f}..{max(v[c]):.0f})' for c in L if c in v),flush=True)
    print('   functions from the cache in (b):',M,flush=True)
print('B2END')
