"""first2.py <rounds>: a server's first build in an empty home (its packages fetched before, uncounted), an edit at once, then an edit after the background work ended"""
import sys,os; NN=int(sys.argv[1]); sys.argv=['x','0','x','x']; R=__import__('glob').glob('/home/user/b9/r060/*/bin/velt')[0]; N=os.environ['NAME']; G=f'/home/user/b9/pk/{N}/bin/velt'; os.environ['SIDES']=f"0.6.0={R} 0.6.0b={R} {N}={G} {N}+p={G}"
exec(open('/home/user/b9/bench.py').read().replace("if __name__=='__main__': main()",'')); W=D+'/first'; L=list(SIDES); stamp=str(int(time.time()))[-6:]; H0={c:home(c) for c in L}; home=lambda c: W+'/home'; k=0
def go(c,p,mark,wait=True):
    f=f'{PROG}/{P[p][0]}'; edit(c,p,mark); b=time.perf_counter(); q=subprocess.run([SIDES[c],'build',f,'-o',f'{D}/tr/{c}-{p}'],cwd=os.path.dirname(f),env=env(c,p),capture_output=True,text=True); w=(time.perf_counter()-b)*1000; assert q.returncode==0,q.stderr[-900:]; return w,q.stderr
for p in os.environ.get('PROGS','http_hello,todo-api').split(','):
    A={c:{} for c in L}
    for c in L: SRC[c,p]=open(f'{tree(c)}/{P[p][0]}').read()
    try:
        for n in range(NN):
            for c in L[n%len(L):]+L[:n%len(L)]:
                if os.path.exists(W+'/home'): k+=1; os.rename(W+'/home',f'{W}/s-{stamp}-{k}')
                os.makedirs(W+'/home'); assert not left()
                with turn(c):
                    q=subprocess.run([SIDES[c],'install'],cwd=f'{PROG}/examples',env=env(c,p),capture_output=True,text=True); assert q.returncode==0,(c,q.stderr[-500:])
                    settle(); put=lambda x,v: A[c].setdefault(x,[]).append(v); t0=time.time(); w,o=go(c,p,f'first {n} {stamp}'); put('first build, empty home',w); put('  velt processes left after it',len(left())); answers(c,p,f'first {n} {stamp}')
                    w,_=go(c,p,f'at once {n} {stamp}'); put('an edit 0.5 s later',w); settle(); put('  background work done after, s',time.time()-t0)
                    w,o=go(c,p,f'after {n} {stamp}'); put('an edit after that',w); put('  by a unit from disk',float('loaded from disk' in o))
    finally:
        for c in L: open(f'{tree(c)}/{P[p][0]}','w').write(SRC[c,p])
    for x in A[L[0]]: print(f'{p:11}{x:34}'+'   '.join(f'{c} {st.median(A[c][x]):7.1f} ({min(A[c][x]):.1f}..{max(A[c][x]):.1f})' for c in L),flush=True)
print('FIRST2END')
