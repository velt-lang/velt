import subprocess,glob,os,re,concurrent.futures as F
D='@WORK@'; Z=glob.glob(D+'/zighome/cache/zig/*/*/zig')[0]; R='@TREES@/rf/bench/'
P={os.path.basename(f)[:-5]:(f,[]) for f in glob.glob(R+'regex/*.velt')+glob.glob(D+'/sp/m/*.velt')}; P['regex-redux']=(R+'benchmarks-game/regex-redux/main.velt',[]); c=P.pop('calls')[0]
for m,n in (('exec',5000),('match',5000),('search',5000),('matchG',500),('matchAll',500)): P['calls-'+m]=(c,[m,'180','issue','two',str(n)])
P.pop('literal'); P={k:v for k,v in P.items() if not os.environ.get('ONLY') or any(x in k for x in os.environ['ONLY'].split(','))}; S=['r824','rf3']; os.makedirs(D+'/i3',exist_ok=True)
def b(x):
    n,s=x; f=P[n][0]; o=f'{D}/i3/{os.path.basename(f)[:-5]}-{s}' if 'redux' not in n else f'{D}/i3/redux-{s}'
    if not os.path.exists(o): 
        h=f'{D}/i3/h-{s}'; os.makedirs(h,exist_ok=True); q=subprocess.run([f'{D}/pk/{s}/bin/veltc','build','--release',f,'-o',o],capture_output=True,text=True,env=dict(PATH=os.environ['PATH'],HOME=h,VELT_ZIG=Z)); assert q.returncode==0,(n,s,q.stderr[-400:])
    return o
for s in S:
    for n in P: b((n,s))
def r(x):
    n,s=x; q=subprocess.run(['valgrind','--tool=cachegrind','--cache-sim=no','--cachegrind-out-file=/dev/null',b(x),*P[n][1]],stdin=open(D+'/sp/f1') if n=='regex-redux' else subprocess.DEVNULL,capture_output=True,env=dict(PATH='/usr/bin',VELT_THREADS='1')); return x,(int(re.search(rb'I +refs:\s+([\d,]+)',q.stderr)[1].replace(b',',b''))/1e6,q.stdout)
with F.ThreadPoolExecutor(3) as x: A=dict(x.map(r,[(n,s) for n in P for s in S]))
for n in sorted(P): a,c=A[n,'r824'],A[n,'rf3']; print(f"{n:15}{a[0]:9.1f} -> {c[0]:9.1f} M {(c[0]/a[0]-1)*100:+6.2f}%",'' if a[1]==c[1] else 'OUTPUT DIFFERS')
