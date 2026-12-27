# deletes test executables (no extension) older than N minutes in my own three build directories' deps
import os,sys,time
now=time.time(); m=float(sys.argv[1])*60; n=s=0
for d in ('/home/user/w/targetr/debug/deps','/home/user/w/targetp/debug/deps','/home/user/w/targets/debug/deps'):
    assert os.path.realpath(d)==d
    for e in os.scandir(d):
        if e.is_file(follow_symlinks=False) and '.' not in e.name and now-e.stat().st_mtime>m:
            s+=e.stat().st_size; n+=1; os.unlink(e.path)
print(n,'files',round(s/1e9,1),'GB')
