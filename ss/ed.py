import sys; sys.path.insert(0,'/home/user/b/ss')
from run import *
SETS=os.environ.get('SETS')
def one(n,src,edits):
    d=tempfile.mkdtemp(dir='/home/user/b/r10/f2')
    # the program beside the packages it imports: a copy of its folder within the repository
    f=R+'/'+P[n]; t=f[:-5]+'_ed883.velt'; s=open(f).read()
    e=dict(base,VELT_BUILD_CACHE=d+'/c',VELT_HOME=d,VELT_CACHE_STATS='1')
    if SETS: e['VELT_START_SETS']=':'.join(f'{D}/{x}.set' for x in SETS.split(','))
    try:
        for what,a,b in [('first',None,None)]+edits:
            if a:
                assert a in s,(n,a); s=s.replace(a,b,1)
            open(t,'w').write(s)
            r=subprocess.run(['/home/user/b/velt_st2','build','-v',t,'-o',d+'/x'],cwd=os.path.dirname(t),env=e,capture_output=True,text=True); o=r.stderr+r.stdout
            open(f'{D}/ed_{n}_{what.split()[0]}.log','w').write(o)
            if r.returncode: print(n,what,'FAILED',o[-500:]); continue
            ps=[(int(x),round(float(y)),int(z)) for x,y,z in re.findall(r'velt-lower: pass (\d+): ([\d.]+) ms, (\d+) functions',o)]
            print(n,what,ps,re.search(r'velt: lower\s+([\d.]+)',o)[1],[l[:260] for l in o.split('\n') if re.search('EXACT|SURPLUS|without the set|kept|grew',l)][:6],flush=True)
    finally: os.remove(t); shutil.rmtree(d)
if __name__=='__main__':
    one('hello',None,[('1:text','Hello','Hallo'),('2:line','function main() {','function main() {\n  console.log("x", 1 + 2);'),('3:closure','function main() {','function main() {\n  const zs = [1, 2].map((q) => q * 3); console.log(zs.length);')])
    one('todo',None,[('1:line','function main() {','function main() {\n  console.log("x", 1 + 2);'),('2:closure','function main() {','function main() {\n  const zs = [1, 2].map((q) => q * 3); console.log(zs.length);')])
