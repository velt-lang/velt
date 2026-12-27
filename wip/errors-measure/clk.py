import subprocess,resource,statistics as s,os,shutil,tempfile
W='/home/user/w'; C=W+'/clk'; P=[('switch0',['random','2000']),('switch0',['runs','8000']),('switch1',['random','2000']),('switch4',['random','2000']),('switch9',['random','2000']),('switch9',['runs','8000']),('closures',[]),('map_walks',[])]
sides={'H2':'h2req','ZD':'zm2'}
for m,bk in (('cl',['--backend','cranelift']),('llvm',[])):
    for p in sorted({p for p,_ in P}):
        for n,t in sides.items():
            h=tempfile.mkdtemp(dir=C); e=dict(os.environ,VELT_ZIG=open(W+'/zig.path').read().strip(),VELT_STD=f'/home/user/branches/{t}/std',VELT_HOME=h,VELT_BUILD_CACHE=h+'/c')
            r=subprocess.run([f'{W}/bin-{n}/velt','build','--release',*bk,f'{C}/{p}.velt','-o',f'{C}/{p}-{n}-{m}'],env=e,capture_output=True,text=True); shutil.rmtree(h)
            if r.returncode: print(p,n,m,r.stderr[:500])
        shutil.copy2(f'{C}/{p}-H2-{m}',f'{C}/{p}-H2b-{m}')
def ir(x,a):
    o=subprocess.run(['valgrind','--tool=cachegrind','--cache-sim=no','--cachegrind-out-file=/dev/null',x,*a],capture_output=True,text=True,env=dict(os.environ,VELT_THREADS='1')).stderr
    return int([l for l in o.split('\n') if 'I refs' in l or 'I  refs' in l or 'refs:' in l][0].split()[-1].replace(',',''))
T={}
for k in range(15):
    for m in ('cl','llvm'):
        for p,a in P:
            o=['H2','ZD','H2b']; o=o[k%3:]+o[:k%3]
            for n in o:
                b=resource.getrusage(resource.RUSAGE_CHILDREN); subprocess.run([f'{C}/{p}-{n}-{m}',*a],stdout=subprocess.DEVNULL); q=resource.getrusage(resource.RUSAGE_CHILDREN)
                T.setdefault((m,p,' '.join(a),n),[]).append(q.ru_utime+q.ru_stime-b.ru_utime-b.ru_stime)
print('load',os.getloadavg())
for m in ('cl','llvm'):
    for p,a in P:
        g=lambda n:T[(m,p,' '.join(a),n)]; A,B,Z=g('H2'),g('H2b'),g('ZD'); base=A+B
        i=''
        if p.startswith('switch') and a[0]=='random': x,y=ir(f'{C}/{p}-H2-{m}',['random','50']),ir(f'{C}/{p}-ZD-{m}',['random','50']); i='instr %+.1f%%'%((y/x-1)*100)
        print(f'{m} {p} {" ".join(a)}: base median {s.median(base):.3f} s; head median {(s.median(Z)/s.median(base)-1)*100:+.1f} % best {(min(Z)/min(base)-1)*100:+.1f} %; control copy median {(s.median(B)/s.median(A)-1)*100:+.1f} best {(min(B)/min(A)-1)*100:+.1f} {i}')
