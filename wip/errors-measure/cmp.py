import os,sys
def r(ps):
    d={}
    for p in ps.split(','):
        for l in open(f'{os.environ["W"]}/same/{p}/result'):
            f,c,n,v,e=l.rsplit(' ',4); d[f]=(c,int(n),v,e)
    return d
a,b=r(sys.argv[1]),r(sys.argv[2]); L=sorted(set(a)&set(b)); K={}
for f in L:
    x,y=a[f],b[f]
    k='DIFF exit' if x[0]!=y[0] else 'DIFF code' if x[2]!=y[2] else 'DIFF text' if x[3]!=y[3] else 'same code' if x[0]=='0' and x[1]>0 else 'same, exit 0 but no code' if x[0]=='0' else 'same refusal (no code)'
    K.setdefault(k,[]).append((f,x,y))
print('compared',len(L),'only one side',len(set(a)^set(b)))
for k,v in sorted(K.items()): print(len(v),k)
for k in K:
    if k.startswith('DIFF') and len(sys.argv)>3:
        for f,x,y in K[k]: print(k,f,'exit',x[0],y[0],'bytes',x[1],y[1])
