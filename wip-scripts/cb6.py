import subprocess,os,re,glob
from concurrent.futures import ThreadPoolExecutor
CLI=glob.glob("/root/rel/t/*/bin/velt")[0]
C={"main":("/root/bins/r70/velt","/root/stds/k70/std"),"head":("/root/bins/m5/velt","/root/stds/m5/std")}
R="/home/user/branches/m4"
import random,sys
G=[f for f in glob.glob("/root/stds/k70/tests/golden/**/*.velt",recursive=True) if not os.path.basename(f).startswith("_") and "package.velt" not in f and "/errors/" not in f and not os.path.exists(f[:-5]+".err")]
random.Random(3).shuffle(G)
P=[p for p in glob.glob(R+"/examples/*.velt")+glob.glob(R+"/examples/apps/*/src/main.velt")+[R+"/bench/chat/velt/server.velt"]+glob.glob(R+"/bench/**/*json*.velt",recursive=True)+glob.glob(R+"/bench/programs/*.velt") if "package.velt" not in p]
def one(p):
    o=[]
    for n,(b,s) in C.items():
        e=dict(os.environ,VELT_STD=s,VELT_HOME="/root/rel/home",VELT_BUILD_CACHE="off",VELT_NATIVE_FROM_SOURCE="1",VELT_CLI=CLI,VELT_ZIG="/root/zighome/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig")
        r=subprocess.run([b,"build",p,"--emit","vir"],capture_output=True,text=True,errors="replace",env=e,cwd="/root")
        fn=re.findall(r"^fn#\d+ .*?(_V\S+?)\(",r.stdout,re.M)
        o.append((r.returncode,len(fn),sum("cycles" in f for f in fn),r.stderr[-120:] if r.returncode else ""))
    return p,o
P=G[:700]
ch=same=bad=0;W=0
with ThreadPoolExecutor(4) as ex:
    for p,(a,b) in ex.map(one,P):
        if a[0] or b[0]: bad+=1; continue
        W+=(b[2]>5)
        if (a[2]>5)!=(b[2]>5): ch+=1; print("COLLECTOR",("added" if b[2]>5 else "gone"),p[len(R)+1:],a[1:3],b[1:3],flush=True)
        else: same+=1
print(len(P),"programs; with a change of the collector",ch,"same",same,"have it",W,"not built",bad)
