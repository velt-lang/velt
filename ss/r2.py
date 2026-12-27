exec(open('/home/user/b/ss/run.py').read().split("if __name__")[0])
def why(n,s):
    f=P[n]; f=f if f[0]=='/' else R+'/'+f; d=tempfile.mkdtemp(dir='/home/user/b/r10/f2'); e=dict(base,VELT_BUILD_CACHE=d+'/c',VELT_HOME=d,VELT_START_SETS=':'.join(f'{D}/{x}.set' for x in s))
    r=subprocess.run(['/home/user/b/velt_st','build','-v',f,'-o',d+'/x'],cwd=os.path.dirname(f),env=e,capture_output=True,text=True); t=r.stderr+r.stdout
    print('==',n,s)
    for l in t.split('\n'):
        if 'TRIAL' in l or 'changed an answer' in l or ('found:' in l and len(l)<1200): print('  ',l[:700])
import sys
for a in sys.argv[1:]:
    n,s=a.split('='); why(n,s.split('+'))
