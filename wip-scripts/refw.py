import subprocess,os,glob,random,sys,shutil
from concurrent.futures import ThreadPoolExecutor
from collections import Counter
R="/root/stds/w1";V=sys.argv[1];N=int(sys.argv[2]);seed=int(sys.argv[3])
F=[f for f in glob.glob(R+"/tests/golden/**/*.velt",recursive=True) if not os.path.basename(f).startswith("_") and os.path.basename(f)!="package.velt" and "/errors/" not in f and not os.path.exists(f[:-5]+".err")]
random.Random(seed).shuffle(F);F=F[:N] if len(sys.argv)<5 else sys.argv[4:]
def one(x):
    k,f=x;d=f"/root/refw/{V}{k}";shutil.rmtree(d,ignore_errors=True);os.makedirs(d)
    e=dict(os.environ,VELT_STD=R+"/std",VELT_HOME="/root/insthome",VELT_BUILD_CACHE="/root/ab/cache"+V,VELT_BUILD_STAMP="off",VELT_CACHE_WARM="off",VELT_UNITS="always",VELT_UNITS_SAY="1",VELT_UNITS_WALK_CHECK="1",VELT_LIVE_CHECK="1",VELT_ZIG="/root/zighome/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig")
    r=subprocess.run([f"/root/bins/{V}/velt","build",f,"-o",d+"/app"],cwd=d,env=e,capture_output=True,text=True,errors="replace",timeout=600)
    shutil.rmtree(d,ignore_errors=True)
    if r.returncode and ("ICE" in r.stderr or "panicked" in r.stderr): return f,r.returncode,["ICE "+r.stderr[r.stderr.find("ICE"):][:300]]
    w=[l for l in r.stderr.split("\n") if "whole-program" in l or "can't serve" in l or "is made by" in l]
    return f,r.returncode,w
C=Counter()
with ThreadPoolExecutor(2) as ex:
    for f,rc,w in ex.map(one,enumerate(F)):
        C["n"]+=1;C["rc"]+=rc!=0
        if w: C[w[0][:120]]+=1; print(os.path.basename(f),w[0][:160],flush=True)
print(V,C.most_common())
