import json,re,numpy as np
D='/home/user/b9'; P=[('hello','fin-always'),('wordfreq','fin-always'),('readfile','fin-always'),('regex','fin-always'),('http_hello','fin+p'),('todo-api','fin+p')]; X=[];R=[]
for p,c in P:
    d=json.load(open(f'{D}/stages-build-{p}-{c}.json'))[c]; m=re.search(r'looked at (\d+) functions of std and left (\d+)',d['said'][-1]); X.append((int(m[1]),int(m[2]))); R.append(d); print(p,'looked at',m[1],'left',m[2])
ks=[]; [ks.append(k) for d in R for k in d if k!='said' and k not in ks]
M=np.array([[1,l,u] for l,u in X],float)
print(f"{'':42}"+''.join(f'{p[0][:9]:>10}' for p in P)+'     fixed  us/looked  us/unit fn  R2')
for k in sorted(ks,key=lambda k:-max(d.get(k,0) for d in R)):
    y=np.array([d.get(k,0) for d in R]); 
    if y.max()<2 or k in('rounds',): continue
    a,*_=np.linalg.lstsq(M[:4+2],y,rcond=None); r=1-((y-M@a)**2).sum()/max(((y-y.mean())**2).sum(),1e-9)
    print(f'{k:42}'+''.join(f'{v:10.1f}' for v in y)+f'{a[0]:10.1f}{a[1]*1000:11.0f}{a[2]*1000:12.1f}{r:7.2f}')
