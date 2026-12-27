# a golden built with the counted types of ANOTHER version of the program against a build from nothing
import os,re,subprocess,tempfile,hashlib,shutil,sys,glob,concurrent.futures as cf,json
R='/home/user/branches/sw2'; V=os.environ.get('VELT','/home/user/b/velt_sc'); OUT='/home/user/b/tw'
base=dict(os.environ,VELT_STD=R+'/std',VELT_ZIG=open('/home/user/b/zigpath').read().strip(),VELT_SUPPORT_LIB=os.environ.get('SUP','/home/user/b/libvelt_support_sc.a'),VELT_BUILD_STAMP='off',VELT_LOWER_PROFILE='1',VELT_DEBUG_ALLOC='1')
EXTRA='''
class Zq883 { n = 1; next: Zq883 | null = null; on: (() => number)[] = []; m = new Map<string, any>(); }
function zq883(): void {
  const a = new Zq883(); const b = a; b.next = a; a.on.push(() => b.n + a.n);
  const h: Record<string, any> = {}; h["f"] = (x: number) => x + 1; h["a"] = a; h["l"] = [1, { k: 2 }];
  a.m.set("x", h); const w: any = a; w.n = 3;
  const r = new RwLock(new Map<string, number>()); r.write((s) => { s.set("a", 1); });
  if (process.argv.length > 900) console.log(h["f"](2), w.next.n, r.read((s) => s.get("a") ?? 0), JSON.stringify(h["l"]), a.on[0]());
}
if (process.argv.length > 800) zq883();
'''
def sh(a,e,cwd,t):
    try:
        r=subprocess.run(a,cwd=cwd,env=e,capture_output=True,timeout=t,stdin=subprocess.DEVNULL); return r.returncode,r.stdout,r.stderr
    except subprocess.TimeoutExpired: return 'timeout',b'',b''
def one(j):
    i,f=j; g=files[i]; src=open(g).read(); d=tempfile.mkdtemp(dir='/home/user/b/r10/f2'); t=os.path.join(os.path.dirname(g),f'zz883_{os.getpid()}_{i}.velt'); cwd=os.path.dirname(g)
    def build(c,txt,x):
        open(t,'w').write(txt); rc,o,er=sh([V,'build',t,'-o',d+'/'+x],dict(base,VELT_BUILD_CACHE=d+'/'+c,VELT_HOME=d),cwd,180); er=er.decode(errors='replace')
        ps=len([l for l in er.split('\n') if l.startswith('velt-lower: pass ') and ' blocks, ' in l]); return rc,ps,er
    def run(x):
        rc,o,er=sh([d+'/'+x],dict(base,TZ='UTC'),d,30); return rc,o,re.sub(rb'0x[0-9a-f]+|\d+ ms',b'',er)
    res={'g':g[len(R)+1:]}
    try:
        rc,p,er=build('new',src,'n'); 
        if rc!=0: res['skip']='does not build'; return res
        a=run('n'); res['first']=p; hn=hashlib.sha256(open(d+'/n','rb').read()).digest(); sn=os.path.getsize(d+'/n')
        others={'more':src+EXTRA,'neighbour':open(files[i-1]).read()}
        for k,o in others.items():
            rc,_,_=build(k,o,'o')
            if rc!=0: res[k]='other does not build'; continue
            shutil.rmtree(d+'/s',ignore_errors=True); rc,p,er=build(k,src,'s')
            if rc!=0: res[k]='FAILED BUILD '+er[-400:]; continue
            b=run('s'); same=open(d+'/s','rb').read()==open(d+'/n','rb').read()
            res[k]={'passes':p,'same':same,'grow':os.path.getsize(d+'/s')-sn}
            if b!=a:
                a2=run('n'); res[k]['DIFF' if a2==a else 'unsteady']=[str(x)[:300] for x in (a,b)]
            # and once more: its own set now
            rc,p,er=build(k,src,'s'); b=run('s')
            res[k]['again']=[p,open(d+'/s','rb').read()==open(d+'/n','rb').read()]
            if rc!=0: res[k]['DIFF2']='build '+er[-300:]
            elif b!=a and 'unsteady' not in res[k]: 
                if run('n')==a: res[k]['DIFF2']=[str(x)[:300] for x in (a,b)]
        return res
    except Exception as x: res['err']=repr(x); return res
    finally:
        for q in glob.glob(t[:-5]+'*'): os.remove(q)
        shutil.rmtree(d,ignore_errors=True)
share,of=map(int,sys.argv[1].split('/')); pat=sys.argv[2] if len(sys.argv)>2 else ''
files=sorted(f for f in glob.glob(R+'/tests/golden/**/*.velt',recursive=True) if not re.search(r'/_|\.test\.velt|package\.velt|zz883',f) and pat in f and os.path.exists(f[:-5]+'.out'))
J=[(i,None) for i in range(len(files)) if i%of==share]
if __name__=='__main__':
    print(len(files),'in all;',len(J),'in this share',flush=True)
    with cf.ThreadPoolExecutor(int(os.environ.get('N','4'))) as ex, open(f'{OUT}/res{share}_{of}.jsonl','w') as w:
        for n,r in enumerate(ex.map(one,J)):
            w.write(json.dumps(r)+'\n'); w.flush()
            if 'DIFF' in json.dumps(r) or 'FAILED' in json.dumps(r) or 'err' in r: print(json.dumps(r)[:900],flush=True)
            if n%100==99: print(n+1,flush=True)
