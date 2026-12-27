import subprocess,os,sys,re,statistics as st,time,resource
D=__import__('os').environ['B']+'/meas'; mode,rounds,names=sys.argv[1],int(sys.argv[2]),sys.argv[3].split(',')
P={'http_hello':'examples/http_hello.velt'}
for a in sys.argv[4:]: k,v=a.split('=',1); P[k]=v
tree=lambda c:__import__('os').environ['B']+'/'+('t060' if c.startswith('060') else 'early' if c.startswith('map') else 'listing' if c.startswith('list') else 'walk')
def run(c,args):
    r0=resource.getrusage(resource.RUSAGE_CHILDREN); b=time.perf_counter()
    q=subprocess.run(['bash',D+'/e.sh',c.split(':')[0]]+args,capture_output=True,text=True,env=dict(os.environ,VELT_UNITS_SAY='1',UNITS=(c+':auto').split(':')[1]))
    w=(time.perf_counter()-b)*1e3; r=resource.getrusage(resource.RUSAGE_CHILDREN)
    return q,{'wall':w,'cpu':(r.ru_utime+r.ru_stime-r0.ru_utime-r0.ru_stime)*1e3,'faults':r.ru_minflt-r0.ru_minflt}
for p,f in P.items():
    R={c:[] for c in names}
    src={c:open(tree(c)+'/'+f).read() for c in names}
    try:
        for n in range(rounds+1):
            for c in (names if n%2 else names[::-1]):
                s=src[c]; i=s.index('console.log('); open(tree(c)+'/'+f,'w').write(s[:i]+f'console.log("edit {n} {c}"); '+s[i:])
                a=['check','-v',f] if mode=='check' else ['build',f,'-o',f'{D}/out/{c.replace(chr(58),chr(45))}-{p}','--timings']
                if '/examples/' not in '/'+f: run(c,['check',f])
                q,r=run(c,a)
                if q.returncode: print(c,p,q.returncode,q.stderr[-600:]); sys.exit(1)
                m=re.search(r"loaded from disk \((\d+) bytes, ([\d.]+) ms",q.stderr); r['unit']=float(m[2]) if m else 0
                for l in re.findall(r'^velt: ([\w ()-]+?)\s+([\d.]+) ms',q.stderr,re.M): r[l[0]]=r.get(l[0],0)+float(l[1])
                r['outside']=r['wall']-r.get('total',0)
                if n: R[c].append(r)
                open(tree(c)+'/'+f,'w').write(s)
    finally:
        for c in names: open(tree(c)+'/'+f,'w').write(src[c])
    for c in names:
        k=[x for x in dict.fromkeys(y for r in R[c] for y in r)]; med=lambda x: st.median(r.get(x,0) for r in R[c])
        print(f'{p:11}{mode:6}{c:6} n={rounds} best {min(r["wall"] for r in R[c]):.1f} | '+' '.join(f'{x} {med(x):.1f}' for x in k),flush=True)
