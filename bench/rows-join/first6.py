"""first2.py <rounds>: a server's first build in an empty home (its packages fetched before, uncounted), an edit at once, then an edit after the background work ended"""
import sys,os; NN=int(sys.argv[1]); sys.argv=['x','0','x','x']; R=__import__('glob').glob('/home/user/b9/r060/*/bin/velt')[0]; N=os.environ['NAME']; G=f'/home/user/b9/pk/{N}/bin/velt'
exec(open('/home/user/b9/bench.py').read().replace("if __name__=='__main__': main()",'')); W=D+'/first'; L=list(SIDES); stamp=str(int(time.time()))[-6:]; H0={c:home(c) for c in L}; home=lambda c: W+'/home'; k=0
def go(c,p,mark,wait=True):
    f=f'{PROG}/{P[p][0]}'; edit(c,p,mark); b=time.perf_counter(); q=subprocess.run([SIDES[c],'build',f,'-o',f'{D}/tr/{c}-{p}'],cwd=os.path.dirname(f),env=env(c,p),capture_output=True,text=True); w=(time.perf_counter()-b)*1000; assert q.returncode==0,q.stderr[-900:]; return w,q.stderr
KEEP={}
def warmed(c):
    "this side's warmed home, put at W/home: made once by its own `velt cache warm`, its background work waited for, then copied"
    global k
    if c not in KEEP:
        for i in range(2):
            os.makedirs(W+'/home'); b=time.time(); q=subprocess.run([SIDES[c],'cache','warm'],cwd=W,env=env(c,''),capture_output=True,text=True); w=time.time()-b; g=settle(); k+=1; os.rename(W+'/home',f'{W}/s-{stamp}-{k}'); print(c,f'a warm-up alone: {w:.1f} s, then background {g} s',flush=True)
        os.makedirs(W+'/home'); b=time.time(); q=subprocess.run([SIDES[c],'cache','warm'],cwd=W,env=env(c,''),capture_output=True,text=True); assert q.returncode==0,q.stderr[-900:]
        w=time.time()-b; s=settle(); KEEP[c]=f'{W}/keep-{stamp}-{c}'; os.rename(W+'/home',KEEP[c])
        u=[(os.path.relpath(os.path.join(d,f),KEEP[c]),os.path.getsize(os.path.join(d,f))) for d,_,fs in os.walk(KEEP[c]) for f in fs if os.path.getsize(os.path.join(d,f))>20e6]
        print(c,'the warmed home:',subprocess.run(['du','-sm','--apparent-size',KEEP[c]],capture_output=True,text=True).stdout.split()[0],'MB;',sum(len(f) for _,_,f in os.walk(KEEP[c])),'files'); print(c,f'warmed in {w:.1f} s, then background {s} s; files over 20 MB:',u,'said:',(q.stdout+q.stderr)[-1500:].replace(chr(10),' / '),flush=True)
    shutil.copytree(KEEP[c],W+'/home',symlinks=True)
SAID={}
def unit(c,p,x,o):
    z=re.findall(r"unit loaded from disk \((\d+) bytes",o); SAID.setdefault((p,x,c),[]).append((z[-1] if z else 'none')+(' no-package-unit' if 'no unit on disk with the program' in o else ''))
for p in os.environ.get('PROGS','http_hello,todo-api').split(','):
    A={c:{} for c in L}
    for c in L: SRC[c,p]=open(f'{tree(c)}/{P[p][0]}').read()
    try:
        for n in range(NN):
            for c in L[n%len(L):]+L[:n%len(L)]:
                if os.path.exists(W+'/home'): k+=1; os.rename(W+'/home',f'{W}/s-{stamp}-{k}')
                warmed(c); assert not left()
                with turn(c):
                    q=subprocess.run([SIDES[c],'install'],cwd=f'{PROG}/examples',env=env(c,p),capture_output=True,text=True); assert q.returncode==0,(c,q.stderr[-500:])
                    settle(); put=lambda x,v: A[c].setdefault(x,[]).append(v); t0=time.time(); w,o=go(c,p,f'first {n} {stamp}'); put('first build, warmed home',w); unit(c,p,'first build',o); put('  velt processes left after it',len(left())); answers(c,p,f'first {n} {stamp}')
                    w,o=go(c,p,f'at once {n} {stamp}'); unit(c,p,'at once',o); put('an edit 0.5 s later',w); settle(); put('  background work done after, s',time.time()-t0)
                    w,o=go(c,p,f'after {n} {stamp}'); put('an edit after that',w); unit(c,p,'after',o); put('  by a unit from disk',float('loaded from disk' in o))
    finally:
        for c in L: open(f'{tree(c)}/{P[p][0]}','w').write(SRC[c,p])
    for x in A[L[0]]: print(f'{p:11}{x:34}'+'   '.join(f'{c} {st.median(A[c][x]):7.1f} ({min(A[c][x]):.1f}..{max(A[c][x]):.1f})' for c in L),flush=True)
import collections
for (p,x,c),v in SAID.items():
    if not c.startswith('0.6'): print(p,x,c,'unit loaded:',dict(collections.Counter(v)))
print('FIRST5END')
