"""ws2.py <workers> <conns> <gens> <rounds> sides..: WebSocket echo with several generator processes on the cores after the workers'"""
import sys,subprocess,random,statistics as st,re,os
sys.path.insert(0,'/root/r'); a=sys.argv; sys.argv=['rows.py']; import rows as r
w,c,g,n=map(int,a[1:5]); sides=a[5:]; D={}
def sw(pid):
    v=0
    for t in os.listdir(f'/proc/{pid}/task'): v+=int(re.search(r'^voluntary\S*\s+(\d+)',open(f'/proc/{pid}/task/{t}/status').read(),re.M)[1])
    return v
for i in range(n):
    for s in random.sample(sides,len(sides)):
        q,p=r.start(s,'bench',w); b=r.stat(q.pid); v=sw(q.pid)
        G=[subprocess.Popen(['taskset','-c',str(w+k),r.R+'/load/wsload',str(p),str(c//g),'2'],stdout=subprocess.PIPE,text=True) for k in range(g)]
        o=[x.communicate()[0].split() for x in G]; e=r.stat(q.pid); m=sum(int(x[0]) for x in o)
        D.setdefault(s,[]).append((sum(float(x[1]) for x in o),(e[0]-b[0])/1e3/m,(e[0]-b[0])/2e9,max(int(x[3]) for x in o),(sw(q.pid)-v)/m)); r.stop(q)
for s in sides: print(s,'workers',w,'conns',c,'msg/s %.0f, CPU us %.2f, cores busy %.2f, p99 %d us, switches/msg %.3f'%tuple(st.median(x[k] for x in D[s]) for k in range(5)))
