from pathlib import Path
import os,subprocess as sp,sys,shutil,re,signal,statistics
root = Path.cwd()
old = Path(os.environ['REFERENCE'])
def run(command,wd,out,deadline,**env):
    with open(wd/(out+'.out'),'wb') as stdout, open(wd/(out+'.err'),'wb') as stderr:
        p = sp.Popen(command, cwd=wd,stdout=stdout,stderr=stderr,env=dict(os.environ,**env),start_new_session=True)
        try:
            rc=p.wait(timeout=deadline)
        except sp.TimeoutExpired:
            if p.pid>1: os.killpg(p.pid,signal.SIGKILL)
            p.wait()
            raise
    err=(wd/(out+'.err')).read_text(errors='replace')
    if rc!=0 or any(x in err for x in ('pinned zig','debug build of the runtime','velt debug-alloc:', 'ICE:')):
        print(err[-2200:])
        raise RuntimeError((command,rc,wd))
    return (wd/(out+'.out')).read_bytes(), err
for prog in sys.argv[1:]:
    for backend in ['cranelift','llvm']:
        name=prog+'-'+backend
        src=root/'in'/(prog+'.velt')
        print(name)
        baseline=None
        ir=[]
        for side in ['0',os.getenv('TEST_MODE','1')]:
            wd=root/side
            wd.mkdir(exist_ok=True)
            env=dict(VELT_HOME=str(wd/('home-'+name)),VELT_RESULT_WORDS=side)
            cmd=[Path(os.environ['RUNTIME_DIR'])/'velt','build','--release','--backend',backend,src]
            if backend=='cranelift':
                vir=run([*cmd,'--emit=vir'],wd,name+'-vir',100,**env)[0]
                print(' ',side,'words',vir.count(b'$result.words'),[l[:140] for l in vir.splitlines() if b'_V1BM4size' in l][:1])
            run([*cmd,'-o',name],wd,name+'-build',300,**env)
            out,e=run([Path(os.environ['ICOUNT']),wd/name],wd,name+'-count',60,**env)
            assert out and (baseline is None or baseline==out),out[:80]
            baseline=out
            count=int(re.search(r'icount\s+(\d+)',e).group(1))
            ir.append(count)
            text=next(int(l.split()[1]) for l in sp.check_output(['size','-A',wd/name],text=True).splitlines() if l.startswith('.text '))
            print(' ',side,out[:32],count,text,(wd/name).stat().st_size)
            if prog=='plain':
                sp.run(['objcopy','-O','binary','-j','.text',wd/name,wd/(name+'.text')],check=True)
            if prog in ('w_castslot','w_anyslot','w_casthot'):
                if (old.parent/src.name).is_file():
                    assert (old.parent/src.name).read_bytes()==src.read_bytes()
                assert (old/(name+'-count.out')).read_bytes()==out
                for sym in ['_V1BM4size','velt_main']:
                    run(['objdump','-dr','-Mintel','--disassemble='+sym,wd/(name+'.o')],wd,name+'-'+sym,30)
        if prog=='plain':
            for ext in ['.text','']:
                print(ext or 'binary','equal',len({(root/s/(name+ext)).read_bytes() for s in ['0',side]})==1)
            assert (wd/(name+'.text')).read_bytes()==(root/'0'/(name+'.text')).read_bytes()
        print('  saved',ir[0]-ir[1])
