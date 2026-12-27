import subprocess,os,glob,re,random,sys,hashlib
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
R="/root/stds/t1"
F=[f for f in glob.glob(R+"/tests/golden/**/*.velt",recursive=True) if not os.path.basename(f).startswith("_") and os.path.basename(f)!="package.velt" and "/errors/" not in f and not os.path.exists(f[:-5]+".err")]
def cyc(f):
    t=open(f,errors="replace").read(); return len(re.findall(r"\bclass \w|=>|async |interface |Proxy|: any|WeakRef|import",t))
F.sort(key=lambda f:(-min(cyc(f),12),hashlib.sha1(f.encode()).hexdigest()))
N=int(sys.argv[1]);F=F[:N];print(len(F),flush=True)
def vir(v,f):
    r=subprocess.run(["/root/bins/%s/velt"%v,"build",f,"--emit","vir"],env=dict(os.environ,VELT_STD=R+"/std",VELT_HOME="/root/insthome",VELT_BUILD_CACHE="off",VELT_LOWER_PROFILE="1"),capture_output=True,errors="replace",text=True,timeout=400)
    o=r.stdout; names={}
    for m in re.finditer(r"^fn#(\d+) (?:\w+ )*?(\S+?)\(",o,re.M): names[m[1]]=m[2]
    st={m[1]:re.sub(r"(fn|static|agg)#\d+",r"\1",m[2]) for m in re.finditer(r"^static#(\d+) (.*)$",o,re.M)}
    body=o[o.find("\nfn#"):] if "\nfn#" in o else ""
    body=re.sub(r"static#(\d+)",lambda m:"static<"+hashlib.sha1(st.get(m[1],"?").encode()).hexdigest()[:8]+">",re.sub(r"fn#(\d+)",lambda m:"fn<"+names.get(m[1],"?")+">",body))
    body=re.sub(r"(agg|extern)#\d+",r"\1",body)
    fs=Counter(re.split(r"\n(?=fn<)",body))
    passes=len(set(re.findall(r"velt-lower: pass (\d+)[: ]",r.stderr)))
    return r.returncode,fs,passes,Counter(st.values()),r.stderr[-300:],len(o)
P=Counter();n=d=bad=0
def one(f):
    try: return f,vir("t0",f),vir("t2",f)
    except Exception as e: return f,str(e),None
with ThreadPoolExecutor(4) as ex:
    for f,a,b in ex.map(one,F):
        n+=1
        if b is None: print("EXC",f,a,flush=True);continue
        P[(a[2],b[2])]+=1
        if a[0] or b[0]:
            bad+=1
            if a[0]!=b[0]: d+=1;print("DIFF rc",f,a[0],b[0],b[4],flush=True)
        elif a[1]!=b[1] or a[3]!=b[3]:
            d+=1; x,y=a[1]-b[1],b[1]-a[1]
            nm=lambda c:[k.split("(")[0][:90] for k in list(c)[:4]]
            print("DIFF",f,"passes",a[2],b[2],"fns",len(a[1]),len(b[1]),sum(x.values()),sum(y.values()),nm(x),nm(y),"statics",sum((a[3]-b[3]).values()),sum((b[3]-a[3]).values()),flush=True)
        if n%100==0: print(n,"differ",d,"not built",bad,dict(P),flush=True)
print("DONE",n,"differ",d,"not built",bad,dict(P))
