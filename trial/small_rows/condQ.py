"""condQ.py N [names]: instructions of a debug build after an edit and of a check, SIDES in turn; the large programs too"""
import os,sys,re; N=int(sys.argv[1]); only=sys.argv[2:]; sys.argv=['x','none']
exec(open('/home/user/rows/condA.py').read().split("if __name__")[0])
E='/home/user/rows/pk/examples'
big={'http_hello':E+'/http_hello.velt','app100000':'/home/user/rows/fk/app100000/main.velt'}
def ic(s,cmd,p,k,count=True):
    d=W+'/cg'; shutil.rmtree(d,ignore_errors=True); os.makedirs(d); src=big.get(p)
    if src: f=src; o=W+'/q.out'; t=open(src).read(); open(f,'w').write(t+f'const edited_{k} = {k};\n')
    else: f,o=edit(s,p,f'q {k:06d}')
    try:
        a=['valgrind','--tool=cachegrind','--cache-sim=no','--trace-children=yes',f'--cachegrind-out-file={d}/%p',S[s]+'/bin/velt',cmd,f]+(['-o',o] if cmd=='build' else [])
        if not count: a=a[5:]
        q=subprocess.run(a,cwd=os.path.dirname(f),env=env(s),capture_output=True,text=True); assert q.returncode==0,q.stderr[-500:]; idle()
    finally:
        if src: open(f,'w').write(t)
    if not count: return 0
    return sum(int(re.search(r'^summary: (\d+)',open(x).read(),re.M)[1]) for x in glob.glob(d+'/*'))/1e6
for cmd in ('build','check'):
    for p in only or ['hello','plain200','order','wordfreq','readFile','http_hello','app100000']:
        R={s:[] for s in S}
        for k in range(-2,1 if p=='app100000' else N):
            for s in S:
                v=ic(s,cmd,p,k+10,k>=0)
                if k>=0: R[s].append(v)
        m={s:min(v) for s,v in R.items()}; a=list(m.values()); print(f'{cmd} {p:11}',' | '.join(f'{s} {v:9.2f} (to {max(R[s]):.2f})' for s,v in m.items()),' '.join(f'{(x/a[0]-1)*100:+.2f} %' for x in a[1:]),flush=True)
