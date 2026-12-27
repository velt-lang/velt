"""lnk.py: what the linker needs for the ordinary std's hook objects beside a small program: base's own objects linked, whole and with --gc-sections, 20 times each"""
import subprocess,glob,time,statistics as st,os
D='/home/user/b9'; L=glob.glob(D+'/pk/base/lib/velt/**/*lld*',recursive=True); L=[x for x in L if os.path.isfile(x)][0]
def go(o,*f):
    t=[]
    for _ in range(20):
        b=time.perf_counter(); q=subprocess.run([L,'-flavor','gnu','-static','-e','0','--noinhibit-exec','--unresolved-symbols=ignore-all','--allow-multiple-definition','-o',D+'/tmp/l.so',*f,*o],capture_output=True); t.append((time.perf_counter()-b)*1000); assert q.returncode==0,q.stderr[-600:]
    return f'{st.median(t):.1f} ms ({min(t):.1f}..{max(t):.1f})'
def plain(x,n):
    b=open(x,'rb').read()
    if b[:8]!=b'veltpair': return x
    k=int.from_bytes(b[8:16],'little'); y=f'{D}/tmp/{n}-'+os.path.basename(x); open(y,'wb').write(b[16:16+k]); return y
for n in ('base','B','all'):
    o=sorted(glob.glob(f'{D}/pk/{n}/lib/hooks/*/*.o')); o=[plain(x,n) for x in o]; print(n,len(o),'objects',sum(map(os.path.getsize,o))//1024,'KB: whole',go(o),'')
