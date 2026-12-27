import sys; sys.path.insert(0,'/home/user/b/ss')
from run import *
R='/home/user/branches/sw2'; base.update(VELT_STD=R+'/std',VELT_SUPPORT_LIB='/home/user/b/libvelt_support_sc.a',VELT_BUILD_STAMP='off')
V='/home/user/b/velt_tl'
for n in ('hello','todo','chat'):
    d=tempfile.mkdtemp(dir='/home/user/b/r10/f2'); f=R+'/'+P[n]; t=f[:-5]+'_ed883.velt'; s=open(f).read(); e=dict(base,VELT_BUILD_CACHE=d+'/c',VELT_HOME=d)
    def b(txt):
        open(t,'w').write(txt); r=subprocess.run([V,'build','-v',t,'-o',d+'/x'],cwd=os.path.dirname(t),env=e,capture_output=True,text=True); o=r.stderr+r.stdout; assert r.returncode==0,o[-300:]
        ps=[(int(x),float(y)) for x,y in re.findall(r'velt-lower: pass (\d+): ([\d.]+) ms, \d+ functions',o)]
        return len(ps),float(re.search(r'velt: lower\s+([\d.]+)',o)[1]),float(re.search(r'velt: total\s+([\d.]+)',o)[1]),os.path.getsize(d+'/x')
    try:
        m0=re.search(r'function main\([^)]*\)[^{]*\{',s); out={}
        for late in '01':
            e['VELT_TRACES_LATE']=late; e['VELT_BUILD_CACHE']=d+'/c'+late; l=[]
            for i in range(6):
                b(s); l.append(b(s[:m0.end()]+f'\n  const zs = [{i}, 2].map((q) => q * {i+3}); console.log(zs.length);\n'+s[m0.end():]))
            out[late]=({q[0] for q in l},min(q[1] for q in l),min(q[2] for q in l),l[-1][3])
        print(n,out,flush=True)
    finally: os.remove(t); shutil.rmtree(d)
