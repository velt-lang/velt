import re,random,subprocess,sys,statistics
from concurrent.futures import ThreadPoolExecutor
def loop(asm):
    L=asm.split("\n"); i=next(k for k,l in enumerate(L) if l.startswith("velt_main:")); j=next(k for k in range(i,len(L)) if ".Lfunc_end" in L[k])
    lab={L[k].split(":")[0]:k for k in range(i,j) if L[k].startswith(".LBB")}; best=(0,0)
    for k in range(i,j):
        m=re.match(r"\tj\w+\t(\.LBB\S+)",L[k])
        if m and m[1] in lab and lab[m[1]]<k:
            b=[l for l in L[lab[m[1]]:k+1] if re.match(r"\t[a-z]",l)]
            if sum("sqrt" in l for l in b)==6: best=(len(b),sum("(%rsp)" in l for l in b))
    return best
def one(a):
    f,seed=a
    L=open(f+".o3").read().split("\n"); i=next(k for k,l in enumerate(L) if 'i32 @velt_main' in l and "define" in l)
    s=next(k for k in range(i,len(L)) if re.match(r"bb(19|28)\.loopexit[.\w]*:",L[k]) and "phi" in L[k+1])+1; e=s
    while "= phi" in L[e]: e+=1
    z=next(k for k in range(i,len(L)) if L[k]=="}")
    for k in range(i+1,z): L[k]=re.sub(r"^(\d+):",r"v\1:",re.sub(r"%(\d+)\b",r"%v\1",L[k]))
    p=L[s:e]
    if seed: random.Random(seed).shuffle(p)
    t="\n".join(L[:s]+p+L[e:])
    r=subprocess.run(["/home/user/b/clang/clang","-O3","-Wno-override-module","--target=x86_64-unknown-linux-gnu","-march=x86-64-v2","-fPIC","-Xclang","-disable-llvm-passes","-S","-x","ir","-","-o","-"],input=t,capture_output=True,text=True)
    if "velt_main:" not in r.stdout: raise Exception(r.stderr[:400])
    return loop(r.stdout)
with ThreadPoolExecutor(4) as ex:
  for f in sys.argv[1:]:
    r=list(ex.map(one,[(f,s) for s in range(0,65)])); n=sorted(x[0] for x in r[1:])
    print(f,"as emitted",r[0],"| shuffled min",n[0],"median",statistics.median(n),"max",n[-1],"mean",round(statistics.mean(n),1))
