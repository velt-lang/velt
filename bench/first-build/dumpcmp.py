import re,sys
from collections import defaultdict
def load(p):
    rows=[];names={}
    for l in open(p,errors='replace'):
        l=l.rstrip('\n'); i,rest=l.split(' ',1)
        for k in (' INFO ',' DEF '):
            if k in ' '+rest:
                n,b=(' '+rest).split(k,1); n=n.strip(); i=int(i)
                if k==' INFO ' and not n:
                    m=re.search(r'name: "([^"]+)"',b); n=(b.split('(',1)[0]+':'+m.group(1)) if m else '?'
                if k==' INFO ': names[i]=n
                rows.append((i,k.strip(),b)); break
    import json
    d={};seen=defaultdict(int)
    for i,k,b in rows:
        n=names[i]; seen[(n,k)]+=1
        b=re.sub(r'DefId\((\d+)\)',lambda m:'<'+names.get(int(m.group(1)),'?')+'>',b)
        b=re.sub(r'impl_index: \d+','',b); b=re.sub(r'TyId\(\d+\)','T',b); b=re.sub(r'body_index: \d+','',b)
        b=re.sub(r'body: (Block \{.*|LeftOut\("[^"]*"\)), overloads:','body: _, overloads:',b) if k=='INFO' else re.sub(r'id: NodeId\(\d+\)','',b)
        d[(n,k,seen[(n,k)])]=b
    return d
a,b=load(sys.argv[1]),load(sys.argv[2])
print('only whole',[k for k in a if k not in b and k[1]=='INFO'][:20]);print('only over',[k for k in b if k not in a and k[1]=='INFO'][:20])
bad=[]
for k in a:
    if k in b and a[k]!=b[k]:
        t=lambda s: sorted(re.split(r'[,{}\[\]() ]+',s))
        if t(a[k])!=t(b[k]): bad.append(k)
print('differ',len(bad))
pk=[k for k in bad if k[0].startswith('http-server') or k[0].split(':',1)[-1].startswith('http-server')]
print('of packages',len(pk))
for k in (pk+[k for k in bad if k not in pk])[:int(sys.argv[3])]:
    X,Y=a[k],b[k]; j=next((j for j,(c,d) in enumerate(zip(X,Y)) if c!=d),min(len(X),len(Y)))
    print(k[1],k[0][-60:],'| W',X[max(0,j-50):j+45],'| O',Y[max(0,j-10):j+45])
