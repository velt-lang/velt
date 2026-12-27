import os,sys,subprocess as sp,shutil,glob
W='RVDIR/w/lk'; C=sys.argv[1]; only=sys.argv[2:]
os.makedirs(W+'/d/app',exist_ok=True); os.makedirs(W+'/d/lib/src',exist_ok=True)
man=lambda r:'import type { Package } from "velt/package";\n\nexport const pkg: Package = { version: "0.1.0", %s };\n'%r
open(W+'/d/lib/package.velt','w').write(man('name: "lib"')); open(W+'/d/app/package.velt','w').write(man('name: "app", dependencies: { lib: { path: "../lib" } }'))
shutil.rmtree(W+'/d/cache',ignore_errors=True)
def run(units,make='1'):
    e=dict(os.environ,VELT_BUILD_CACHE=W+'/d/cache',VELT_UNITS='off',VELT_STD=C+'/std',VELT_SUPPORT_LIB=C+'/libvelt_support.a',VELT_UNITS_FREEZE='panic')
    if units: e.update(VELT_UNITS='2',VELT_UNITS_PACKAGES='all',VELT_UNITS_DISK=W+'/d/units',VELT_UNITS_MAKE='1',VELT_UNITS_SAY='1')
    try: r=sp.run([C+'/velt','run','main.velt'],cwd=W+'/d/app',env=e,capture_output=True,text=True,errors='replace',timeout=120)
    except sp.TimeoutExpired: return ('TIMEOUT','',9),''
    return (r.stdout,'\n'.join(l for l in r.stderr.split('\n') if not l.startswith('velt-units')),r.returncode),r.stderr
import re
B=re.split(r'\n(?=(?:export |async )*(?:function|class) )',open(W+'/lib.velt').read()); N={re.search(r'(?:function|class) (\w+)',b)[1]:b for b in B}
def lib(imp):
    todo=list(imp); got=[]
    while todo:
        x=todo.pop()
        if x in got: continue
        got.append(x); todo+=[y for y in N if y!=x and re.search(r'\b%s\b'%y,N[x])]
    return '\n'.join(b.rstrip() for n,b in N.items() if n in got)+'\n'
bad=0
for f in sorted(glob.glob(W+'/p/*.velt')):
    n=os.path.basename(f)[:-5]
    if only and n not in only: continue
    shutil.copy(f,W+'/d/app/main.velt'); open(W+'/d/lib/src/lib.velt','w').write(lib([x.strip() for x in re.search(r'import \{(.*?)\}',open(f).read())[1].split(',')])); w,_=run(0); u,said=run(1); why=[l.split('checked with the program: ')[1] for l in said.split('\n') if 'checked with the program: ' in l]
    ok=w==u; bad+=not ok; print('same ' if ok else 'DIFF ',n,w[2],repr((w[0] or w[1])[:150]),why,flush=True)
    if not ok: print('   units:',u[2],repr((u[0]+u[1])[:500]),flush=True)
print('differ',bad)
