import json,subprocess,os,sys
exe,std,D=sys.argv[1:4]; bad=0
for k,s,o in json.load(open('ways.json')):
    open(D+'/w.velt','w').write(s+'\n')
    p=subprocess.run([exe,'run','w.velt'],cwd=D,capture_output=True,text=True,env=dict(os.environ,VELT_ZIG=open('/home/user/w/zigpath').read().strip(),VELT_HOME='/home/user/w/fbd/home',VELT_STD=std,VELT_BUILD_CACHE='/home/user/w/anyr/cache-'+os.path.basename(os.path.dirname(exe))))
    if p.stdout!=o: bad+=1; print('##',k,'\nNODE',o,'VELT',p.stdout,p.stderr[:600])
print('bad',bad)
