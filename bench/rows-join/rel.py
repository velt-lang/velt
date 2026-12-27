"""rel.py <rounds>: `velt build --release`: the first build in a copy of each side's warmed home, then a build after an edit; the program run and asked; its size"""
import sys,os,glob; NR=int(sys.argv[1]); TG=sys.argv[2]; s=open('/home/user/b9/first6.py').read(); i=s.index("for p in os.environ.get("); sys.argv=['x','0']; exec(s[:i])
K={c:sorted(glob.glob(W+'/keep-*-'+c))[-1] for c in L}; R={}
for p in os.environ['PROGS'].split(','):
    A={}; S={}
    for c in L: SRC[c,p]=open(f'{tree(c)}/{P[p][0]}').read()
    for n in range(NR):
        for c in L[n%len(L):]+L[:n%len(L)]:
            if os.path.exists(W+'/home'): k+=1; os.rename(W+'/home',f'{W}/s-{stamp}-{k}')
            shutil.copytree(K[c],W+'/home',symlinks=True)
            try:
                with turn(c):
                    if P[p][1]: subprocess.run([SIDES[c],'install'],cwd=f'{PROG}/examples',env=env(c,p),capture_output=True); settle()
                    f=f'{PROG}/{P[p][0]}'; out=f'{D}/tr/{c}-{p}'
                    for x in glob.glob(out+'*'): k+=1; os.rename(x,f'{D}/tmp/o-{stamp}-{k}')
                    for what in ('first','edit'):
                        m=f'{what}{n} {stamp}'; edit(c,p,m); b=time.perf_counter(); q=subprocess.run([SIDES[c],'build','--release',f,'-o',out,'--timings'],cwd=os.path.dirname(f),env=env(c,p),capture_output=True,text=True); w=(time.perf_counter()-b)*1000; assert q.returncode==0,q.stderr[-900:]
                        settle(); answers(c,p,m); A.setdefault((what,c),[]).append(w); S[c]=os.path.getsize(out); open(f'{D}/out/rel-{p}-{c}-{what}.txt','w').write(q.stderr)
            finally: open(f'{tree(c)}/{P[p][0]}','w').write(SRC[c,p])
    R[p]={'|'.join(a):v for a,v in A.items()}; R[p]['size']=S; json.dump(R,open(f'{D}/out-{TG}.json','w'))
    for what in ('first','edit'):
        o=st.mean(st.median(A[what,c]) for c in ([c for c in L if c.startswith('0.6.0')] or L[:1]))
        print(f'{p:13}{what:6}'+'   '.join(f"{c} {st.median(A[what,c]):.0f} ({min(A[what,c]):.0f}..{max(A[what,c]):.0f}) {(st.median(A[what,c])/o-1)*100:+.1f}%" for c in L),flush=True)
    print(f'{p:13}size  '+'   '.join(f'{c} {S[c]/1024:.0f} KB' for c in L),flush=True)
print('RELEND')
