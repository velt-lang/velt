"""layout.py <name> <compiler dir> <tree>: a compiler laid out as scripts/package.sh does, with 0.6.0's lld and kit"""
import sys,os,shutil,subprocess
S,D=os.environ['S'],__import__('os').environ['B']+'/meas'; name,comp,tree=sys.argv[1:]; H='x86_64-unknown-linux-gnu'; R=S+f'/v060/velt-0.6.0-{H}'; o=f'{D}/pk/{name}'
assert not os.path.exists(o)
for d in ('bin','lib/targets','share/velt/warm'): os.makedirs(f'{o}/{d}')
shutil.copy2(f'{comp}/velt',o+'/bin/veltc'); shutil.copy2(f'{comp}/libvelt_support.a',o+'/lib/')
shutil.copytree(R+'/lib/velt',o+'/lib/velt'); shutil.copytree(f'{R}/lib/targets/{H}',f'{o}/lib/targets/{H}'); shutil.copy2(R+'/lib/targets/PACKS.sha256',o+'/lib/targets/')
for d in ('templates','playground'): shutil.copytree(f'{tree}/share/velt/{d}',f'{o}/share/velt/{d}')
for p in [l.strip() for l in open(tree+'/share/velt/warm/programs.txt') if l.strip() and l[0]!='#']: shutil.copy2(f'{tree}/share/velt/warm/{p}',o+'/share/velt/warm/')
open(o+'/share/velt/warm/programs.txt','w').writelines(os.path.basename(l) for l in open(tree+'/share/velt/warm/programs.txt') if l.strip() and l[0]!='#')
shutil.copytree(tree+'/std',o+'/std',ignore=shutil.ignore_patterns('*.test.velt'))
print(open(o+f'/lib/targets/{H}/kit.stamp').read())
