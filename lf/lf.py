import os,re,subprocess,tempfile,sys,glob,shutil,json,concurrent.futures as cf,itertools,random
R='/home/user/b/lf/src_eo'; V='/home/user/b/velt_eo'
base={k:v for k,v in os.environ.items() if not k.startswith('VELT')}; base.update(VELT_STD=R+'/std',VELT_SUPPORT_LIB='/home/user/b/libvelt_support_eo.a',VELT_ZIG=open('/home/user/b/zigpath').read().strip(),VELT_BUILD_CACHE='off',VELT_SEMA_TIMINGS='1',VELT_HOME='/home/user/b/lf/home')
LATE=['freezable types','record views','left out fields','copies of records','views known too late','writes a record loses','deleted or added properties','stopped fills','static members','made interfaces','returned objects','record refusals','known too late']
def rounds(t): return [m for l in t.split('\n') if not re.search(r' x\d+$',l.rstrip()) for m in re.findall(r'round: ([a-z _]+?)(?:\s\s|\s+\d|$)',l)]
def go(f,alone,emit=True,cwd=None):
    e=dict(base); 
    if alone: e['VELT_LATE_ALONE']='1'
    try: r=subprocess.run([V]+(['build',f,'--emit','vir'] if emit else ['check',f]),cwd=cwd or os.path.dirname(f),env=e,capture_output=True,text=True,timeout=200)
    except subprocess.TimeoutExpired: return ('timeout',[], '', '')
    diag='\n'.join(l for l in r.stderr.split('\n') if re.search(r'(error|warning|note|ICE|panick)',l))
    return r.returncode,rounds(r.stderr),r.stdout,diag
def scan(f):
    rc,rs,_,d=go(f,False,False); return f,rc,[x.strip() for x in rs if x.strip() in LATE],d
if sys.argv[1]=='scan':
    F=sorted(f for f in glob.glob(R+'/tests/golden/**/*.velt',recursive=True) if not re.search(r'/_|\.test\.velt|package\.velt|zz',f))
    with cf.ThreadPoolExecutor(4) as ex, open('/home/user/b/lf/scan.jsonl','w') as w:
        for n,(f,rc,l,d) in enumerate(ex.map(scan,F)):
            if l: w.write(json.dumps([f,rc,l])+'\n'); w.flush()
            if n%1000==999: print(n+1,flush=True)
