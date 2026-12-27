import subprocess,os,glob,hashlib,random,re
from concurrent.futures import ThreadPoolExecutor
R="/root/stds/k70"
F=[f for f in glob.glob(R+"/tests/golden/**/*.velt",recursive=True)+glob.glob(R+"/tests/golden/**/*.ts*",recursive=True) if not os.path.basename(f).startswith("_") and os.path.basename(f)!="package.velt" and "/errors/" not in f and not os.path.exists(f.rsplit(".",1)[0]+".err")]
random.Random(5).shuffle(F)
def rank(f):
    t=open(f,errors="replace").read()
    fs=re.findall(r"^\s*(?:export )?function (\w+)\([^{]*;\s*$",t,re.M)
    over=bool(fs) or "overload" in f or re.search(r"\{\s*\([^)]*\):[^}]*;\s*\(",t)
    view="as any" in t or ": any" in t or "Record<" in t or "Proxy" in t
    cyc=re.search(r"class \w",t) and re.search(r"\| null|\[\]",t)
    clo="=>" in t or "async" in t
    return -(8*bool(over)+4*bool(view)+2*bool(cyc)+bool(clo))
r={f:rank(f) for f in F};F.sort(key=lambda f:r[f])
print(len(F),"files",sum(r[f]<=-8 for f in F),"overload",sum(-8<r[f]<=-4 for f in F),"views",flush=True)
def vir(v,f,x):
    p=subprocess.run(["/root/bins/%s/velt"%v,"build",f,"--emit","vir"]+x,env=dict(os.environ,VELT_STD=R+"/std",VELT_HOME="/root/insthome",VELT_BUILD_CACHE="off"),capture_output=True,errors="replace",text=True,timeout=400)
    return p.returncode,hashlib.sha1(p.stdout.encode()).hexdigest(),p.stderr[-300:]
def one(x):
    i,f=x;o=["--release"] if i%4==0 else []
    try: return f,o,vir("r70",f,o),vir("r87b",f,o)
    except Exception as e: return f,o,(9,str(e),""),(8,"","")
n=d=bad=0
with ThreadPoolExecutor(3) as ex:
    for f,o,a,b in ex.map(one,enumerate(F)):
        n+=1
        if a[:2]!=b[:2]: d+=1;print("DIFF",f,o,a,b,flush=True)
        elif a[0]: bad+=1
        if n%200==0: print(n,"differ",d,"not built by either",bad,"rank",r[f],flush=True)
print("DONE",n,"differ",d,"not built by either",bad)
