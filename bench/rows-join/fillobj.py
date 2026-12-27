"""fillobj.py fill|stats: homes with release objects of std made by OTHER programs (other/*.velt); then, untimed, what each program links from them"""
import sys,os,glob; WHAT=sys.argv[1]; s=open('/home/user/b9/first6.py').read(); i=s.index("for p in os.environ.get("); sys.argv=['x','0']; exec(s[:i])
J=W+'/keep-377482-j2'
for c in L:
    if os.path.exists(W+'/home'): k+=1; os.rename(W+'/home',f'{W}/s-{stamp}-{k}')
    kp=f'{W}/keep-377482-{c}'
    if WHAT=='fill':
        shutil.copytree(J,W+'/home',symlinks=True); b=time.time()
        for o in ('hello','wordfreq','readfile','regex'):
            q=subprocess.run([SIDES[c],'build','--release',f'{D}/other/{o}.velt','-o',f'{D}/tmp/oth-{c}-{o}'],env=dict(env(c,''),VELT_STD_OBJECT_FILL='1',VELT_STD_OBJECT_STATS='1'),capture_output=True,text=True); assert q.returncode==0,(c,o,q.stderr[-1500:])
            r=subprocess.run([f'{D}/tmp/oth-{c}-{o}'],cwd=D+'/T/j2/examples',capture_output=True,text=True); print(c,'filled by',o,'rc',q.returncode,'ran',r.returncode,repr(r.stdout[:60]))
        settle(); n=sum(len(f) for _,_,f in os.walk(W+'/home')); print(c,f'filled in {time.time()-b:.1f} s, {n} files',subprocess.run(['du','-sm','--apparent-size',W+'/home'],capture_output=True,text=True).stdout.split()[0],'MB'); os.rename(W+'/home',kp)
    else:
        for p in ('hello','wordfreq','readfile','regex'):
            shutil.copytree(kp,W+'/home',symlinks=True)
            q=subprocess.run([SIDES[c],'build','--release',f'{tree(c)}/{P[p][0]}','-o',f'{D}/tmp/st-{c}-{p}'],env=env(c,p,True),capture_output=True,text=True); k+=1; os.rename(W+'/home',f'{W}/s-{stamp}-{k}'); open(f'{D}/out/stats-{c}-{p}.txt','w').write(q.stderr)
            print(c,p,'rc',q.returncode,'links',sum('std cache: links' in x for x in q.stderr.splitlines()),'|',' / '.join(x[5:] for x in q.stderr.splitlines() if 'std cache' in x and 'links' not in x)[:500])
