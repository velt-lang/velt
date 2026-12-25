import json,sys
n=0
for l in open(sys.argv[1]):
    d=json.loads(l)
    if d['kind'] not in('diff','stop','ICE','reject'): continue
    if d['kind'] in ('reject','ICE'): print(d['seed'],d['kind'],' | '.join(dict.fromkeys(x.split('rror: ')[-1][:150] for x in d['e'].split('\n') if 'error' in x or 'ICE' in x))[:400]); continue
    w=str(d.get('want')).split(' '); g=str(d.get('got')).split(' ')
    k=next((i for i,(a,b) in enumerate(zip(w,g)) if a!=b),0); n+=1
    if n<=int(sys.argv[2]): print(d['seed'],d['id'],d['kind'],d.get('e','')[:200],'item',k,w[k:k+2],g[k:k+2]); print('\n'.join(d['src'].split('\n')[3:])[:1100])
print(n)
