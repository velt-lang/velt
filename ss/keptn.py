import sys; sys.path.insert(0,'/home/user/b/ss')
from run import *
W=R+'/share/velt/warm/server/src/'
def b(f,d,e):
    r=subprocess.run(['/home/user/b/velt_st2','build','-v',f,'-o',d+'/x'],cwd=os.path.dirname(f),env=dict(e,VELT_BUILD_STAMP='off'),capture_output=True,text=True); o=r.stderr+r.stdout
    if r.returncode: return 'FAILED '+o[-400:]
    ps=[(int(x),round(float(y))) for x,y in re.findall(r'velt-lower: pass (\d+): ([\d.]+) ms, \d+ functions',o)]
    m=re.search(r'\((\d+) of (\d+) functions from the build cache',o)
    cg=re.search(r'velt: codegen\s+([\d.]+)',o)
    return (len(ps[max(i for i,p in enumerate(ps) if p[0]==0):]),m and f'{m[1]}/{m[2]} missing {int(m[2])-int(m[1])}',cg and cg[1],os.path.getsize(d+'/x'))
def go(name,warm,user):
    d=tempfile.mkdtemp(dir='/home/user/b/r10/f2')
    def env(s):
        e=dict(base,VELT_BUILD_CACHE=d+'/c',VELT_HOME=d)
        if s: e['VELT_START_SETS']=':'.join(f'{D}/{x}.set' for x in s)
        return e
    print('==',name,'http',b(W+'http.velt',d,env(warm)),'socket',b(W+'socket.velt',d,env(warm)),flush=True)
    for n in ('hello','todo','chat','hw','md'):
        c=d+'/c2'; shutil.copytree(d+'/c',c); f=P[n]; f=f if f[0]=='/' else R+'/'+f
        print('  ',n,b(f,d,dict(env(user),VELT_BUILD_CACHE=c)),flush=True); shutil.rmtree(c)
    shutil.rmtree(d)
A=['hello','todo','chat']
go('today',None,None); go('both with the set',A,A); go('warm-up without, program with',None,A)
