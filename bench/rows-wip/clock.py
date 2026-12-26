"""clock.py: one build against the clock: per 20 ms how many cores each process/thread name uses (schedstat), beside the stages in their order"""
import sys,threading; sys.argv=['x','0','0']; src=open('/home/user/b9/user.py').read(); exec(src[:src.index("try:\n    for c in CF:\n")])
import collections
def tree(pid):
    out=[pid]
    for p in out:
        try:
            for t in os.listdir(f'/proc/{p}/task'):
                out+= [int(x) for x in open(f'/proc/{p}/task/{t}/children').read().split()]
        except OSError: pass
    return out
def one(c,p,label):
    v,f=CF[c]; q=subprocess.Popen([v,'build',f(p),'-o',f'{D}/tr/clock','--timings'],cwd=os.path.dirname(f(p)),env=E(c),stdout=subprocess.DEVNULL,stderr=open(D+'/tmp/clock.err','w')); t0=time.perf_counter(); last={}; use=collections.defaultdict(lambda: collections.Counter())
    while q.poll() is None:
        now=time.perf_counter()-t0
        for pid in tree(q.pid):
            try:
                for t in os.listdir(f'/proc/{pid}/task'):
                    b=f'/proc/{pid}/task/{t}'; ns=int(open(b+'/schedstat').read().split()[0]); n=open(b+'/comm').read().strip(); k=(pid,t); d=ns-last.get(k,0); last[k]=ns; use[int(now/.02)][('main' if t==str(pid) else '')+' '+n]+=d/1e6
            except OSError: pass
        time.sleep(.004)
    w=(time.perf_counter()-t0)*1000; err=open(D+'/tmp/clock.err').read()
    print(f'\n== {c} {p} {label}: {w:.0f} ms'); acc=0; ST=[]
    for m in re.finditer(r'^velt: ([a-z ]+?(?: \(again\))?) +([\d.]+) ms +(?:\(cpu +(\d+))?',err,re.M):
        if m[1]!='total': ST.append((m[1],float(m[2]),m[3]))
    s=sum(x[1] for x in ST); print('  stages:',' '.join(f'{a} {b:.0f}'+(f'/{c}cpu' if c else '') for a,b,c in ST if b>=1),f'| sum {s:.0f}, outside {w-s:.0f}')
    for b in sorted(use):
        tot=sum(use[b].values()); print(f"  {b*20:5} ms {tot/20:4.1f} cores  "+'  '.join(f'{k.strip()} {x/20:.1f}' for k,x in use[b].most_common(6) if x>1))
try:
    for c in ('trial 3','0.6.0'):
        for lab in ('first','edit'):
            if lab=='first': shutil.rmtree(home(c),ignore_errors=True); shutil.copytree(home(c)+'-warm',home(c),symlinks=True)
            if lab=='first' and c=='trial 3':
                for x in os.listdir(D+'/u/keep/.velt'):
                    if x!='build-cache': shutil.copytree(D+'/u/keep/.velt/'+x,home(c)+'/.velt/'+x,symlinks=True,dirs_exist_ok=True)
            ed(c,'http_hello',f'{lab} {time.time()}'); one(c,'http_hello',lab); restore()
            if c=='trial 3': time.sleep(12)
finally: restore()
