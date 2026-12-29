"""Linux x64 compiler final-link trial. Run in a new scratch directory with
PIE and non-PIE packages in a/ and b/ and a byte copy of a/ in c/. Set VELT_ZIG.
Run prep before a timed run. Wait for the machine to be idle for the clock.
'count' uses ICOUNT, which measures descendants including the linker.
"""
import csv,os,random,signal,subprocess,re,sys,time,statistics
from pathlib import Path
D=Path.cwd()
QUIET=Path(os.environ.get('QUIET_FILE', D/'QUIET'))
variants='acb'
startup_only=os.environ.get('STARTUP_ONLY')=='1'
cases=['direct','version','hello']
if not startup_only: cases.append('readFile')
for sub in ['work','logs','tmp',*['home'+k for k in variants]]:
    (D/sub).mkdir(exist_ok=True)
os.chdir(D/'work')
def setup(k):
    home=D/('home'+k)
    return dict(PATH='/usr/bin:/bin',HOME=str(home),VELT_HOME=str(home/'velt'),TMPDIR=str(D/'tmp'),LANG='C.UTF-8',VELT_ZIG=os.environ['VELT_ZIG'],VELT_LINKER='bundled')
def ready():
    if QUIET.exists(): raise SystemExit('quiet window')
def command(k,name,mark):
    p='veltc' if name=='direct' else 'velt'
    args=[str(D/k/'bin'/p)]
    if name in ('version','direct'):return args+['--version']
    if name=='warm':return args+['cache','warm']
    if name=='hello':return args+['check','hello.velt']
    if name=='readFile':
        Path('read.velt').write_text('import { readFile } from "velt/fs";\nconst text = await readFile("file.txt");\nconsole.log("'+mark+'"); console.log(text);\n')
        return args+['build','read.velt','-o','read.out']
    raise ValueError(name)
def call(k,name,mark,mode):
    ready()
    env=setup(k)
    cmd=command(k,name,mark)
    if mode=='proof': env.update(VELT_STD_OBJECT_STATS='1',VELT_UNITS_SAY='1')
    if mode=='count':cmd=[os.environ['ICOUNT'],*cmd]
    log=D/'logs'/f'{k}.{name}.{mode}.log'
    with log.open('wb') as out:
        start=time.perf_counter_ns()
        p=subprocess.Popen(cmd,env=env,stdout=out,stderr=out)
        _,result,ru=os.wait4(p.pid,0)
        end=time.perf_counter_ns()
        p.returncode=os.waitstatus_to_exitcode(result)
    txt=log.read_text(errors='replace')
    if result or any(m in txt for m in ['no warm-up','did not compile','the pinned zig','error:','ICE:','velt debug-alloc:']):
        raise RuntimeError((cmd,txt[-800:]))
    if mode=='proof' and name=='readFile':
        assert 'sched: object found' in txt and 'unit loaded from disk' in txt,txt[-800:]
        assert subprocess.check_output(['./read.out'],env=env,text=True)==mark+'\nhi\n'
    if name=='warm':assert 'warmed the build cache with 20 programs' in txt
    inst=''
    if mode=='count':
        inst=int(re.search(r'^icount (\d+) instructions$',txt,re.M)[1])
    return ((end-start)/1e6,(ru.ru_utime+ru.ru_stime)*1000,ru.ru_stime*1000,ru.ru_minflt,ru.ru_majflt,ru.ru_maxrss,inst)
def run(mode,n):
    rng=random.Random(4373)
    with (D/(mode+'.csv')).open('w') as f:
        writer=csv.writer(f)
        writer.writerow(['case','side','turn','load1','ms','cpu','sys','minor','major','rss','inst'])
        for name in cases:
            series={k:[] for k in variants}
            for i in range(-1,n):
                for k in rng.sample(variants,len(variants)):
                    mark=f'{mode}-{i+1:04d}-{k}'
                    load=os.getloadavg()[0]
                    vals=call(k,name,mark,mode)
                    if i>=0:
                        writer.writerow([name,k,i,load,*vals])
                        series[k].append(vals)
                        f.flush()
            for k,rows in series.items():
                print(name,k,*(round(statistics.median(col),3) for col in zip(*rows) if col[0]!=''),flush=True)
def prepare():
    Path('hello.velt').write_text('console.log("hello");\n')
    Path('file.txt').write_text('hi')
    for k in variants:
        call(k,'warm','', 'prep')
        for n in cases:
            call(k,n,'proof-'+k,'proof')
        print('warmed and verified',k,flush=True)
    versions=set()
    for k in variants:
        direct,launcher=[(D/'logs'/f'{k}.{n}.proof.log').read_bytes() for n in ('direct','version')]
        assert direct and direct==launcher
        if startup_only:
            direct=re.sub(rb'\([0-9a-f]{10} ',b'(',direct)
        versions.add(direct)
    assert len(versions)==1,versions
def dev(k):
    env=setup(k)
    env.update(VELT_DEV_VERIFY='1',VELT_DEV_WARM='1')
    def save(i):
        Path('pending').write_text('function n():number{return '+str(i)+';}\nasync function main(){let last=-1;while(true){const next=n();if(last!==next)console.log("mark "+next);last=next;await sleep(1);}}\n')
        os.replace('pending','main.velt')
    save(0)
    path=D/'logs'/f'{k}.dev.log'
    with path.open('w') as f:
        p=subprocess.Popen([D/k/'bin/veltc','dev','-v','main.velt'],env=env,stdin=subprocess.DEVNULL,stdout=f,stderr=f,start_new_session=True)
        try:
            for i in range(6):
                ready()
                if i:save(i)
                t=time.perf_counter()
                while 'mark '+str(i)+'\n' not in path.read_text():
                    if p.poll() is not None or time.perf_counter()-t>90:raise RuntimeError(path.read_text()[-900:])
                    time.sleep(.025)
        finally:
            assert p.pid>1
            if p.poll() is None:
                p.send_signal(signal.SIGINT)
                try:p.wait(6)
                except subprocess.TimeoutExpired:
                    os.killpg(p.pid,signal.SIGKILL)
                    p.wait()
    text=path.read_text()
    assert not any(m in text for m in ['ICE:', 'error:', 'velt debug-alloc:']),text[-900:]
    print(k,'dev 5 edits',flush=True)
if sys.argv[1]=='prep':prepare()
elif sys.argv[1]=='dev':
    for k in 'ab':dev(k)
else:run(sys.argv[1],int(sys.argv[2]))
