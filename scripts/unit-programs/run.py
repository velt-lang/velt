"""run.py <compiler> <std> <seed> <n> <workers> [--release]: whole against the unit; prints differences and counts."""
import sys,os,subprocess,collections,concurrent.futures as cf,shutil,re
from pathlib import Path
V,S,seed,n,J=sys.argv[1],sys.argv[2],sys.argv[3],int(sys.argv[4]),int(sys.argv[5]); rel=["--release"] if "--release" in sys.argv else []
tag=Path(V).parent.name+("r" if rel else ""); D=Path(os.environ.get("UNIT_PROGRAMS_DIR","target/unit-programs")).resolve()/tag/seed; src=D/"src"
subprocess.run([sys.executable,str(Path(__file__).resolve().parent/"gen.py"),seed,str(n),str(src)],check=True)
base={k:v for k,v in os.environ.items() if not k.startswith("VELT_") or k=="VELT_ZIG"}|{"VELT_STD":S,"VELT_BUILD_STAMP":"off","VELT_CACHE_WARM":"off","VELT_DEBUG_ALLOC":"1"}
C=D.parent
def run(p,how):
    d=D/how/p; d.mkdir(parents=True,exist_ok=True); shutil.copy(src/p/"main.velt",d/"main.velt")
    e=base|{"VELT_BUILD_CACHE":str(C/("cache-"+how))}
    e|={"VELT_UNITS":"off"} if how=="whole" else {"VELT_UNITS":os.environ.get("UMODE","2"),"VELT_UNITS_MAKE":"1","VELT_UNITS_DISK":str(C/"units"),"VELT_UNITS_SAY":"1","VELT_UNITS_PACKAGES":"0"}
    try: r=subprocess.run([V,"run",*rel,"main.velt"],cwd=d,env=e,capture_output=True,text=True,errors="replace",timeout=120)
    except subprocess.TimeoutExpired: return "timeout","","",""
    shutil.rmtree(d,ignore_errors=True)
    keep=[l for l in r.stderr.split("\n") if not l.startswith("velt-units")]; say=[l for l in r.stderr.split("\n") if l.startswith("velt-units")]
    return r.returncode,r.stdout,"\n".join(keep).replace("/%s/"%how,"/"),"\n".join(say)
def one(p):
    w=run(p,"whole"); u=run(p,"unit"); head=(src/p/"main.velt").read_text().split("\n")[0]
    from_unit="loaded from disk" in u[3]
    if w[:3]!=u[:3]: return p,"DIFFERS",head,w,u,from_unit
    return p,"same",head,w,u,from_unit
subprocess.run([V,"check","main.velt"],cwd=src/"p00000",env=base|{"VELT_UNITS":"2","VELT_UNITS_MAKE":"1","VELT_UNITS_DISK":str(C/"units"),"VELT_BUILD_CACHE":str(C/"cache-unit"),"VELT_UNITS_PACKAGES":"0"},capture_output=True)
probe=run("p00000","unit"); print("first run says:",probe[3][:200]); assert "loaded from disk" in probe[3], "the unit is not used"
c=collections.Counter(); kinds=collections.Counter(); why=collections.Counter()
with cf.ThreadPoolExecutor(J) as ex:
    for p,k,h,w,u,f in ex.map(one,sorted(x.name for x in src.iterdir())):
        c[k]+=1; c["exit %s"%w[0]]+=1; ran="error:" not in w[2] or w[0]==0
        c["ran" if ran else "refused by both" if k=="same" else "refused"]+=1; c["NOT from the unit"]+=not f
        if ran: c["ran with the unit from disk"]+=f; kinds[h.split()[1]]+=1
        else: why[re.sub(r"main.velt:[0-9:]+","",next((l for l in w[2].split("\n") if "error" in l),""))[:110]]+=1
        if k=="DIFFERS": print("==",p,h,"\nwhole",w[0],w[1][-500:],w[2][-700:],"\nunit",u[0],u[1][-500:],u[2][-900:],flush=True)
        elif w[0] not in (0,1): print("BOTH",w[0],p,h,w[2][-160:].replace("\n","|"),flush=True)
print("ALL seed",seed,dict(c)); print("ran, by kind",dict(kinds)); print("refused:"); [print("  ",v,k) for k,v in why.most_common(14)]
