"""rows.py OUT side=velt:std[:srcroot] ... [-- filter ...]: cachegrind instructions per program and side, 4 at a time."""
import os,re,subprocess,sys,hashlib
from concurrent.futures import ThreadPoolExecutor
sys.path.insert(0,"/home/user/velt/bench"); import run_vs_ref as r
W="/home/user/b/rows"
# main does not build v0.6.0's source of these: both sides build main's
HEADSRC={"classes.velt","nbody.velt","json/stringify.velt"}
a=sys.argv[1:]; out=a[0]; rest=a[1:]; filt=[]
if "--" in rest: i=rest.index("--"); filt=rest[i+1:]; rest=rest[:i]
sides={}
for s in rest:
    n,v=s.split("=",1); velt,std=v.split(":"); sides[n]=(velt,std)
names=[p for p in r.programs(f"{W}/head") if p in set(r.programs(f"{W}/base")) and "fetch/" not in p]
if filt: names=[n for n in names if any((n==f[1:]+".velt") if f[0]=="=" else f in n for f in filt)]
os.makedirs(out,exist_ok=True)
def one(j):
    name,side=j; velt,std=sides[side]; flat=name[:-5].replace("/","_"); last=""
    home=f"{out}/home-{side}"; os.makedirs(home,exist_ok=True)
    for origin in (("head",) if name in HEADSRC else ("base","head")):
        exe=f"{out}/{flat}.{origin}.{side}"
        # both sides must build one source: the base ref's when every side builds it
        env=dict(os.environ,VELT_STD=std,VELT_HOME=home)
        # v0.6.0 takes the system's clang: give it main's (the pinned zig's), so both have one LLVM.
        if side=="v060": env["VELT_CLANG"]="/home/user/b/clang/clang"
        p=subprocess.run([velt,"build","--release","--backend","llvm",f"{W}/{origin}/bench/{name}","-o",exe],env=env,capture_output=True,text=True)
        t=p.stdout+p.stderr
        if p.returncode or "debug build" in t: last=t[-300:]; continue
        yield_=origin; break
    else: return name,side,None,None,"BUILD "+last
    env=dict(os.environ,VELT_THREADS="1",STDPORT_INPUTS=f"{W}/target-{yield_}/stdport-inputs")
    if name.startswith("async/"): env["VELT_RESCUE"]="0"
    p=subprocess.run(["timeout","900","valgrind","--tool=cachegrind","--cache-sim=no",f"--cachegrind-out-file={out}/{flat}.{side}.cg",exe],env=env,capture_output=True,cwd=f"{W}/{yield_}")
    m=re.search(rb"I\s+refs:\s+([\d,]+)",p.stderr)
    return name,side,yield_,int(m.group(1).replace(b",",b"")) if m and p.returncode==0 else None,hashlib.md5(p.stdout).hexdigest()
res={}
with ThreadPoolExecutor(4) as ex:
    for name,side,origin,n,h in ex.map(one,[(n,s) for n in names for s in sides]):
        res[name,side]=(origin,n,h)
ks=list(sides); f=open(f"{out}/rows.tsv","w")
for n in names:
    row=[n[:-5]]; b=res[n,ks[0]]
    for k in ks:
        o,v,h=res[n,k]; row.append(f"{v:,}" if v else "FAIL "+h[:200])
        if k!=ks[0] and v and b[1]: row.append(f"{100*(v-b[1])/b[1]:+.2f}%"+("" if h==b[2] else " OUTPUT DIFFERS")+("" if o==b[0] else " SOURCE DIFFERS"))
    l="\t".join(row); f.write(l+"\n"); print(l)
