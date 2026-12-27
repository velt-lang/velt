import re,sys
def load(f):
    F={};cur=None;sym={}
    for l in open(f,errors='replace'):
        if l.startswith('fn#'):
            m=re.match(r'fn#(\d+)[^(]*?(\S+)\(',l); cur=m[2]; sym[m[1]]=cur; F[cur]=[l]
        elif cur is not None:
            F[cur].append(l)
            if l.startswith('}'): cur=None
    names=sym
    def norm(t):
        t=re.sub(r'fn#(\d+)',lambda m:'fn:'+names.get(m[1],'?'),t); return re.sub(r'(agg|static|sig|ty|str|slot|tbl|vt|ext)#?\d+',r'\1#',t)
    return {k:(norm(''.join(v)),len(v)) for k,v in F.items()}
A,B=load(sys.argv[1]),load(sys.argv[2]); tot=sum(n for _,n in A.values())
no={k:v for k,v in A.items() if k not in B}; di={k:v for k,v in A.items() if k in B and B[k][0]!=v[0]}
print('functions',len(A),'lines',tot,'| not in the other:',len(no),sum(v[1] for v in no.values()),'lines | other code:',len(di),sum(v[1] for v in di.values()),'lines')
for w,d in (('MISSING',no),('OTHER',di)):
    print(w); [print('  ',n,k[:170]) for k,(t,n) in sorted(d.items(),key=lambda x:-x[1][1])[:14]]
import difflib
for k,(t,n) in sorted(di.items(),key=lambda x:-x[1][1])[:int(sys.argv[3]) if len(sys.argv)>3 else 2]:
    print('DIFF',k[:120]); d=[l[:200] for l in difflib.unified_diff(B[k][0].split('\n'),t.split('\n'),lineterm='',n=0) if l[:1] in '+-' and l[:3] not in('+++','---')]; print('\n'.join(d[:14]))
