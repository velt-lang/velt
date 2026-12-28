# thr.py <kit> <rounds> <program> <variant>...   a variant: name[:KEY=V,KEY=V]; whole `velt check` by the clock, alternating
import os,sys,time,subprocess,statistics,re
D='/home/user/b9'; kit,rounds,prog=sys.argv[1],int(sys.argv[2]),sys.argv[3]
P={'service99':(D+'/scale/app100000','main.velt'),'service20':(D+'/scale/app20000','main.velt'),'hello':(D+'/T/j2/small','hello.velt'),'http':(D+'/T/j2/examples','http_hello.velt')}
d,f=P[prog]
if prog.startswith('service'): d=subprocess.check_output(['find',d,'-name','main.velt'],text=True).split()[0].rsplit('/',1)[0]
base={'HOME':D+'/coldh/vir-tl0','PATH':os.environ['PATH'],'TMPDIR':D+'/tmp','VELT_BUILD_STAMP':'off','VELT_CACHE_WARM':'off'}
vs=[]
for v in sys.argv[4:]:
    n,_,e=v.partition(':'); e=dict(x.split('=') for x in e.split(',') if x); k=e.pop('KIT',kit); vs.append((n,k,e))
T={v[0]:[] for v in vs}; M={v[0]:[] for v in vs}; L={v[0]:[] for v in vs}
print('load',os.getloadavg(),'cores',os.cpu_count(),flush=True)
for r in range(rounds+1):
    for n,k,e in (vs if r%2 else vs[::-1]):
        o=open(D+'/tmp/thr.err','w+'); a=time.perf_counter()
        p=subprocess.Popen([D+'/pk/'+k+'/bin/veltc','check',f],cwd=d,env={**base,'HOME':D+('/coldh/pair-ms' if k=='ms' else '/coldh/thr-'+k),**e},stdout=o,stderr=o)
        _,st,ru=os.wait4(p.pid,0); t=(time.perf_counter()-a)*1e3; o.seek(0); s=o.read()
        if st: print(n,'EXIT',st,s[-600:]); sys.exit(1)
        if r: T[n].append(t); M[n].append(ru.ru_maxrss/1024); L[n].append((t,s))
b=vs[0][0]
for n,_,_ in vs:
    x=sorted(T[n]); print(f"{prog:10} {n:10} best {x[0]:8.1f}  median {statistics.median(x):8.1f}  ({statistics.median(x)-statistics.median(T[b]):+7.1f})  peak {statistics.median(M[n]):6.0f} MB",flush=True)
    paths={re.search(r'not decoded yet \([^)]*\)',x[1]).group(0) for x in L[n] if 'not decoded yet' in x[1]}; print('     paths taken:',paths)
    m=sorted(L[n])[len(L[n])//2][1]
    for l in m.splitlines():
        if re.match(r'(threads:|put: ms|put: fields)',l): print('    ',l)
print('load',os.getloadavg())
