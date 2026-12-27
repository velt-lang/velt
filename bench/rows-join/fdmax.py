"fdmax.py <home> <program or -> <args of velt..>: the most files any veltc of the command had open"
import subprocess,os,sys,time,glob
D='/home/user/b9'; e={'PATH':os.environ['PATH'],'HOME':sys.argv[1],'TMPDIR':D+'/tmp','VELT_NATIVE_FROM_SOURCE':'1','VELT_ZIG':glob.glob(D+'/zighome/cache/zig/*/*/zig')[0],**({'VELT_UNITS_PACKAGES':'1','GIT_CONFIG_GLOBAL':D+'/gitconfig-p'} if '+p' in sys.argv[1] else {})}
q=subprocess.Popen([D+'/pk/join/bin/velt']+sys.argv[3:],env=e,cwd=sys.argv[2],stdout=subprocess.DEVNULL,stderr=subprocess.PIPE,text=True); most=(0,);n=0;hi=0
while q.poll() is None:
    for x in os.listdir('/proc'):
        if not x.isdigit(): continue
        try:
            if os.readlink(f'/proc/{x}/exe')!=D+'/pk/join/bin/veltc': continue
            f=os.listdir(f'/proc/{x}/fd'); n+=1; hi=max(hi,max(map(int,f),default=0)); c=open(f'/proc/{x}/cmdline').read().replace('\0',' ')[-70:]
        except OSError: continue
        most=max(most,(len(f),c))
print('rc',q.returncode,'most open',most,'highest number',hi,'samples',n, q.stderr.read()[-160:] if q.returncode else '')
