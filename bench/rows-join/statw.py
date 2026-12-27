"""statw.py: untimed: each server's first build in a copy of this side's warmed home and in an empty one, with VELT_STD_OBJECT_STATS=1: what of std came from the home"""
import sys,os,glob; s=open('/home/user/b9/first5.py').read(); i=s.index("for p in os.environ.get("); exec(s[:i])
K={c:sorted(glob.glob(W+'/keep-*-'+c))[-1] for c in L}
for p in ('http_hello','todo-api','regex-server'):
    for c in L:
        if c=='0.6.0b': continue
        SRC[c,p]=open(f'{tree(c)}/{P[p][0]}').read()
        for how in ('warmed','empty'):
            if os.path.exists(W+'/home'): k+=1; os.rename(W+'/home',f'{W}/s-{stamp}-{k}')
            shutil.copytree(K[c],W+'/home',symlinks=True) if how=='warmed' else os.makedirs(W+'/home')
            try:
                with turn(c):
                    subprocess.run([SIDES[c],'install'],cwd=f'{PROG}/examples',env=env(c,p),capture_output=True); settle(); edit(c,p,'stat '+how+stamp); f=f'{PROG}/{P[p][0]}'
                    q=subprocess.run([SIDES[c],'build',f,'-o',f'{D}/tr/{c}-{p}','--timings'],cwd=os.path.dirname(f),env=env(c,p,True),capture_output=True,text=True); settle()
            finally: open(f'{tree(c)}/{P[p][0]}','w').write(SRC[c,p])
            l=[x for x in q.stderr.splitlines() if 'std cache' in x or 'build cache' in x or 'velt-units' in x]; print(p,c,how,'rc',q.returncode,'objects found',sum('object found' in x for x in l),'|',' / '.join(x for x in l if 'object found' not in x)[:900],flush=True); print('     ',' '.join(f'{m[1]} {float(m[2]):.0f}' for m in re.finditer(r'^velt: (\S.*?)\s+([\d.]+) ms',q.stderr,re.M)),'|',[x for x in q.stderr.splitlines() if 'from the build cache' in x][:2],flush=True)
print('STATEND')
