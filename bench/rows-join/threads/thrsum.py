import json,collections,re,sys
d=json.load(open('/home/user/b9/out/put-%s.json'%sys.argv[1])); C=collections.Counter(); M=collections.defaultdict(lambda:[0,set(),''])
for f,r in d.items():
    same=r['rc'][0]==r['rc'][1] and 'msg' not in r and (r.get('vir','same')=='same')
    C['same' if same else 'DIFFERENT']+=1
    if not same: print('DIFF',f[-52:],r['rc'],'late std' if r.get('mods') else '',str(r.get('msg'))[-200:].replace('\n',' / '),str(r.get('vir'))[:170])
    for n in r['notes']:
        for k in ('MISSED','NOT JOINED','lent whole','two of one kind','got shorter','another value','not joined','LOST'):
            if k in n and '(memo)' not in n:
                a=n.split(': ')[1] if not n.startswith('put: not joined') else n[5:60]
                M[k,re.sub(r': \d+.*','',a)][1].add(f); M[k,re.sub(r': \d+.*','',a)][2]=n[:int(sys.argv[2]) if len(sys.argv)>2 else 150]
print(C)
for (k,a),(n,s,e) in sorted(M.items()): print(len(s),k,'|',a,'|',e)
