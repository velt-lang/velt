import re,os,subprocess,itertools,shutil,sys
from concurrent.futures import ThreadPoolExecutor
src=open("/root/e7705t.py").read(); ring=re.search(r'RING="""(.*?)"""',src,re.S)[1].replace("i < 300","i < 6000"); E=eval(re.search(r"^E=(\[.*\])$",src,re.M)[1])
R="/root/stds/t1";W="/root/leak";shutil.rmtree(W,ignore_errors=True);os.makedirs(W)
import glob,random
G=[f for f in glob.glob(R+"/tests/golden/lang/*cycl*.velt")+glob.glob(R+"/tests/golden/std/*cycl*.velt")+glob.glob(R+"/tests/golden/lang/*closure*.velt") if not os.path.basename(f).startswith("_") and os.path.exists(f[:-5]+".out") and 'from "./' not in open(f).read()]
random.Random(4).shuffle(G)
jobs=[("ring","",a,b) for a in E for b in [None]]+[("ring","",a,b) for a,b in itertools.permutations(E,2)][::7]+[(os.path.basename(g),open(g).read(),E[i%len(E)],None) for i,g in enumerate(G[:6])]
def env(c): return dict(os.environ,VELT_STD=R+"/std",VELT_HOME="/root/insthome",VELT_BUILD_CACHE=c,VELT_BUILD_STAMP="off",VELT_ZIG="/root/zighome/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig")
def br(v,d,s,c,go=True):
    open(d+"/main.velt","w").write(s)
    r=subprocess.run(["/root/bins/%s/velt"%v,"build","main.velt","-o","app"],cwd=d,env=env(c),capture_output=True,text=True,errors="replace",timeout=600)
    if r.returncode: return "nobuild "+r.stderr[-150:]
    if not go: return
    x=subprocess.run(["./app"],cwd=d,capture_output=True,text=True,errors="replace",env=dict(os.environ,VELT_RC_STATS="1"),timeout=60)
    m=re.search(r"blocks=(\d+)/(\d+)",x.stderr+x.stdout); return (m[1],m[2]) if m else "none "+x.stderr[-100:]
def one(j):
    i,(n,t,a,b)=j;d=f"{W}/{i}";os.makedirs(d);base=t+ring
    v0=base.replace("/*E*/",a if b else "");v1=base.replace("/*E*/",a+" "+b if b else a)
    o=br("t0",d,v1,d+"/c0");f=br("t2",d,v1,d+"/c1");br("t2",d,v0,d+"/c2",False);e=br("t2",d,v1,d+"/c2")
    shutil.rmtree(d);return n,a,b,o,f,e
leak=diff=k=0
with ThreadPoolExecutor(3) as ex:
    for n,a,b,o,f,e in ex.map(one,enumerate(jobs)):
        k+=1; l=lambda x:not isinstance(x,tuple) or x[0]!=x[1]
        if not(o==f==e): diff+=1;print("DIFF",n,a,b,o,f,e,flush=True)
        elif l(f): leak+=1;print("LEFT in all three",n,a,b,f,flush=True)
print("DONE",k,"differ",diff,"left the same in all three",leak)
