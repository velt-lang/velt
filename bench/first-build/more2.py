"""more2.py <rounds> <programs> <side=velt>...: what five2.py doesn't time. Every row is a first build but the last ones:
at once: `velt install`, and the build started at once, while the install's background step works; `alone`: the same with VELT_CACHE_WARM=off, so nothing works beside it
empty: an empty home with CI=1 (no warm-up, nothing in the background)
check, check edit, build edit: in the warmed home of (b), its background work ended"""
import sys,os
ROUNDS=int(sys.argv[1]); MINE=sys.argv[2].split(','); os.environ['SIDES']=' '.join(sys.argv[3:]); os.environ['NAME']=sys.argv[3].split('=')[0]
R='/home/user/b9'
s=open(R+'/bench.py').read().replace("if __name__=='__main__': main()",''); sys.argv=['x','0','x','x']; exec(s)
W=D+'/first'; os.makedirs(W,exist_ok=True); L=list(SIDES); stamp=str(int(time.time()))[-6:]; home=lambda c: W+'/home'; tree=lambda c: D+'/T/'+('0.6.0' if c.startswith('0.6') else 'h1'); k=0
OTHER={'http_hello':'todo-api','regex-server':'http_hello','todo-api':'http_hello'}; A={}
def newhome():
    if os.path.exists(W+'/home'): shutil.rmtree(W+'/home')
def run1(c,*a,cwd=W):
    q=subprocess.run([SIDES[c],*a],cwd=cwd,env=env(c,''),capture_output=True,text=True); assert q.returncode==0,(c,a,q.stderr[-900:]); return q
def inst(c): run1(c,'install',cwd=f'{PROG}/examples'); return settle()
def keep(c,name,make):
    d=f'{W}/k-{name}-{c}-{stamp}'
    if not os.path.isdir(d): newhome(); os.makedirs(W+'/home'); make(); settle(); os.rename(W+'/home',d)
    newhome(); shutil.copytree(d,W+'/home',symlinks=True)
def warmed(c):
    b=time.time(); run1(c,'cache','warm'); w=time.time()-b; s=settle(); b=time.time(); inst(c); print(f'{c}: warm-up {w:.1f} s, after the install {time.time()-b:.1f} s, home',subprocess.run(['du','-sm','--apparent-size',W+'/home'],capture_output=True,text=True).stdout.split()[0],'MB',flush=True)
def build(c,p,m,*more):
    f=f'{PROG}/{P[p][0]}'; edit(c,p,m); out=f'{D}/tr/five-{c}-{p}'
    for x in glob.glob(out+'*'): shutil.rmtree(x) if os.path.isdir(x) else os.remove(x)
    b=time.perf_counter(); q=subprocess.run([SIDES[c],'build',f,'-o',out,*more],cwd=os.path.dirname(f),env=env(c,p),capture_output=True,text=True); w=(time.perf_counter()-b)*1000; assert q.returncode==0,q.stderr[-900:]; return w,q.stderr

def row(p,x,c,v): A.setdefault((p,x),{}).setdefault(c,[]).append(v)
def empty(): newhome(); os.makedirs(W+'/home')
def check(c,p,m):
    f=f'{PROG}/{P[p][0]}'; edit(c,p,m); b=time.perf_counter(); q=subprocess.run([SIDES[c],'check',f],cwd=os.path.dirname(f),env=env(c,p),capture_output=True,text=True); w=(time.perf_counter()-b)*1000; assert q.returncode==0,q.stderr[-900:]; return w
def installed(c,p,**e):
    XENV.clear(); XENV.update(e); q=subprocess.run([SIDES[c],'install'],cwd=f'{PROG}/examples',env=env(c,p),capture_output=True,text=True); assert q.returncode==0,q.stderr[-500:]
def warm0(c): run1(c,'cache','warm')
ROWS=os.environ.get('ROWS','at once,alone,empty,check,check edit,build edit').split(',')
for p in MINE:
    for c in L: SRC[c,p]=open(f'{tree(c)}/{P[p][0]}').read()
    try:
        for n in range(ROUNDS):
            for c in L[n%len(L):]+L[:n%len(L)]:
                with turn(c):
                    for d in [r for r in ROWS if r[0]=='d' and r[1:].isdigit()]:
                        keep(c,'w',lambda: warm0(c)); installed(c,p); time.sleep(int(d[1:])); row(p,d,c,build(c,p,f'{d}{n}')[0]); XENV.clear(); settle()
                    if 'at once' in ROWS:
                        keep(c,'w',lambda: warm0(c)); installed(c,p); row(p,'at once',c,build(c,p,f'a{n}')[0]); XENV.clear(); settle()
                    if 'alone' in ROWS:
                        keep(c,'w',lambda: warm0(c)); installed(c,p,VELT_CACHE_WARM='off'); row(p,'alone',c,build(c,p,f'l{n}')[0]); XENV.clear(); settle()
                    if 'empty' in ROWS:
                        empty(); installed(c,p,CI='1'); row(p,'empty',c,build(c,p,f'e{n}')[0]); XENV.clear(); settle()
                    if 'check' in ROWS:
                        keep(c,'b',lambda: warmed(c)); row(p,'check',c,check(c,p,f'k{n}')); settle(); row(p,'check edit',c,check(c,p,f'kk{n}')); settle()
                        build(c,p,f'x{n}'); settle(); row(p,'build edit',c,build(c,p,f'y{n}')[0]); settle()
    finally:
        XENV.clear()
        for c in L: open(f'{tree(c)}/{P[p][0]}','w').write(SRC[c,p])
    for (q,x),v in A.items():
        if q==p: print(f'{p:13}{x:11}'+'  '.join(f'{c} {st.median(v[c]):6.0f} ({min(v[c]):.0f}..{max(v[c]):.0f})' for c in L),flush=True)
print('MORE2END')
