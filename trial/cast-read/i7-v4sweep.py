from pathlib import Path
import os,subprocess,re,sys,concurrent.futures,collections,time,threading,shutil
D=Path(os.environ['D'])
B=D/'issue7673'
out=B/'sweep4'
out.mkdir(exist_ok=True)
tasks=[]
for group,globs in [('kit',[]),('std',['std/*.velt']),('packages',['packages/*.test.velt']),('apps',['examples/apps/*.velt','examples/apps/*.ts','examples/apps/*.tsx']),('gold',['tests/golden/*.velt','tests/golden/*.ts','tests/golden/*.tsx'])]:
    if globs: paths=subprocess.check_output(['git','ls-tree','-r','--name-only','add43eeb4b','--',globs[0].split('/*')[0]],text=True).splitlines()
    else: paths=['packages/server-renderer/src/server/index.ts','check/core.ts','check/idle.tsx','check/page.tsx']
    for p in paths:
        if globs and not any(p.endswith(x.split('*')[1]) for x in globs):continue
        tasks.append((group,p))
tasks.sort(key=lambda pair: 0 if pair[0]=='kit' or 'field_arrow_' in pair[1] else 1 if pair[0]=='gold' else 2)
def check(s,cwd,p,log):
    env=dict(os.environ,VELT_HOME=str(B/(s+'-home')),VELT_STD=str(B/'base/std'),VELT_CACHE_WARM='off',VELT_PREBUILT_HOOKS='0',VELT_SEMA_THREADS='1')
    with log.open('wb') as f:
        r=subprocess.run(['timeout','-k','5','180',str(B/s/'velt'),'check',p],cwd=cwd,env=env,stdout=f,stderr=f,start_new_session=True)
    t=log.read_text(errors='replace')
    errors=[line.strip() for line in t.splitlines() if 'error:' in line]
    if any(x in t for x in ('ICE:', 'panicked at', 'velt debug-alloc:')) or r.returncode not in (0,1):return -1,errors
    return r.returncode,errors
def one(i):
    group,p=tasks[i]
    done=out/(str(i)+'.rc')
    if done.exists(): return done.read_text().split()[0]
    while (Path.home()/'velt-build/QUIET').exists() or shutil.disk_usage(out).free<7*1024**3: time.sleep(8)
    cwd=D/'page-kit' if group=='kit' else Path.cwd()
    h,hd=check('fixed',cwd,p,out/f'h{i}')
    tag='ok'
    if h!=0:
        b,bd=check('v4',cwd,p,out/f'b{i}')
        tag='fault' if min(b,h)<0 else 'new' if b==0 else 'changed' if bd!=hd else 'existing'
    done.write_text(f'{tag} {group} {p}\n')
    if tag not in ('ok','existing'):print(i,tag,group,p,flush=True)
    if i%500==0:print(i,time.ctime(),flush=True)
    return tag
print(collections.Counter(g for g,p in tasks),flush=True)
with concurrent.futures.ThreadPoolExecutor(4) as pool:
    result=list(pool.map(one,range(len(tasks))))
print(collections.Counter((g,r) for (g,p),r in zip(tasks,result)),flush=True)
