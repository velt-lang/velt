# st0sum.py <name>: per rule, how often nothing of another function changed by it
import re,sys,collections
t=open(f'/home/user/b9/st0/sums-{sys.argv[1]}.txt').read().split('EDIT ')[1:]
R=collections.OrderedDict(); n=0; ref=collections.Counter(); K=collections.defaultdict(collections.Counter); ex={}
for e in t:
    head,*ls=e.strip().split('\n')
    if not head.endswith(' ok'): ref[re.sub(r'`[^`]*`','`x`',head.split(' ',1)[1].split('refused',1)[-1])[:70]]+=1; continue
    n+=1; kind=re.sub(r'^\d+ (.*) \S+ ok$',r'\1',head)
    prev=None
    for l in ls:
        m=re.match(r'(.*?)\|(own \w+)\|(info \d+ \[.*?\])\|(defs \d+ \[.*?\])\|(defs\+ -?\d+)\|(fields.*)$',l)
        if not m: print('??',l[:200]); continue
        p=m.groups(); r=R.setdefault(p[0],collections.Counter())
        own=p[1]=='own same'; i=int(p[2].split()[1]); d=int(p[3].split()[1]); f=set(filter(None,p[5][7:].split(',')))
        r['n']+=1; r['own']+=own; r['info']+=i==0; r['defs']+=d==0; r['both']+=i==0 and d==0; r['fields']+=not f
        r['all']+=own and i==0 and d==0
        new=(i,d,own)!=(prev[:3] if prev else (0,0,True)); r['adds']+=new
        if new: K[p[0]][kind]+=1; ex.setdefault(p[0],[]).append((head[:60],p[1],p[2][:90],p[3][:90]))
        for x in f-(prev[3] if prev else set()): r['F '+x]+=1
        prev=(i,d,own,f)
print('edits that reload warm:',n,' not:',sum(ref.values()))
for a,c in ref.most_common(12): print('   ',c,a)
print(f"{'after rule':24} others same  own record same  both  rule itself changes one")
for a,r in R.items(): print(f"{a:24} {r['both']/n:10.1%} {r['own']/n:14.1%} {r['all']/n:8.1%} {r['adds']:5}   ", ', '.join(f'{k[2:]} {v}' for k,v in r.most_common() if k.startswith('F '))[:230])
if len(sys.argv)>2:
    for a in ex: print(a,dict(K[a])); [print('     ',x) for x in ex[a][:int(sys.argv[2])]]
