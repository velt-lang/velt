"""prof.py <side> <row> <workers> <conns>: perf of a server under load, context switches and futex calls"""
import sys,subprocess,threading,time,re
sys.argv,a=['rows.py'],sys.argv; sys.path.insert(0,'/root/r'); import rows as r
s,row,w,c=a[1],a[2],int(a[3]),int(a[4]); q,p=r.start(s,r.ROWS[row][0],w)
def sw():
    import os; v=n=0
    for t in os.listdir(f'/proc/{q.pid}/task'):
        x=open(f'/proc/{q.pid}/task/{t}/status').read(); v+=int(re.search(r'^voluntary\S*\s+(\d+)',x,re.M)[1]); n+=int(re.search(r'nonvoluntary\S*\s+(\d+)',x)[1])
    return v,n
r.load(row,p,c,1); b=sw(); s0=r.stat(q.pid); x=r.load(row,p,c,3); e=sw(); s1=r.stat(q.pid)
print(s,row,w,'rps %.0f cpu %.1f us, sys %.0f %%, switches a request %.3f own, %.3f forced'%(x['rps'],(s1[0]-s0[0])/1e3/x['n'],100*(s1[2]-s0[2])/max(1,sum(s1[1:])-sum(s0[1:])),(e[0]-b[0])/x['n'],(e[1]-b[1])/x['n']))
d=f'/root/r/perf-{s}-{row}-{w}.data'
P=subprocess.Popen(['/root/r/perf','record','-e','cpu-clock','-F','997','-g','-o',d,'-p',str(q.pid),'--','sleep','2'],stderr=subprocess.PIPE,stdout=subprocess.DEVNULL); r.load(row,p,c,3); P.wait()
S=subprocess.Popen(['strace','-f','-c','-o',d+'.st','-p',str(q.pid)],stderr=subprocess.DEVNULL) if a[5:] else None
if S: time.sleep(.3); y=r.load(row,p,c,2); S.send_signal(2); S.wait(); print('requests under strace',y['n']); print(open(d+'.st').read()[:1200])
r.stop(q)
print(subprocess.run(['/root/r/perf','report','-i',d,'--no-children','--stdio','-g','none','--percent-limit','1.2'],capture_output=True,text=True).stdout[:3800])
