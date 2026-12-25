import sys,re,collections; sys.argv0=sys.argv[:]; src=open('/tmp/w82t/grp.py').read().split("if __name__")[0]; exec(src)
def log(f):
    out={}
    for l in open(f,errors='replace'):
        if re.match(r'velt-lower: pass \d+: [\d.]+ ms, ',l): out={}
        m=re.match(r'velt-lower: +([\d.]+) ms +(\d+) blocks +(\d+) stmts  (\S+)',l)
        if m: out[m[4]]=out.get(m[4],0)+int(m[3])
    return out
A,B=load(sys.argv[1]),log(sys.argv[2]); n=int(sys.argv[3])
print('old',len(A),sum(A.values()),'new',len(B),sum(B.values()))
both=set(A)&set(B); print('same name in both',len(both),sum(A[x] for x in both),'->',sum(B[x] for x in both),'; only old',len(set(A)-both),sum(A[x] for x in set(A)-both),'; only new',len(set(B)-both),sum(B[x] for x in set(B)-both))
def top(f):
    f=group(f)[1]
    return 'glue' if f=='glue' else 'std' if f.startswith('std') else 'own+packages'
for k in ('glue','std','own+packages'):
    print(k,sum(1 for x in A if top(x)==k),'->',sum(1 for x in B if top(x)==k),'fns',sum(s for x,s in A.items() if top(x)==k),'->',sum(s for x,s in B.items() if top(x)==k),'st')
for which in (1,0):
    c=collections.defaultdict(lambda:[0,0,0,0])
    for k,X in ((0,A),(2,B)):
        for f,s in X.items(): g=group(f)[which]; c[g][k]+=1; c[g][k+1]+=s
    r=sorted(c.items(),key=lambda x:-(x[1][3]-x[1][1]))
    print('== by file' if which else '== by function')
    for g,v in r[:n]: print(f'{v[3]-v[1]:+7} st {v[2]-v[0]:+5} fn  {v[0]:4}->{v[2]:4} fn {v[1]:6}->{v[3]:6} st  {g[:100]}')
