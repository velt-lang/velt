import sys; sys.path.insert(0,'/home/user/b/ss')
from run import *
R='/home/user/branches/sw2'; base.update(VELT_STD=R+'/std',VELT_SUPPORT_LIB='/home/user/b/libvelt_support_sc.a',VELT_BUILD_STAMP='off')
V='/home/user/b/velt_sc'
for n in ('hello','todo','chat'):
    d=tempfile.mkdtemp(dir='/home/user/b/r10/f2'); f=R+'/'+P[n]; t=f[:-5]+'_ed883.velt'; s=open(f).read(); e=dict(base,VELT_BUILD_CACHE=d+'/c',VELT_HOME=d)
    def b(txt):
        open(t,'w').write(txt); r=subprocess.run([V,'build','-v',t,'-o',d+'/x'],cwd=os.path.dirname(t),env=e,capture_output=True,text=True); o=r.stderr+r.stdout; assert r.returncode==0,o[-300:]
        ps=[(int(x),float(y)) for x,y in re.findall(r'velt-lower: pass (\d+): ([\d.]+) ms, \d+ functions',o)]
        return len(ps),float(re.search(r'velt: lower\s+([\d.]+)',o)[1]),float(re.search(r'velt: total\s+([\d.]+)',o)[1]),os.path.getsize(d+'/x')
    try:
        b(s); no=[];st=[]
        for i in range(7):
            m0=re.search(r'function main\([^)]*\)[^{]*\{',s); x=s[:m0.end()]+f'\n  if (process.argv.length > {90+i}) console.log("edited", {i});\n'+s[m0.end():]
            for q in subprocess.run(['find',d+'/c','-type','d','-name','counted'],capture_output=True,text=True).stdout.split(): shutil.rmtree(q)
            no.append(b(x)); st.append(b(x.replace('edited','again')))
        m=lambda l,k:sorted(q[k] for q in l)[0]
        print(n,'nothing: passes',{q[0] for q in no},'lower',m(no,1),'total',m(no,2),'size',no[-1][3],'| start: passes',{q[0] for q in st},'lower',m(st,1),'total',m(st,2),'size',st[-1][3],flush=True)
    finally: os.remove(t); shutil.rmtree(d)
