import subprocess,glob,os
b={k:v for k,v in os.environ.items() if not k.startswith('VELT')}; b.update(VELT_ZIG=open('/home/user/b/zigpath').read().strip(),VELT_BUILD_CACHE='off',VELT_HOME='/home/user/b/lf/home')
new=('/home/user/b/velt_cc',dict(b,VELT_STD='/home/user/b/std_cc/std',VELT_SUPPORT_LIB='/home/user/b/libvelt_support_cc.a',VELT_CHANGES_CHECK='1'))
if not os.path.exists(new[1]['VELT_SUPPORT_LIB']): new[1]['VELT_SUPPORT_LIB']='/home/user/b/libvelt_support_vi.a'
old=('/home/user/b/velt_u0',dict(b,VELT_STD='/home/user/b/std_u/std',VELT_SUPPORT_LIB='/home/user/b/libvelt_support_u0.a'))
def r(V,c,f):
    x=subprocess.run([V[0],c,f],env=V[1],capture_output=True,text=True); return x.returncode,x.stdout,x.stderr
for f in sorted(glob.glob('/home/user/b/lf/cc/*.velt')):
    n=os.path.basename(f)[:-5]; a=r(new,'check',f); o=r(old,'check',f); x=subprocess.run(['node','--experimental-transform-types','--no-warnings',f[:-4]+'ts'],capture_output=True,text=True).stdout
    q=r(new,'run',f); p=r(old,'run',f)
    print(n,'check same' if a==o else ('CHECK',a,o),'| refused' if a[0] else '','| run same' if q[:2]==p[:2] else ('RUN',q,p),'| node same' if q[1]==x else ('NODE',q[1][-200:],q[2][-300:],x[-200:]))
