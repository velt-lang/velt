"""five2.py <rounds> <programs> <side=velt>...: (b) the first debug build of a server in a home warmed by `velt cache warm` and by what
`velt install` starts, (c) the same after one build of another server; every side in turn, a warmed home copied for each build. http-server is
an ordinary dependency by its path. Prints medians, the stages of the build, and the functions found."""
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
for p in MINE:
    for c in L:
        for q in {p,OTHER[p]}: SRC[c,q]=open(f'{tree(c)}/{P[q][0]}').read()
    M={}
    try:
        for n in range(ROUNDS):
            for c in L[n%len(L):]+L[:n%len(L)]:
                with turn(c):
                    keep(c,'b',lambda: warmed(c)); A.setdefault((p,'(b)'),{}).setdefault(c,[]).append(build(c,p,f'b{n}')[0]); settle()
                    if n==0: keep(c,'b',lambda: 0); M[c]=build(c,p,'stages','--timings')[1]; settle()
                    keep(c,'c-'+OTHER[p],lambda: (warmed(c),build(c,OTHER[p],'other'))); A.setdefault((p,'(c)'),{}).setdefault(c,[]).append(build(c,p,f'c{n}')[0]); settle()
    finally:
        for c in L:
            for q in {p,OTHER[p]}: open(f'{tree(c)}/{P[q][0]}','w').write(SRC[c,q])
    for (q,x),v in A.items():
        if q==p: print(f'{p:13}{x:5}'+'  '.join(f'{c} {st.median(v[c]):6.0f} ({min(v[c]):.0f}..{max(v[c]):.0f})' for c in L),flush=True)
    for c in L: print('   ',c,' '.join(f'{a} {b}' for a,b in re.findall(r'^velt: (sema|lower|codegen|link|total)\s+([\d.]+) ms',M[c],re.M)),re.findall(r'(\d+ of \d+) functions',M[c]),flush=True)
print('FIVE2END')
