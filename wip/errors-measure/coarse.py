# coarse.py <args A> <args B>: growth by kind of function, copies folded by content too
import sys,re,collections,runpy
sys.argv,av=['fam.py'],sys.argv; F=runpy.run_path(__file__.replace('coarse','fam'))
def k(n):
    m=re.match(r'_G([a-z]+)',n)
    if m: return 'glue '+m[1]
    p=re.findall(r'P\d+([a-z_0-9A-Z]+?)(?=[PN]\d)',n)
    return ('std ' if 'P3std' in n else 'program ' if n.startswith('_V') else 'other ')+('/'.join(p[1:4]) if 'P3std' in n else '/'.join(p[-1:]) or n[:14])
R=[]
for f in av[1:]:
    c=collections.defaultdict(lambda:[0,0]); L=F['side'](f)
    for n,s,h in L: x=c[k(n)]; x[0]+=1; x[1]+=s
    R.append(c); print(f.split('/')[-1],len(L),sum(s for _,s,_ in L),'copies',sum(s for _,s,_ in L)-sum({h:s for _,s,h in L}.values()))
a,b=R; K=sorted(set(a)|set(b),key=lambda q:b[q][1]-a[q][1])
for q in K[::-1][:16]+K[:8]: print('%+8d  n %d -> %d  bytes %d -> %d  %s'%(b[q][1]-a[q][1],a[q][0],b[q][0],a[q][1],b[q][1],q))
