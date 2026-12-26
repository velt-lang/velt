import re,sys,glob
O='/home/user/build/ab/'; P=sys.argv[1]; W=sys.argv[2:]
def rows(w):
    R=[]
    for p in sorted(glob.glob(f'{O}{P}.{w}.*[0-9]'),key=lambda p:int(p.rsplit('.',1)[1])):
        if open(p+'.rc').read().strip()!='0': print('FAILED',p); continue
        t=open(p,errors='replace').read(); d={}
        for m in re.finditer(r'^velt: ([a-z ]+?) +([\d.]+) ms',t,re.M):
            k=m[1]
            if k.startswith(' '): k='  '+k.strip()
            d[k]=d.get(k,0)+float(m[2])
        R.append(d)
    return R
A={w:rows(w) for w in W}
def med(v): v=sorted(v); return v[len(v)//2]
ks=[]
for w in W:
    for d in A[w]:
        for k in d:
            if k not in ks: ks.append(k)
print(f"{'':20}"+''.join(f'{w+" median":>12}{"best":>9}' for w in W))
for k in ks: print(f'{k:20}'+''.join((f'{med([d.get(k,0) for d in A[w]]):12.1f}{min(d.get(k,0) for d in A[w]):9.1f}' if any(k in d for d in A[w]) else ' '*21) for w in W))
for w in W: print(w,'totals',[round(d['total']) for d in A[w]])
