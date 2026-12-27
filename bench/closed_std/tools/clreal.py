import re,sys,glob,collections
t=''.join(open(f,errors='replace').read() for f in glob.glob('@WORK@/t1/cl/*')); M=collections.Counter(); K=collections.Counter(); F=[]
for m in re.finditer(r'^define .*?^}',t,re.M|re.S):
    f=re.search(r'@"?([^"(]+)"?\(',m[0])[1]; l=m[0].count('\n'); k=re.sub(r'N\d+.*','',f.replace('_V3std','')); k=re.sub(r'P\d+','/',k).strip('/'); M[k]+=l; K[k]+=1; F.append((l,f))
print(sys.argv[1],len(F),'functions',sum(M.values()),'lines'); print('  ',' '.join(f'{k}:{K[k]}f/{v}' for k,v in M.most_common(22))); print('  ',' '.join(f'{f[-40:]}={l}' for l,f in sorted(F,reverse=True)[:12]))
