# race2.py <rounds> <kit a> <kit b>: a project whose packages aren't installed yet, two compilers at once, one home
import subprocess,os,shutil,glob,sys,collections
D='/home/user/b9'; n=int(sys.argv[1]); ks=sys.argv[2:4]; T=D+'/tmp/race'; P=D+'/T/j2/examples'; J=P+'/target/velt/install-x86_64-unknown-linux-gnu.json'; h=D+'/coldh/vir-tl0'
C=collections.Counter()
for r in range(n):
    if os.path.exists(J): os.remove(J)
    e={'HOME':h,'PATH':os.environ['PATH'],'TMPDIR':T,'VELT_ZIG':glob.glob(D+'/zighome/cache/zig/*/*/zig')[0]}
    ps=[(k,subprocess.Popen([f'{D}/pk/{k}/bin/veltc','check','http_hello.velt'],cwd=P,env=e,stdout=subprocess.PIPE,stderr=subprocess.STDOUT)) for k in ks]
    for k,p in ps:
        o=p.communicate()[0].decode(errors='replace'); C[p.returncode, (o[-420:] if p.returncode else '')]+=1
for (rc,o),c in C.most_common(): print(c,'x exit',rc,o)
print('RACE2 END')
