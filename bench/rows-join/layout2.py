"""layout.py <name> <compiler dir> <tree>: a compiler laid out as scripts/package.sh does, with 0.6.0's lld and kit"""
import sys,os,shutil,subprocess,glob
D='/home/user/b9'; name,comp,tree=sys.argv[1:]; R=D+'/r060/velt-0.6.0-x86_64-unknown-linux-gnu'; o=f'{D}/pk/{name}'
assert not os.path.exists(o); H='x86_64-unknown-linux-gnu'
for d in ('bin','lib/targets','share'): os.makedirs(f'{o}/{d}')
shutil.copy2(f'{comp}/velt',o+'/bin/veltc'); shutil.copy2(f'{comp}/libvelt_support.a',o+'/lib/')
shutil.copytree(R+'/lib/velt',o+'/lib/velt'); shutil.copytree(f'{R}/lib/targets/{H}',f'{o}/lib/targets/{H}'); shutil.copy2(R+'/lib/targets/PACKS.sha256',o+'/lib/targets/')
w=o+'/share/velt/warm'; os.makedirs(w); shutil.copytree(tree+'/share/velt/warm/server',w+'/server') if os.path.isdir(tree+'/share/velt/warm/server') else None
for l in ('programs.txt','all.txt'):
    if not os.path.exists(tree+'/share/velt/warm/'+l): continue
    for p in open(tree+'/share/velt/warm/'+l).read().split('\n'):
        if p.strip() and not p.startswith('#'): shutil.copy2(tree+'/share/velt/warm/'+p.strip(),w); open(w+'/'+l,'a').write(os.path.basename(p.strip())+'\n')
[shutil.copytree(tree+'/share/velt/'+x,o+'/share/velt/'+x) for x in ('templates','playground')]; os.makedirs(o+'/packages/http-server'); shutil.copytree(tree+'/packages/http-server/src',o+'/packages/http-server/src'); shutil.copy2(tree+'/packages/http-server/package.velt',o+'/packages/http-server/')
shutil.copytree(tree+'/std',o+'/std',ignore=shutil.ignore_patterns('*.test.velt'))
e={k:v for k,v in os.environ.items() if not k.startswith('VELT_') or k=='VELT_ZIG'}; e['VELT_BUILD_CACHE']='off'
for what,to in (('hooks','hooks'),('generator-host','generate-host'),('std-snapshot','std-snapshot'),('std-unit','std-unit')):
    q=subprocess.run([o+'/bin/veltc','cache',what,'--out',f'{o}/lib/{to}'],env=e,capture_output=True,text=True); print(name,what,q.returncode,q.stderr[-400:] if q.returncode else '',flush=True)
e['VELT_BUILD_CACHE']=f'{D}/pk/{name}-cache0'; q=subprocess.run([o+'/bin/veltc','build','--release',tree+'/packages/velt-cli/src/main.velt','-o',o+'/bin/velt'],env=e,capture_output=True,text=True); print(name,'cli',q.returncode,q.stderr[-300:],flush=True)
