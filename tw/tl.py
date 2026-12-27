# trace glue last: against the same compiler with it off: a first build's bytes, the passes; an edit that adds a closure
import os,sys; sys.argv=[sys.argv[0],sys.argv[1]]+sys.argv[2:]
os.environ.setdefault('VELT','/home/user/b/velt_tl')
exec(open('/home/user/b/tw/twice.py').read().split("if __name__")[0])
EDIT='''
class Zt883 { n = 1; next: Zt883 | null = null; on: (() => number)[] = []; }
if (process.argv.length > 800) { const a = new Zt883(); const b = a; b.next = a; a.on.push(() => b.n + a.n); console.log(a.on[0]()); }
'''
CLOS=EDIT.replace("console.log(a.on[0]())","a.on.push(() => b.n * 2); console.log(a.on[0]())")
def two(j):
    i,f=j; g=files[i]; src=open(g).read(); d=tempfile.mkdtemp(dir='/home/user/b/r10/f2'); t=os.path.join(os.path.dirname(g),f'zz883_t{os.getpid()}_{i}.velt'); cwd=os.path.dirname(g); res={'g':g[len(R)+1:]}
    def build(c,txt,x,late):
        open(t,'w').write(txt); rc,o,er=sh([V,'build',t,'-o',d+'/'+x],dict(base,VELT_BUILD_CACHE=d+'/'+c,VELT_HOME=d,VELT_TRACES_LATE=late),cwd,180); er=er.decode(errors='replace')
        return rc,len([l for l in er.split('\n') if l.startswith('velt-lower: pass ') and ' blocks, ' in l]),er
    def by(x):
        # the functions and their sizes: the trace glue is last in one and where it is asked for in the other
        o=subprocess.run(['nm','-S','--defined-only',d+'/'+x+'.o'],capture_output=True,text=True).stdout.split('\n')
        return sorted(' '.join(l.split()[1:]) for l in o if l and l.split()[-2] in 'tT')
    try:
        r0,p0,_=build('c0',src,'x','0'); 
        if r0!=0: res['skip']=1; return res
        a=by('x'); r1,p1,e1=build('c1',src,'x','1'); b=by('x') if r1==0 else b''
        res.update(first=[p0,p1,a==b]); 
        if "changed an answer" in e1: res['changed']=1
        r0,_,_=build('e0',src+EDIT,'x','0'); r1,_,_=build('e1',src+EDIT,'x','1')
        if r0==0 and r1==0:
            _,p0,_=build('e0',src+CLOS,'x','0'); a=by('x'); r1,p1,e1=build('e1',src+CLOS,'x','1'); res['edit']=[p0,p1,r1==0 and a==by('x')]
            if r1!=0: res['FAILED']=e1[-400:]
        return res
    except Exception as x: res['err']=repr(x); return res
    finally:
        for q in glob.glob(t[:-5]+'*'): os.remove(q)
        shutil.rmtree(d,ignore_errors=True)
print(len(J),flush=True)
with cf.ThreadPoolExecutor(int(os.environ.get('N','4'))) as ex, open(f'{OUT}/tl{share}_{of}.jsonl','w') as w:
    for n,r in enumerate(ex.map(two,J)):
        w.write(json.dumps(r)+'\n'); w.flush()
        if 'err' in r or 'FAILED' in r or not r.get('first',[0,0,1])[2] or not r.get('edit',[0,0,1])[2]: print(json.dumps(r)[:700],flush=True)
        if n%100==99: print(n+1,flush=True)
