"""statx.py <rounds>: the stages of a first build in a copy of each side's warmed home (SIDES), then of an edit after it; medians"""
import sys,os,glob; NR=int(sys.argv[1]); s=open('/home/user/b9/first6.py').read(); i=s.index("for p in os.environ.get("); sys.argv=['x','0']; exec(s[:i])
K={c:sorted(glob.glob(W+'/keep-*-'+c))[-1] for c in L}
for p in os.environ['PROGS'].split(','):
    A={}
    for c in L: SRC[c,p]=open(f'{tree(c)}/{P[p][0]}').read()
    for n in range(NR):
        for c in L[n%len(L):]+L[:n%len(L)]:
            if os.path.exists(W+'/home'): k+=1; os.rename(W+'/home',f'{W}/s-{stamp}-{k}')
            shutil.copytree(K[c],W+'/home',symlinks=True)
            try:
                with turn(c):
                    subprocess.run([SIDES[c],'install'],cwd=f'{PROG}/examples',env=env(c,p),capture_output=True); settle(); f=f'{PROG}/{P[p][0]}'
                    for what in ('first','edit'):
                        edit(c,p,f'{what}{n}{stamp}'); q=subprocess.run([SIDES[c],'build',f,'-o',f'{D}/tr/{c}-{p}','--timings'],cwd=os.path.dirname(f),env=env(c,p),capture_output=True,text=True); assert q.returncode==0; settle()
                        open(f'{D}/out/statx-{p}-{c}-{what}.txt','w').write(q.stderr); d=A.setdefault((c,what),{})
                        for m in re.finditer(r'^velt: (\s*\S.*?)\s+([\d.]+) ms',q.stderr,re.M): d.setdefault(m[1],[]).append(float(m[2]))
                        m=re.search(r'\((\d+) of (\d+) functions from the build cache',q.stderr); d.setdefault('functions not from the cache',[]).append(int(m[2])-int(m[1])); d.setdefault('functions',[]).append(int(m[2]))
            finally: open(f'{tree(c)}/{P[p][0]}','w').write(SRC[c,p])
    for (c,w),d in A.items(): print(p,c,w,' '.join(f'{x.strip()} {st.median(v):.0f}' for x,v in d.items() if st.median(v)>=1.5 or 'func' in x),flush=True)
print('STATXEND')
