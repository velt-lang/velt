/home/user/b/clang/clang -O3 -Wno-override-module --target=x86_64-unknown-linux-gnu -march=x86-64-v2 -fPIC -S -emit-llvm -x ir $1 -o $1.o3 2>/dev/null
python3 - $1.o3 <<'P'
import re,sys
L=open(sys.argv[1]).read().split("\n")
i=next(k for k,l in enumerate(L) if 'i32 @velt_main' in l and "define" in l); j=next(k for k in range(i,len(L)) if L[k]=="}")
n=None;print("==",sys.argv[1])
blk=[]
for l in L[i:j+1]:
    m=re.match(r"([\w.]+):.*?(preds = .*)?$",l)
    if m and not l.startswith(" "): blk.append([m[1],m[2] or "",[]])
    elif blk: blk[-1][2].append(l)
for n,p,b in blk:
    t="\n".join(b); q=t.count("@llvm.sqrt.f64(d"); v=t.count("@llvm.sqrt.v")
    if q or v or len(b)>60: print(n,p[:90],"insns",len(b),"sqrt",q,"vec",v,"| shuffles",t.count("shufflevector"),"ins",t.count("insertelement"),"ext",t.count("extractelement"),"load",t.count(" load "),"store",t.count("  store "), "->",b[-2:][0].strip()[:90])
P
