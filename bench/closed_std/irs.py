"""irs.py: what clang gets of each program, --release: functions defined and lines of LLVM IR per side, the largest left. The kept home of each side, --emit=llvm."""
import subprocess,os,re,glob,shutil,concurrent.futures as F
D='/home/user/b9'; Z=glob.glob(D+'/zighome/cache/zig/*/*/zig')[0]
def go(a):
    c,p=a; v=glob.glob(D+'/r060/*/bin/velt')[0] if c=='0.6.0' else f'{D}/pk/{c}/bin/velt'; s=f"{D}/programs/{'v060' if c=='0.6.0' else 'head'}/{p}.velt"; h=f'{D}/t1/ir-{c}-{p}'
    if not os.path.isdir(h): shutil.copytree(f'{D}/H/keep-{c}',h,symlinks=True)
    q=subprocess.run([v,'build','--release','--emit=llvm',s],capture_output=True,text=True,cwd=D+'/tmp',env=dict(PATH=os.environ['PATH'],HOME=h,VELT_ZIG=Z,VELT_CLANG=D+'/zigclang') if c=='0.6.0' else dict(PATH=os.environ['PATH'],HOME=h,VELT_ZIG=Z)); o=q.stdout
    if q.returncode: return c,p,q.stderr[-200:],[]
    fs=[(m[0].count('\n'),re.search(r'@"?([^"(]+)"?\(',m[0])[1]) for m in re.finditer(r'^define .*?^}',o,re.M|re.S)]; open(f'{h}.ll','w').write(o)
    return c,p,(len(fs),sum(n for n,_ in fs)),sorted(fs,reverse=True)[:6]
with F.ThreadPoolExecutor(3) as x: R=list(x.map(go,[(c,p) for p in ('hello','replace','regex','readfile','wordfreq') for c in ('0.6.0','base','A','B','all')]))
for c,p,n,l in R: print(f'{p:9}{c:6}',n,'; '.join(f'{b} {a}' for a,b in l) if c!='base' else '')
