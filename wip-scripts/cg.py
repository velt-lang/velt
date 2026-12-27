# cg.py <bin dir> <std> <always|off> <program> <tag>: instructions of a build after an edit, warm caches
import subprocess,os,sys,re,shutil
b,s,u,p,tag=sys.argv[1:6]
D="/root/cg/"+tag; os.makedirs(D,exist_ok=True)
src=open(p).read(); f=D+"/"+os.path.basename(p)
inplace=p.startswith("/root/cgt/")
if inplace: f=p
root=os.path.dirname(p)
for x in ([] if inplace else os.listdir(root)):
    if root.endswith(("velt","src")) and x.endswith(".velt") and x!=os.path.basename(p): shutil.copy(root+"/"+x,D)
e=dict(os.environ,VELT_STD=s,VELT_HOME="/root/rel/home",VELT_BUILD_CACHE=D+"/cache",VELT_UNITS=u,VELT_NATIVE_FROM_SOURCE="1",VELT_CLI="/root/rel/t/velt-0.6.0-x86_64-unknown-linux-gnu/bin/velt",VELT_CACHE_WARM="off",VELT_ZIG="/root/zighome/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig")
def run(n,pre=[]):
    open(f,"w").write(src+f"\n// edit {n} {os.getpid()}\n")
    r=subprocess.run(pre+[b+"/velt","build",f,"-o",D+"/out"],capture_output=True,text=True,errors="replace",env=e,cwd=D)
    if r.returncode: print("FAILED",r.stderr[-400:]); sys.exit(1)
    return r.stderr
if u!="off":
    w=subprocess.run([b+"/velt","cache","warm"],capture_output=True,text=True,env=dict(e,VELT_UNITS="auto",VELT_CACHE_WARM="on"),cwd=D); print("warm",w.returncode,(w.stdout+w.stderr)[-200:].strip())
run(1);run(2);run(3)
import atexit; atexit.register(lambda: inplace and open(f,"w").write(src))
o=D+"/cg.out"
t=run(4,["valgrind","--tool=callgrind","--callgrind-out-file="+o])
m=re.search(r"Collected : (\d+)",t); print(tag,u,round(int(m[1])/1e6,1),"M",flush=True)
