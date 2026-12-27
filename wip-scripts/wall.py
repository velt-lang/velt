import subprocess,os,time,statistics as st,glob,sys,shutil
CLI=glob.glob("/root/rel/t/*/bin/velt")[0]
V60=glob.glob("/root/v060/x/*/bin/velt")[0]
SRC="/root/cgt"; T="/root/wl"
def tree(n,std=None):
    d=f"{T}/{n}"
    if not os.path.isdir(d): shutil.copytree(SRC,d,symlinks=True)
    return d
K={"unit before":("/root/bins/wm/velt","always"),"unit after":("/root/bins/w3/velt","always"),"whole":("/root/bins/w3/velt","off"),"0.6.0":(V60,None)}
P=["hello.velt","examples/wordfreq.velt","examples/http_hello.velt","bench/chat/velt/server.velt"]
def env(n,d):
    b,u=K[n]; e=dict(os.environ,VELT_BUILD_CACHE=d+"/.cache",VELT_CACHE_WARM="off",VELT_NATIVE_FROM_SOURCE="1",VELT_ZIG="/root/zighome/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig")
    if u: e.update(VELT_UNITS=u,VELT_STD=d+"/std",VELT_CLI=CLI,VELT_HOME="/root/rel/home")
    else: e.update(VELT_HOME=T+"/home060")
    return e
def run(n,p,cmd):
    d=tree(n); f=d+"/"+p
    open(f,"a").write("// %s\n"%time.time_ns())
    a=[K[n][0],cmd,f]+(["-o",d+"/out"] if cmd=="build" else [])
    t=time.time(); r=subprocess.run(a,env=env(n,d),capture_output=True,text=True,errors="replace",cwd=os.path.dirname(f)); t=(time.time()-t)*1000
    return t if r.returncode==0 else (print("FAIL",n,p,cmd,r.stderr[-300:]),None)[1]
for n in K:
    d=tree(n); shutil.copy("/root/hello.velt",d+"/hello.velt")
    if K[n][1]=="always": subprocess.run([K[n][0],"cache","warm"],env=dict(env(n,d),VELT_UNITS="auto",VELT_CACHE_WARM="on"),capture_output=True)
N=int(sys.argv[1])
for cmd in ("build","check"):
    for p in P:
        R={n:[] for n in K}
        for n in K:
            for _ in range(2): run(n,p,cmd)
        for _ in range(N):
            for n in K: R[n].append(run(n,p,cmd))
        print(cmd,p.split("/")[-1]," ".join(f"{n}: {st.median(v):.1f} (min {min(v):.1f})" if None not in v else f"{n}: fail" for n,v in R.items()),flush=True)
