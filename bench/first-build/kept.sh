# kept.sh <side> <text> <program>: which functions of the server no made-up program has with the same key, and which part differs
. /home/user/b9/env.sh; N=$1; TX=$2; P=$3; V=$D/pk/$N/bin; export VELT_CACHE_WARM=off
B=$(basename $TX .velt); K=$D/kept/$N-$B; mkdir -p $K/m $K/s-$P; export HOME=$D/tmp/tx-$N-$B
cd $D/T/h1/examples
if [ -z "$(ls $K/m)" ]; then export HOME=$D/tmp/kx-$N-$B; cp -a $D/h-$N-w $HOME; [ $TX = - ] || export ZZTEXT=$TX; VELT_KEPT_COMPARE=$K/m $V/velt cache warm-packages >/dev/null 2>&1; unset ZZTEXT; fi
export HOME=$D/tmp/ky-$$; cp -a $D/tmp/kx-$N-$B $HOME
VELT_BUILD_STAMP=off VELT_KEPT_COMPARE=$K/s-$P $V/velt build $P.velt -o $D/tr/k-$P >/dev/null 2>&1
python3 - $K $P <<'E2'
import sys,os,collections
K,P=sys.argv[1:]
def rows(d):
    out=[]
    for f in sorted(os.listdir(d)): out.append((f,{l.split(' ')[0]:l.split() for l in open(f'{d}/{f}')}))
    return out
M=rows(K+'/m'); S=rows(f'{K}/s-{P}')
print('made-up builds',[(f[:24],len(r)) for f,r in M],'server',[(f[:24],len(r)) for f,r in S])
s=S[-1][1]; n=len(next(iter(s.values())))
absent=[];diff=collections.Counter();ex=collections.defaultdict(list)
for k,r in s.items():
    have=[m[k] for _,m in M if k in m]
    if not have: absent.append(k); continue
    if any(h==r for h in have): continue
    best=min(have,key=lambda h:sum(a!=b for a,b in zip(h,r))); d=tuple(i for i in range(1,min(len(r),len(best))) if r[i]!=best[i]); diff[d]+=1; ex[d].append(k)
print('server',len(s),'absent',len(absent),'other',sum(diff.values()))
for d,c in diff.most_common(8): print(c,d,[x[:70] for x in ex[d][:3]])
c=collections.Counter(a.split('_')[1][:8] if a.startswith('_') else a[:8] for a in absent); print(c.most_common(12)); print([a[:80] for a in absent[::max(1,len(absent)//25)]])
E2
