"""rate.py <workers> <conns> <rate,..> <rounds> sides.."""
import sys,subprocess,random,statistics as st
sys.path.insert(0,'/root/r'); a=sys.argv; sys.argv=['rows.py']; import rows as r
w,c,n=int(a[1]),int(a[2]),int(a[4])
for R in a[3].split(','):
    D={}
    for i in range(n):
        for s in random.sample(a[5:],len(a)-5):
            q,p=r.start(s,'bench',w); b=r.stat(q.pid); o=subprocess.run(['taskset','-c','3',r.R+'/load/wsrate',str(p),str(c),'1.5',R],capture_output=True,text=True).stdout.split(); e=r.stat(q.pid); r.stop(q)
            D.setdefault(s,[]).append((float(o[1]),(e[0]-b[0])/1e3/int(o[0]),int(o[2]),int(o[3])))
    for s in a[5:]: print('asked',R,s,'got %.0f/s CPU us %.2f p50 %d p99 %d'%tuple(st.median(x[k] for x in D[s]) for k in range(4)))
