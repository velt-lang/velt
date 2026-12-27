import os,subprocess as sp,sys,time,shutil,glob
C=sys.argv[1]; W='RVDIR/w/mk/t'; shutil.rmtree(W,ignore_errors=True)
man=lambda n,r='':'import type { Package } from "velt/package";\n\nexport const pkg: Package = { name: "%s", version: "0.1.0"%s };\n'%(n,r)
def put(p,t): os.makedirs(os.path.dirname(f'{W}/{p}'),exist_ok=True); open(f'{W}/{p}','w').write(t)
LIB='export class Box {\n  n = 1;\n}\nexport function twice(n: number): number {\n  return n * 2;\n}\n'
UNDER=LIB+'export function under(m: Mutex<Box>, f: (v: Box) => void): void {\n  m.with(f);\n}\n'
MAIN='import { twice } from "lib";\nasync function run() {\n  await sleep(1);\n  console.log(JSON.stringify(twice(2)));\n}\nawait run();\n'
put('lib/package.velt',man('lib')); put('lib/src/lib.velt',LIB); put('app/package.velt',man('app',', dependencies: { lib: { path: "../lib" } }')); put('app/main.velt',MAIN)
put('app/main.test.velt','import { test, expect } from "velt/test";\nimport { twice } from "lib";\ntest("t", () => {\n  expect(twice(2)).toBe(4);\n});\n')
U=W+'/cache/std-unit'
E=dict(os.environ,VELT_BUILD_CACHE=W+'/cache',VELT_CACHE_WARM='on',VELT_UNITS='always',VELT_UNITS_PACKAGES='all',VELT_UNITS_SAY='1',VELT_BUILD_STAMP='off',VELT_STD=C+'/std',VELT_SUPPORT_LIB=C+'/libvelt_support.a'); E.pop('CI',None)
def units(): return sorted(os.path.basename(p)[:44] for p in glob.glob(W+'/cache/**/*.unit',recursive=True))
def marks(): return [(os.path.basename(p)[:30],open(p).read().replace('\n','|')[:200]) for p in glob.glob(W+'/cache/**/*.mark',recursive=True)]
def velt(args,cwd='app',**e):
    r=sp.run([C+'/velt']+args,cwd=f'{W}/{cwd}',env=dict(E,**e),capture_output=True,text=True,errors='replace',timeout=300); s=[l[12:] for l in r.stderr.split('\n') if l.startswith('velt-units: ')]
    k=[x for x in s if 'making' in x or 'background' in x or 'no unit' in x or 'checked with the program' in x or "can't serve" in x or 'loaded' in x]
    print('  ',args,cwd,'exit',r.returncode,'STARTED' if any('making the unit' in x for x in s) else '',[x[:90] for x in k],flush=True); return r
def settle(m=90):
    t=time.time(); time.sleep(1)
    while time.time()-t<m and any('started' in x[1] for x in marks()): time.sleep(1)
    print('   settled',round(time.time()-t),'s units',len(units()),'marks',marks(),flush=True)
print('# std then packages'); velt(['check','main.velt']); settle(); velt(['check','main.velt']); settle(); velt(['check','main.velt'])
print('# each command, twice')
for a,c in ((['check','main.velt'],'app'),(['check'],'app'),(['check','app/main.velt'],'.'),(['check','../app/main.velt'],'lib'),(['check',W+'/app/main.velt'],'.'),(['run','main.velt'],'app'),(['build','main.velt','-o','x'],'app'),(['build','--release','main.velt','-o','y'],'app'),(['test'],'app'),(['check','main.test.velt'],'app')):
    n=len(units()); r=velt(a,c); settle(); r=velt(a,c); settle()
    if len(units())!=n: print('   NEW UNIT',units())
os.symlink(W+'/app',W+'/link'); print('# through a link'); velt(['check','main.velt'],'link'); settle(); velt(['check','main.velt'],'link'); settle()
print('# a package that has errors alone'); put('lib/src/lib.velt',UNDER); put('app/main.velt','import { Box, under } from "lib";\nasync function run() {\n  await sleep(1);\n  const m = new Mutex<Box>(new Box());\n  under(m, (v) => {\n    v.n += 1;\n  });\n  console.log(m.with((v) => v.n));\n}\nawait run();\n')
for _ in range(2): velt(['check','main.velt']); settle(30)
for p in glob.glob(W+'/cache/**/*.mark',recursive=True): os.utime(p,(time.time()-700,)*2)
velt(['check','main.velt']); settle(30)
print('# read only units'); 
