"""cat.py <callgrind out file>: self cost by kind, from the file itself (fn= lines, calls= lines' costs skipped)."""
import re,sys,collections
def load(p):
    names={}; self_=collections.defaultdict(lambda:[0]*9); fn=None; skip=False; trig=''
    for l in open(p,errors='replace'):
        c=l[0]
        if l.startswith('fn='):
            m=re.match(r'fn=\((\d+)\)(?: (.*))?',l)
            if m.group(2): names[m.group(1)]=m.group(2).strip()
            fn=m.group(1)
        elif l.startswith(('cfn=','cfi=','cob=','ob=','fl=','fi=','fe=')):
            m=re.match(r'cfn=\((\d+)\) (.*)',l)
            if m: names[m.group(1)]=m.group(2).strip()
        elif l.startswith('calls='): skip=True
        elif l.startswith('desc: Trigger'): trig=l.strip()
        elif c in '0123456789+-*' and fn:
            if skip: skip=False; continue
            s=self_[fn]
            for i,v in enumerate(l.split()[1:10]): s[i]+=int(v)
    return {names.get(k,k):v for k,v in self_.items()},trig
K=[('malloc and free',r'mi_|malloc|free$|_free|realloc|calloc|__rust_alloc|__rdl|RawVec|finish_grow|alloc::alloc'),('memcpy, memset, memcmp',r'memcpy|memmove|memset|memcmp|bcmp'),('hash tables',r'hashbrown|HashMap|HashSet|hash_one|BuildHasher|Hasher|make_hash|FxHash|indexmap'),('clones',r'Clone|to_vec|::clone'),('drops',r'drop_in_place|::drop\b|Drop'),('sort, btree',r'sort|btree|BTree'),('text, format',r'core::fmt|alloc::fmt|core::str|from_utf8|String')]
def kind(n):
    for k,r in K:
        if re.search(r,n): return k
    return 'the checker itself and the rest'
import glob
for prog in sys.argv[1:]:
    tot=collections.defaultdict(lambda:collections.defaultdict(lambda:[0]*9)); top=collections.defaultdict(lambda:[0]*9)
    for f in sorted(glob.glob(prog+'.out*'),key=lambda x:int(x.rsplit('.',1)[1]) if x[-1].isdigit() else 999):
        d,t=load(f); a=sum(v[0] for v in d.values()); print(prog,f,t[:130],round(a/1e6),'M')
        for n,v in d.items():
            for i in range(9): tot[f][kind(n)][i]+=v[i]; top[n][i]+=v[i]
    for f in list(tot)+['ALL']:
        T=tot[f] if f!='ALL' else None
        if T is None:
            T=collections.defaultdict(lambda:[0]*9)
            for x in tot.values():
                for k,v in x.items():
                    for i in range(9): T[k][i]+=v[i]
        a=[sum(v[i] for v in T.values()) for i in range(9)]
        if not a[0]: continue
        print(f'--- {f}: {a[0]/1e6:.0f} M instructions, L1 data misses {(a[4]+a[5])/1e6:.1f} M, last level {(a[7]+a[8])/1e6:.2f} M')
        for k,v in sorted(T.items(),key=lambda x:-x[1][0]): print(f'   {k:32} {v[0]/a[0]*100:5.1f} %  | L1 data misses {(v[4]+v[5])/max(1,a[4]+a[5])*100:5.1f} % | LL {(v[7]+v[8])/max(1,a[7]+a[8])*100:5.1f} %')
    a=sum(v[0] for v in top.values())
    for n,v in sorted(top.items(),key=lambda x:-x[1][0])[:22]: print(f'   {v[0]/a*100:5.2f} % {n[:120]}')
