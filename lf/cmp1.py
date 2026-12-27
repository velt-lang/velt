import sys; sys.argv=['x','none']; exec(open('/home/user/b/lf/lf.py').read())
import glob
for f in sorted(glob.glob('/home/user/b/lf/t/*.velt')):
    a=go(f,False); b=go(f,True); nd=subprocess.run(['node','--experimental-strip-types','--no-warnings',f[:-4]+'ts'],capture_output=True,text=True); 
    e=dict(base); x='/home/user/b/lf/t/x'; r=subprocess.run([V,'build',f,'-o',x],env=e,capture_output=True,text=True); o=subprocess.run([x],capture_output=True,text=True).stdout if r.returncode==0 else 'REFUSED '+a[3][:260]
    print(f'{os.path.basename(f):22}',a[0],b[0],'same' if a[2:]==b[2:] else 'OTHER',[x for x in a[1] if x in LATE],[x for x in b[1] if x in LATE]); 
    if o!=nd.stdout: print('   velt',o.strip()[:300].replace('\n',' | ')); print('   node',nd.stdout.strip()[:300].replace('\n',' | '), nd.stderr[:80])
