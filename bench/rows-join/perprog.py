"""perprog.py: in ONE warmed home: regex-server's first build, then log-server's first build, then an edit of each: the passes of lowering and the time"""
import sys,os,glob; s=open('/home/user/b9/first6.py').read(); i=s.index("for p in os.environ.get("); sys.argv=['x','0']; exec(s[:i])
K={c:sorted(glob.glob(W+'/keep-*-'+c))[-1] for c in L}; XENV['VELT_LOWER_PROFILE']='1'
for c in L:
    for n in range(3):
        if os.path.exists(W+'/home'): k+=1; os.rename(W+'/home',f'{W}/s-{stamp}-{k}')
        shutil.copytree(K[c],W+'/home',symlinks=True); r=[]
        for what in ('first','edit'):
            for p in ('regex-server','log-server')[::1 if n%2 else -1]:
                SRC[c,p]=open(f'{tree(c)}/{P[p][0]}').read()
                try:
                    with turn(c):
                        subprocess.run([SIDES[c],'install'],cwd=f'{PROG}/examples',env=env(c,p),capture_output=True); settle(); f=f'{PROG}/{P[p][0]}'; edit(c,p,f'{what}{n}{stamp}'); b=time.perf_counter()
                        q=subprocess.run([SIDES[c],'build',f,'-o',f'{D}/tr/{c}-{p}'],cwd=os.path.dirname(f),env=env(c,p),capture_output=True,text=True); w=(time.perf_counter()-b)*1000; assert q.returncode==0; settle()
                finally: open(f'{tree(c)}/{P[p][0]}','w').write(SRC[c,p])
                r.append(f"{p} {what} {w:.0f} ms, {len(re.findall(r'^velt-lower: pass [0-9]+: [0-9.]+ ms',q.stderr,re.M))} passes")
        print(c,n,' | '.join(r),flush=True)
