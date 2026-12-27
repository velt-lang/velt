import os,shutil,subprocess as sp,time,glob,sys
C=sys.argv[1]; T='RVDIR/w/mk/i'; shutil.rmtree(T,ignore_errors=True); P=T+'/prefix'
for d in ('bin','lib','std'): os.makedirs(f'{P}/{d}')
shutil.copy(C+'/velt',P+'/bin/veltc'); shutil.copy(C+'/libvelt_support.a',P+'/lib/'); shutil.copytree(C+'/std',P+'/std',dirs_exist_ok=True)
def put(p,t): os.makedirs(os.path.dirname(f'{T}/w/{p}'),exist_ok=True); open(f'{T}/w/{p}','w').write(t)
man=lambda n,r='':'import type { Package } from "velt/package";\n\nexport const pkg: Package = { name: "%s", version: "0.1.0"%s };\n'%(n,r)
put('lib/package.velt',man('lib')); put('lib/src/lib.velt','export function twice(n: number): number {\n  return n * 2;\n}\n'); put('app/package.velt',man('app',', dependencies: { lib: { path: "../lib" } }')); put('app/main.velt','import { twice } from "lib";\nconsole.log(twice(2));\n'); put('plain/main.velt','console.log(1);\n')
E=dict(os.environ,VELT_HOME=T+'/home',VELT_CACHE_WARM='on',VELT_UNITS='always',VELT_UNITS_SAY='1'); [E.pop(k,None) for k in ('CI','VELT_STD','VELT_SUPPORT_LIB','VELT_BUILD_CACHE')]
def velt(a,cwd,**e):
    r=sp.run([P+'/bin/veltc']+a,cwd=f'{T}/w/{cwd}',env=dict(E,**e),capture_output=True,text=True,timeout=300); print(' ',a[:2],cwd,e.get('VELT_UNITS_PACKAGES'),r.returncode,[l[12:100] for l in r.stderr.split('\n') if l.startswith('velt-units')] or r.stderr[-300:],flush=True)
velt(['cache','std-unit','--out',P+'/lib/std-unit'],'app',VELT_BUILD_CACHE='off'); print(os.listdir(P+'/lib/std-unit'))
D=lambda: [os.path.dirname(p) for p in glob.glob(T+'/home/**/*.unit',recursive=True)]
def settle():
    t=time.time(); time.sleep(1)
    while time.time()-t<100 and glob.glob(T+'/home/**/*.mark',recursive=True): time.sleep(1)
    print('   units:',[sorted(os.listdir(d)) for d in set(D())],flush=True)
velt(['check','main.velt'],'app',VELT_UNITS_PACKAGES='all'); settle(); velt(['check','main.velt'],'app',VELT_UNITS_PACKAGES='all'); velt(['check','main.velt'],'plain'); velt(['check','main.velt'],'plain',VELT_UNITS_PACKAGES='1'); velt(['run','main.velt'],'plain')
d=D()[0]; u=glob.glob(d+'/*.unit')[0]
for i in range(9): p=u.replace('.unit','')[:-3]+f'a{i}0.unit'; shutil.copy(u,p); os.utime(p,(time.time()-4000-i,)*2)
os.utime(u,(time.time()-9000,)*2)
put('lib/src/lib.velt','export function twice(n: number): number {\n  return n + n;\n}\n'); print('# more units than stay, and another made'); velt(['check','main.velt'],'app',VELT_UNITS_PACKAGES='all'); settle()
velt(['check','main.velt'],'app',VELT_UNITS_PACKAGES='all'); velt(['check','main.velt'],'plain'); velt(['check','main.velt'],'plain',VELT_UNITS_PACKAGES='1'); velt(['run','main.velt'],'plain')
