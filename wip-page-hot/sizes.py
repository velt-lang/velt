# sizes.py <a> <b>: text by kind of function and the largest changes by name (hashes folded)
import subprocess,sys,re,collections
def load(b):
    d=collections.Counter(); n=collections.Counter()
    for l in subprocess.run(['nm','-S','--defined-only',b],capture_output=True,text=True).stdout.splitlines():
        p=l.split()
        if len(p)==4 and p[2] in 'tTwW':
            k=re.sub(r'_7e[0-9a-f]{12,}','~',re.sub(r'_L[0-9a-f]{6,8}_','_L_',p[3])); d[k]+=int(p[1],16); n[k]+=1
    return d,n
def kind(k):
    m=re.match(r'_G([a-z_]+?)_',k)
    if m: return 'glue '+m.group(1)
    if k.startswith('_V3std'): return 'std'
    if k.startswith('_V'): return 'program '+('poll' if k.endswith('$poll') else 'fn')
    return 'other'
(A,na),(B,nb)=load(sys.argv[1]),load(sys.argv[2])
print(f'all {sum(A.values()):,} ({sum(na.values())}) -> {sum(B.values()):,} ({sum(nb.values())})')
ka=collections.Counter(); kb=collections.Counter(); ca=collections.Counter(); cb=collections.Counter()
for k in A: ka[kind(k)]+=A[k]; ca[kind(k)]+=na[k]
for k in B: kb[kind(k)]+=B[k]; cb[kind(k)]+=nb[k]
for k in sorted(set(ka)|set(kb),key=lambda k:-abs(kb[k]-ka[k]))[:16]: print(f'{kb[k]-ka[k]:+12,}  {ka[k]:>11,} ({ca[k]}) -> {kb[k]:>11,} ({cb[k]})  {k}')
print('largest changes')
for k in sorted(set(A)|set(B),key=lambda k:-abs(B[k]-A[k]))[:25]: print(f'{B[k]-A[k]:+10,} {A[k]:>9,} -> {B[k]:>9,}  {k[:150]}')
