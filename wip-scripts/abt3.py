import subprocess,os,glob,random,sys,shutil,threading
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
R="/root/stds/w1";W="/root/abt";n0,seed,B=int(sys.argv[1]),int(sys.argv[2]),sys.argv[3]
F=[f for f in glob.glob(R+"/tests/golden/**/*.velt",recursive=True) if not os.path.basename(f).startswith("_") and os.path.basename(f)!="package.velt" and "/errors/" not in f and not os.path.exists(f[:-5]+".err")]
random.Random(seed).shuffle(F);F=F[:n0]
def b(f,k,t,u="always"):
    d=f"{W}/{k}";shutil.rmtree(d,ignore_errors=True);os.makedirs(d)
    e=dict(os.environ,VELT_STD=R+"/std",VELT_HOME="/root/insthome",VELT_BUILD_CACHE="/root/ab/cache"+t.split("/")[3],VELT_BUILD_STAMP="off",VELT_CACHE_WARM="off",VELT_UNITS=u,VELT_ZIG="/root/zighome/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig")
    r=subprocess.run([t,"build",f,"-o",d+"/app"],cwd=d,env=e,capture_output=True,text=True,errors="replace",timeout=600)
    o=open(d+"/app.o","rb").read() if os.path.exists(d+"/app.o") else (open(d+"/app","rb").read() if os.path.exists(d+"/app") else b"")
    shutil.rmtree(d,ignore_errors=True);return r.returncode,o,r.stderr[-500:]
S=Counter()
def one(x):
    k,f=x
    try: return f,b(f,k,"/root/bins/d1/velt"),b(f,k,"/root/bins/d3/velt")
    except Exception as e: return f,(1,b"",str(e)),(2,b"","")
with ThreadPoolExecutor(int(sys.argv[4])) as ex:
    for f,x,y in ex.map(one,enumerate(F)):
        S["n"]+=1
        if x[0]!=y[0]: S["rc"]+=1;print("RC",f,x[0],y[0],y[2][-400:].replace("\n"," | "),flush=True)
        elif x[0]: S["neither"]+=1
        elif x[1]!=y[1]: S["obj"]+=1;print("OBJ",f,len(x[1]),len(y[1]),flush=True)
        if S["n"]%50==0: print(dict(S),flush=True)
print("DONE",dict(S))
