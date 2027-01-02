"""cap.py <workers> <conns> <gens> <rounds> <rows> sides..: wrk in several processes"""
import sys,subprocess,random,statistics as st,re
sys.path.insert(0,'/root/r'); a=sys.argv; sys.argv=['rows.py']; import rows as r
w,c,g,n=map(int,a[1:5])
for row in a[5].split(','):
    D={}; prog,path=r.ROWS[row]
    for i in range(n):
        for s in random.sample(a[6:],len(a)-6):
            q,p=r.start(s,prog,w); b=r.stat(q.pid)
            cmd=['wrk','-t1',f'-c{c//g}','-d2s']+(['-s',r.R+'/load/order.lua'] if row=='post' else [])+(['-H','Connection: close'] if row in('new','tls-new') else [])+[f"{'https' if prog=='tls' else 'http'}://127.0.0.1:{p}{path}"]
            G=[subprocess.Popen(['taskset','-c',str(w+k)]+cmd,stdout=subprocess.PIPE,text=True) for k in range(g)]; m=sum(int(re.search(r'(\d+) requests in',x.communicate()[0])[1]) for x in G); e=r.stat(q.pid); r.stop(q)
            D.setdefault(s,[]).append((m/2,(e[0]-b[0])/1e3/m,(e[0]-b[0])/2e9))
    for s in a[6:]: print(row,s,'%d workers, %d load programs: %.0f/s, CPU us %.2f, cores busy %.2f'%((w,g)+tuple(st.median(x[k] for x in D[s]) for k in range(3))))
