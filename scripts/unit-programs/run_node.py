"""Each program of <dir> beside Node: run_node.py <velt> <std> <dir> <workers> [--release]."""
import sys,os,subprocess,collections,concurrent.futures as cf
from pathlib import Path
V,S,D,J=sys.argv[1],sys.argv[2],Path(sys.argv[3]),int(sys.argv[4]); rel=sys.argv[5:]; tag=Path(V).parent.name+"".join(rel)
e={k:v for k,v in os.environ.items() if not k.startswith("VELT_") or k=="VELT_ZIG"}|{"VELT_STD":S,"VELT_BUILD_STAMP":"off","VELT_CACHE_WARM":"off","VELT_DEBUG_ALLOC":"1","VELT_UNITS":"off","VELT_BUILD_CACHE":str(D.resolve().parent/("cache-"+tag))}
def one(d):
    nf=d/"node.out"
    if not nf.exists():
        (d/"m.ts").write_text((d/"main.velt").read_text()); r=subprocess.run(["node","--experimental-transform-types","m.ts"],cwd=d,capture_output=True,text=True); nf.write_text(str(r.returncode)+"\n"+r.stdout)
    r=subprocess.run([V,"run",*rel,"main.velt"],cwd=d,env=e,capture_output=True,text=True,errors="replace",timeout=200)
    if "error:" in r.stderr and r.returncode==1: return d.name,"refused",r.stderr[:160]
    return d.name,"same" if f"{r.returncode}\n{r.stdout}"==nf.read_text() else "WRONG",f"{r.returncode} "+(r.stdout[-60:]+r.stderr[-120:]).replace("\n","|")
c=collections.Counter()
with cf.ThreadPoolExecutor(J) as ex:
    for n,k,w in ex.map(one,sorted(x for x in D.iterdir() if x.is_dir())):
        c[k]+=1
        if k!="same": print(k,n,w,flush=True)
print("ALL",tag,dict(c))
