# seeded build after an edit against a first build of the edited text: object bytes and output
import subprocess,os,glob,re,random,sys,shutil,threading
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
R="/root/stds/t1";B="/root/bins/t2/velt";W="/root/e7705t";os.makedirs(W,exist_ok=True)
N=int(sys.argv[1]);rnd=random.Random(int(sys.argv[2]))
F=[]
for f in glob.glob(R+"/tests/golden/lang/*.velt")+glob.glob(R+"/tests/golden/std/*.velt")+glob.glob(R+"/tests/golden/m*/*.velt"):
    b=os.path.basename(f)
    if b.startswith("_") or os.path.exists(f[:-5]+".err") or not os.path.exists(f[:-5]+".out"): continue
    t=open(f,errors="replace").read()
    if re.search(r'from "\.|import\("\.|import\.meta|Date\.now|performance|random|process\.exit',t): continue
    F.append((f,t))
hot=[x for x in F if re.search(r"spawn\(|parallel|transfer|shared\(|WeakRef|WeakMap",x[1])]
rnd.shuffle(hot);hot=hot[:N];print(len(F),len(hot),flush=True)
RING="""
interface ZSeen { zseen(): number; }
class ZNode { next: ZNode | null = null; on: (() => number) | null = null; held: any = null; by: ZSeen | null = null; n = 1; }
class ZEye implements ZSeen { constructor(public of: ZNode) {} zseen(): number { return this.of.n; } }
function zring(n: number): ZNode {
  const a = new ZNode(); const b = new ZNode(); a.n = n; a.next = b; b.next = a; /*E*/
  return a;
}
let ztotal = 0;
for (let i = 0; i < 300; i++) ztotal += zring(i).n;
console.log("z", ztotal);
"""
E=["let c = 0; a.on = () => { c++; return c + b.n; };","const h = { me: a, get(): number { return this.me.n; } }; a.held = h; b.held = () => h.get();","a.on = () => b.n + a.n;","a.held = () => b.n;","a.by = new ZEye(b);","a.held = b;","const fs = [1, 2].map((x) => x * n); a.n += fs.length;","const gen = (function* () { yield b; yield a; })(); for (const g of gen) a.n += g.n;","const p = (async () => { await 0; return b.n; })(); p.then((v) => { a.n += v; });"]
def env(c): return dict(os.environ,VELT_STD=R+"/std",VELT_HOME="/root/insthome",VELT_BUILD_CACHE=c,VELT_BUILD_STAMP="off",VELT_LOWER_PROFILE="1",VELT_ZIG="/root/zighome/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig")
def build(d,src,c):
    open(d+"/main.velt","w").write(src)
    r=subprocess.run([B,"build","main.velt","-o","app"],cwd=d,env=env(c),capture_output=True,text=True,errors="replace",timeout=600)
    o=next((open(p,"rb").read() for p in (d+"/app.o",d+"/main.o") if os.path.exists(p)),b"")
    return r.returncode,len(set(re.findall(r"velt-lower: pass (\d+)",r.stderr))),o,r.stderr[-400:]
def run(d):
    try: r=subprocess.run(["./app"],cwd=d,capture_output=True,timeout=60,stdin=subprocess.DEVNULL,env=dict(os.environ,VELT_DEBUG_ALLOC="1")); return r.returncode,r.stdout,re.sub(rb"0x[0-9a-f]+",b"",r.stderr)[-200:]
    except subprocess.TimeoutExpired: return "TIMEOUT",b"",b""
P=Counter();L=threading.Lock();S=Counter()
def one(k):
    f,t=hot[k];d=f"{W}/w{k}"
    shutil.rmtree(d,ignore_errors=True);os.makedirs(d)
    a,b=rnd.sample(E,2); k=k%2 if False else k;base=t+RING
    if k%3==0: v0,v1=base,base.replace("/*E*/",a)
    elif k%3==1: v0,v1=base.replace("/*E*/",a),base.replace("/*E*/",a+" "+b)
    else: v0,v1=base.replace("/*E*/",a+" "+b),base.replace("/*E*/",b)
    n=build(d,v1,d+"/cn")
    if n[0]: 
        with L: S["not built"]+=1
        shutil.rmtree(d,ignore_errors=True);return
    y=run(d)
    build(d,v0,d+"/c");s=build(d,v1,d+"/c");x=run(d) if s[0]==0 else ("nobuild",s[3])
    if x!=y: x=run(d)
    with L:
        S["n"]+=1;P[(n[1],s[1])]+=1
        if x!=y: S["bad"]+=1;print("RUN",os.path.basename(f),k%3,a,b,x[0],x[1][-100:],x[2][-150:] if len(x)>2 else "",y[0],y[1][-100:],y[2][-150:],flush=True)
        elif s[2]!=n[2]: S["obj"]+=1;print("OBJ",os.path.basename(f),k%3,a,"|",b,"passes",n[1],s[1],len(n[2]),len(s[2]),flush=True)
        if S["n"]%50==0: print(dict(S),sorted(P.items()),flush=True)
    shutil.rmtree(d,ignore_errors=True)
with ThreadPoolExecutor(4) as ex: list(ex.map(one,range(len(hot))))
print("DONE",dict(S),sorted(P.items()))
