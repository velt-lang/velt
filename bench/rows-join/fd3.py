"""fd3.py <rounds> <program>: how the build is started: as today; a large descriptor table with nothing in it; descriptor 200 left open. All started the same way (fork, then exec)."""
import sys,os; NN=int(sys.argv[1]); p=sys.argv[2]; sys.argv=['x','0','x','x']; os.environ['SIDES']="join="+os.environ.get('JOIN','/home/user/b9/pk/join')+"/bin/velt"
exec(open('/home/user/b9/bench.py').read().replace("if __name__=='__main__': main()",'')); c='join'
def big(): n=os.open('/dev/null',os.O_RDONLY); os.dup2(n,200); os.close(n)
def opened(): big()
W={'as today':(lambda:None,True),'as today 2':(lambda:None,True),'large table':(big,True),'200 open':(opened,False)}
SRC[c,p]=open(f'{tree(c)}/{P[p][0]}').read(); A={h:[] for h in W}; L=list(W)
try:
    for n in range(-2,NN):
        for h in L[n%4:]+L[:n%4]:
            with turn(c):
                edit(c,p,f'fd {h} {n} {time.time()}'); f=f'{PROG}/{P[p][0]}'; pre,cf=W[h]; b=time.perf_counter()
                q=subprocess.run([SIDES[c],'build',f,'-o',f'{D}/tr/fd-{p}','--timings'],cwd=os.path.dirname(f),env=env(c,p),capture_output=True,text=True,preexec_fn=pre,close_fds=cf); w=(time.perf_counter()-b)*1000; assert q.returncode==0,q.stderr[-500:]
            d={'wall':w,**{m[1]:float(m[2]) for m in re.finditer(r'^velt: (\S.*?)\s+([\d.]+) ms',q.stderr,re.M)}}
            if n>=0: A[h].append(d)
finally: open(f'{tree(c)}/{P[p][0]}','w').write(SRC[c,p])
ks=[k for k in A['as today'][0] if st.median(x.get(k,0) for x in A['as today'])>=1]; print(f'{p:12}'+' '.join(f'{k[:9]:>9}' for k in ks))
for h in A: print(f'{h:12}'+' '.join(f'{st.median(x.get(k,0) for x in A[h]):9.1f}' for k in ks))
