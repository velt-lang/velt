"""linkone.py <rounds>: one captured link of cap/in, the linker alone, with the std objects given in different ways, in turn"""
import subprocess,os,sys,time,statistics as st,glob
D='/home/user/b9'; C=D+'/cap/in'; LLD=D+'/pk/join/lib/velt/lld'; N=int(sys.argv[1]); A=open(C+'/args').read().split('\n')[:-1]; M=dict(l.split('\t') for l in open(C+'/map').read().split('\n') if l)
W=D+'/cap/w'; os.makedirs(W,exist_ok=True); cwd=open(C+'/cwd').read().strip(); AR=glob.glob(os.path.expanduser('~/.rustup/toolchains/1.99*/lib/rustlib/*/bin/llvm-ar'))
std=[M[a] for a in A if '.std/' in a and a.endswith('.o') and '/hook' not in a]; hook=[M[a] for a in A if '.std/hook' in a]
def base(a): return M.get(a,a)
def args(sub,extra=()):
    out=[];done=False
    for a in A[2:]:
        f=base(a)
        if f in sub[0]:
            if not done: out+=sub[1]; done=True
            continue
        out.append(f)
    i=out.index('-o'); out[i+1]=W+'/out'; return ['-flavor','gnu',*out,*extra]
def do(a): b=time.perf_counter(); q=subprocess.run([LLD,*a],cwd=cwd,capture_output=True,text=True); t=(time.perf_counter()-b)*1000; assert q.returncode==0,q.stderr[-900:]; return t
do(['-flavor','gnu','-r','-o',W+'/std.o',*std]); do(['-flavor','gnu','-r','-o',W+'/all.o',*std,*hook])
if os.path.exists(W+'/std.a'): os.replace(W+'/std.a',W+'/old.a')
subprocess.run([AR[0] if AR else 'ar','rcs',W+'/std.a',*std],check=True)
if os.path.exists(W+'/thin.a'): os.replace(W+'/thin.a',W+'/oldthin.a')
subprocess.run([AR[0] if AR else 'ar','rcsT',W+'/thin.a',*std],check=True)
V={'as today':args(([],[])),'as today again':args(([],[])),'joined':args((std,[W+'/std.o'])),'joined, modules too':args((std+hook,[W+'/all.o'])),'archive':args((std,[W+'/std.a'])),'thin archive':args((std,[W+'/thin.a'])),'today, 1 thread':args(([],[]),['--threads=1']),'joined, 1 thread':args((std,[W+'/std.o']),['--threads=1']),'archive, 1 thread':args((std,[W+'/std.a']),['--threads=1']),'today, no build-id':args(([],[]),['--build-id=none'])}
T={k:[] for k in V}; L=list(V); S={}
for n in range(-2,N):
    for k in L[n%len(L):]+L[:n%len(L)]:
        t=do(V[k]); r=subprocess.run([W+'/out'],cwd=D+'/T/join',capture_output=True,text=True); assert r.returncode==0 and r.stdout,(k,r); S[k]=(os.path.getsize(W+'/out'),hash(r.stdout))
        if n>=0: T[k].append(t)
assert len({s[1] for s in S.values()})==1
print(len(std),'std objects,',len(hook),'modules;',N,'rounds')
for k in L: print(f'{k:22} median {st.median(T[k]):6.1f} best {min(T[k]):6.1f} ms; executable {S[k][0]/1024:.0f} KB')
