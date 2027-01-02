# every ts block of a READ issue becomes a program: progs/<n>/b<k>.velt
import json,re,os
c={n:k for n,k,_ in json.load(open('cls.json'))}
os.makedirs('progs',exist_ok=True);N=0;I=0
for i in json.load(open('all.json')):
  n=i['number']
  if c[n]!='READ':continue
  bs=re.findall(r'^( *)```(ts|velt|typescript|tsx)[^\n]*\n(.*?)^ *```',(i['body'] or '').replace('\r',''),re.S|re.M)
  if not bs: continue
  I+=1
  for k,(ind,l,b) in enumerate(bs,1):
    b='\n'.join(x[len(ind):] if x.startswith(ind) else x for x in b.split('\n'))
    os.makedirs(f'progs/{n}',exist_ok=True)
    open(f'progs/{n}/b{k}.velt'+('x' if l=='tsx' else ''),'w').write(b);N+=1
print(N,'blocks in',I,'issues')
