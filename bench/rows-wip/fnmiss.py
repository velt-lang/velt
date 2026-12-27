"""fnmiss.py <cachegrind out> [n]: misses per function (summed over files/lines), sorted by I1 misses"""
import sys,re,collections
f=sys.argv[1]; N=int(sys.argv[2]) if len(sys.argv)>2 else 30; A=collections.defaultdict(lambda:[0]*20); fn=None
for l in open(f,errors='replace'):
    if l.startswith('events:'): ev=l.split()[1:]
    elif l.startswith('fn='): fn=re.sub(r'::h[0-9a-f]{16}$','',l[3:].strip())
    elif l[0].isdigit() and fn is not None:
        a=A[fn]
        for i,x in enumerate(l.split()[1:]): a[i]+=int(x)
I=ev.index; T=[sum(a[i] for a in A.values()) for i in range(len(ev))]
bm=lambda a:a[I('Bcm')]+a[I('Bim')]
print(f,'Ir %.0fM I1mr %.1fM D1 %.1fM Bm %.1fM functions %d'%(T[I('Ir')]/1e6,T[I('I1mr')]/1e6,(T[I('D1mr')]+T[I('D1mw')])/1e6,bm(T)/1e6,len(A)))
def row(k): a=A[k]; return f"{a[I('I1mr')]/1e3:7.0f}k {a[I('I1mr')]/T[I('I1mr')]*100:4.1f}%  Ir {a[I('Ir')]/1e6:7.1f}M  Bm {bm(a)/1e3:6.0f}k  {k[:120]}"
S=sorted(A,key=lambda k:-A[k][I('I1mr')])
for k in S[:N]: print(row(k))
c=0
for n,k in enumerate(S,1):
    c+=A[k][I('I1mr')]
    if n in (10,30,100,300,1000): print(f'top {n}: {c/T[I("I1mr")]*100:.0f} %')
for name,pat in (('sorts',r'sort'),('Ctx::clone',r'Ctx.*[Cc]lone|[Cc]lone.*Ctx'),('drop glue',r'drop_in_place'),('hashbrown',r'hashbrown'),('malloc/free',r'^(_?mi_|malloc|free|_int_|realloc|calloc)'),('memcpy etc',r'mem(cpy|move|set|cmp)'),('velt_sema',r'velt_sema'),('velt_vir',r'velt_vir'),('velt_hir',r'velt_hir'),('cranelift/regalloc',r'cranelift|regalloc')):
    ks=[k for k in A if re.search(pat,k)]; a=[sum(A[k][i] for k in ks) for i in range(len(ev))]; print(f"{name:20}{len(ks):6} fns  I1mr {a[I('I1mr')]/1e6:5.1f}M {a[I('I1mr')]/T[I('I1mr')]*100:4.1f}%  Ir {a[I('Ir')]/1e6:6.0f}M  Bm {bm(a)/1e6:4.1f}M")
