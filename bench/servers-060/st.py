import sys,subprocess,time
sys.argv,a=['rows.py'],sys.argv; sys.path.insert(0,'/root/r'); import rows as r
s,row,w,c=a[1],a[2],int(a[3]),int(a[4]); q,p=r.start(s,r.ROWS[row][0],w)
L=subprocess.Popen([sys.executable,'/root/r/rows.py','load',row,str(p),str(c)],stdout=subprocess.DEVNULL); time.sleep(.8)
X=subprocess.run(['timeout','-s','INT','1.5','strace','-f','-c','-p',str(q.pid)],capture_output=True,text=True).stderr; L.wait(); r.stop(q)
print(s,row); print('\n'.join(l for l in X.split('\n') if any(k in l for k in('epoll','futex','sendto','recvfrom','write','read','clock','sched','total'))))
