"""runstd.py <compiler> <std> <seed> <n> <workers> [--release]: std (copied, with velt/gen) whole against its unit."""
import sys,os,subprocess,collections,shutil,re,concurrent.futures as cf
from pathlib import Path
V,S0,seed,n,J=sys.argv[1],sys.argv[2],sys.argv[3],sys.argv[4],int(sys.argv[5]); rel=[a for a in sys.argv[6:] if a=="--release"]
here=Path(__file__).resolve().parent; W=Path(os.environ.get("UNIT_PROGRAMS_DIR","target/unit-programs")).resolve()/("std-"+Path(V).parent.name+"".join(rel))/seed; S=W/"std"
if not S.exists(): shutil.copytree(S0,S)
base={k:v for k,v in os.environ.items() if not k.startswith("VELT_") or k=="VELT_ZIG"}|{"VELT_STD":str(S),"VELT_BUILD_STAMP":"off","VELT_CACHE_WARM":"off","VELT_DEBUG_ALLOC":"1"}
def run(p,how):
    d=W/how/p; d.mkdir(parents=True,exist_ok=True); shutil.copy(W/"src"/p/"main.velt",d/"main.velt"); e=base|{"VELT_BUILD_CACHE":str(W/("cache-"+how))}
    e|={"VELT_UNITS":"off"} if how=="whole" else {"VELT_UNITS":"2","VELT_UNITS_MAKE":"1","VELT_UNITS_DISK":str(W/"units"),"VELT_UNITS_SAY":"1"}
    r=subprocess.run([V,"run",*rel,"main.velt"],cwd=d,env=e,capture_output=True,text=True,errors="replace",timeout=200)
    shutil.rmtree(d,ignore_errors=True)
    err="\n".join(l for l in r.stderr.split("\n") if not l.startswith("velt-units")); return r.returncode,r.stdout,re.sub("0x[0-9a-f]+","0x",err),"loaded from disk" in r.stderr
out=set()
for _ in range(9):
    shutil.rmtree(W/"src",ignore_errors=True); subprocess.run([sys.executable,str(here/"genstd.py"),seed,n,str(S),str(W/"src"),",".join(map(str,out))],check=True)
    (W/"empty").mkdir(exist_ok=True); (W/"empty"/"main.velt").write_text('import { Item } from "velt/gen";\nconsole.log(new Item("x").name);\n'); bad=set(); lines=(S/"gen"/"index.velt").read_text().split("\n")
    for u in ("off","2"):
        q=subprocess.run([V,"check","main.velt"],cwd=W/"empty",env=base|{"VELT_BUILD_CACHE":str(W/"cache-empty"),"VELT_UNITS":u,"VELT_UNITS_MAKE":"1","VELT_UNITS_DISK":str(W/"units")},capture_output=True,text=True)
        for m in re.finditer(r"gen/index.velt:(\d+):\d+: error",q.stderr): bad.add(int(next(re.match(r"export class G(\d+)",l).group(1) for l in reversed(lines[:int(m.group(1))]) if l.startswith("export class G"))))
    if not bad: break
    out|=bad
print("left out, as the checker refuses them in std:",len(out),"of",n,flush=True)
ps=sorted(x.name for x in (W/"src").iterdir()); run(ps[0],"unit"); c=collections.Counter()
def one(p): return p,run(p,"whole"),run(p,"unit")
with cf.ThreadPoolExecutor(J) as ex:
    for p,w,u in ex.map(one,ps):
        h=(W/"src"/p/"main.velt").read_text().split("\n")[0]; c["from disk"]+=u[3]; ref=lambda r:r[0]==1 and "error:" in r[2]
        k="same" if w[:2]==u[:2] and (w[2]==u[2] or ref(w)) else "whole refuses only" if ref(w) and u[0]==0 else "UNIT REFUSES" if ref(u) else "WHOLE WRONG" if w[0] not in(0,101) and u[0]==0 else "DIFFERS"
        c[k]+=1; c["exit %s"%w[0]]+=1
        if k!="same" or w[0]!=0: print(k,p,h,"| whole",w[0],(w[1][-80:]+w[2][:140]).replace("\n","|"),"| unit",u[0],(u[1][-80:]+u[2][:140]).replace("\n","|"),flush=True)
assert c["from disk"], "no unit was made: the module is refused"
print("ALL seed",seed,dict(c))
