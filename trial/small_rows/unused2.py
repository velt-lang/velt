"""hello alone against hello with one unused std import, in turn, built whole with a warm cache: wall, user, system, faults, peak, and the stages"""
import os,sys,resource; N=40; os.environ['SIDES']='m2k=/home/user/rows/m2k'; sys.argv=['x','none']
exec(open('/home/user/rows/condA.py').read().split("if __name__")[0])
H='console.log("hello");\n'
Q={'csv':'import { parseCsv } from "velt/encoding/csv";\n','inflate':'import { inflate } from "velt/compress";\n','readFileSync':'import { readFileSync } from "velt/fs";\n'}
def b(name,imp,k,x=()):
    f=f'{W}/pu-{name}.velt'; o=f'{W}/pu-{name}.out'; open(f,'w').write(imp+H+f'console.log({k});\n')
    a=resource.getrusage(resource.RUSAGE_CHILDREN); t=time.perf_counter()
    q=subprocess.run([S['m2k']+'/bin/velt','build','-v',f,'-o',o],cwd=W,env=env('m2k',VELT_UNITS='off'),capture_output=True,text=True); w=(time.perf_counter()-t)*1000; z=resource.getrusage(resource.RUSAGE_CHILDREN); assert q.returncode==0,q.stderr[-300:]
    r={'wall':w,'user':(z.ru_utime-a.ru_utime)*1e3,'system':(z.ru_stime-a.ru_stime)*1e3,'faults':z.ru_minflt-a.ru_minflt,'std lines':int(re.search(r'(\d+) std lines',q.stderr)[1])}
    for l in q.stderr.splitlines():
        m=re.match(r'velt: (.{1,16}?)\s+([\d.]+) ms',l)
        if m: r[m[1]]=r.get(m[1],0)+float(m[2])
    return r
for n,imp in Q.items():
    R={'hello':[],n:[]}
    for k in range(-3,N):
        for w,i in ((('hello',''),(n,imp)) if k%2 else ((n,imp),('hello',''))):
            r=b(w,i,k)
            if k>=0: R[w].append(r)
    dl=(R[n][0]['std lines']-R['hello'][0]['std lines'])/1e4
    print(f'== {n}: +{dl*1e4:.0f} unused lines; hello, with it, median of the pairs, per 10,000 lines')
    for key in ('wall','user','system','faults','stamp','parse','sema','lower','std cache','compile','codegen','link'):
        x=[r.get(key,0) for r in R['hello']]; y=[r.get(key,0) for r in R[n]]; d=st.median([q-p for p,q in zip(x,y)])
        print(f'{key:10}{st.median(x):9.1f}{st.median(y):9.1f}{d:+9.2f}{d/dl:+9.2f}'+(f'   dearer in {sum(q>p for p,q in zip(x,y))} of {N}' if key=='wall' else ''),flush=True)
