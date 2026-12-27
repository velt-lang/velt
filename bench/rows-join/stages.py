"""stages.py <rounds> <build|check> <program>: the stages and the check's passes (medians, ms) of each side in turn after
an edited line, with VELT_SEMA_TIMINGS=1 and --timings / -v. Needs the homes bench.py made and warmed."""
import sys; NN=int(sys.argv[1]); K=sys.argv[2]; p=sys.argv[3]; sys.argv=['x','0','x',p]; exec(open('/home/user/b9/bench.py').read().replace("if __name__=='__main__': main()",''))
for c in SIDES: SRC[c,p]=open(f'{tree(c)}/{P[p][0]}').read()
XENV['VELT_SEMA_TIMINGS']='1'; A={c:[] for c in SIDES}; L=list(SIDES); stamp=str(int(time.time()))[-6:]; last={}
try:
    for n in range(-2,NN):
        for c in L[n%len(L):]+L[:n%len(L)]:
            with turn(c):
                edit(c,p,f'stage {n} {stamp}'); r,o=run(c,p,K,('-o',f'{D}/tr/{c}-{p}','--timings') if K=='build' else ('-v',)); settle(); last[c]=o
            d={'= wall':r['wall'],'= cpu':r['cpu'],'rounds':float(len(re.findall('round .* starts',o)) or len(set(re.findall(r'velt-sema:   (round: \S+)',o)))),**{'stage '+k:v for k,v in r['stages'].items()}}
            t=o.split('velt-sema: totals')
            for m in re.finditer(r'^velt-sema:   (.+?)\s+([\d.]+) ms  x(\d+)',t[-1] if len(t)>1 else '',re.M): d['  pass '+m[1]]=float(m[2])
            if n>=0: A[c].append(d)
finally:
    for (c,q),s in SRC.items(): open(f'{tree(c)}/{P[q][0]}','w').write(s)
for c in L: open(f'{D}/last-{K}-{p}-{c}.txt','w').write(last[c])
ks=[]
for c in L[::-1]:
    for d in A[c]: ks+=[k for k in d if k not in ks]
m=lambda c,k: st.median(d.get(k,0) for d in A[c]); print(f'{p} {K}, medians of {NN} (ms)'); print(f"{'':44}"+''.join(f'{c:>10}' for c in L))
for k in [k for k in ks if not k.startswith('  ')]+sorted((k for k in ks if k.startswith('  ')),key=lambda k:-max(m(c,k) for c in L)):
    if max(m(c,k) for c in L)>=1: print(f'{k:44}'+''.join(f'{m(c,k):10.1f}' for c in L))
json.dump({c:{**{k:m(c,k) for k in ks},'said':[l for l in last[c].splitlines() if 'it looked at' in l]} for c in L},open(f'{D}/stages-{K}-{p}-{L[-1]}.json','w'))
print('STAGESEND')
