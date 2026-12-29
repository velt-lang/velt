"""Compare par::map modes of one trial compiler, including the cost of starting threads.

Run from the trial directory with ROOT, REPO, SERVICE, WORK and VELT_ZIG set.
'prep' warms, checks prebuilt objects and records actual pass weights outside the clock.
'run N' and 'check N' report individual turns. 'dev' checks 30 successive body edits.
"""
import csv, hashlib, os, random, re, signal, statistics, subprocess, sys, time
from pathlib import Path
w, root, src = (Path(os.environ[k]).resolve() for k in ('WORK','ROOT','REPO'))
w.mkdir(exist_ok=True)
os.chdir(w)
for name in ['home','tmp','service']: Path(name).mkdir(exist_ok=True)
small=src/'bench/build/programs/small'
programs={'readFile':small/'read_file.velt','regex':small/'regex.velt','order':src/'tests/golden/std/promise_combinators_order.velt',
          'hello':small/'hello.velt','wordfreq':src/'examples/wordfreq.velt','service':Path(os.environ['SERVICE'])/'main.velt'}
opts={'base':{},'copy':{},'min':{'TRIAL_MIN':os.environ.get('WEIGHT','150000')},'pool':{'TRIAL_POOL':'1'}}
def env(mode='base',**more):
    return dict(PATH='/usr/bin:/bin',HOME=str(w/'home'),LANG='C.UTF-8',TMPDIR=str(w/'tmp'),
                VELT_HOME=str(w/'home/velt'),VELT_LINKER='bundled',VELT_ZIG=os.environ['VELT_ZIG'],
                **opts[mode],**more)
def ok():
    assert not (w.parent.parent.parent/'QUIET').exists(), 'clock held'
    assert int(re.search(r'MemAvailable:\s+(\d+)',Path('/proc/meminfo').read_text())[1])>5*1024*1024
def cli(*args):
    return [str(root/'bin/velt'), *args]
def write(name,mark):
    dest=Path('service/main.velt' if name=='service' else name+'.velt')
    text=programs[name].read_text()
    dest.write_text(f'console.log("{mark}");\n'+text)
    return dest
def launch(cmd, log, mode='base',**more):
    ok()
    with open(log,'w') as f:
        start=time.perf_counter()
        p=subprocess.Popen(cmd,env=env(mode,**more),stdout=f,stderr=f)
        _,status,ru=os.wait4(p.pid,0)
        ms=1000*(time.perf_counter()-start)
        p.returncode=os.waitstatus_to_exitcode(status)
    if status:
        print(cmd,Path(log).read_text()[-1700:],flush=True)
        sys.exit(1)
    return (ms,1000*ru.ru_utime,1000*ru.ru_stime,ru.ru_maxrss/1024,ru.ru_minflt)
def call(name,mark,mode,log,check=False,flags=(),**more):
    path=write(name,mark)
    args=['check',str(path)] if check or name=='service' else ['build',str(path),'-o',name+'.out']
    return launch(cli(*args,*flags),log,mode,**more)
def prep():
    for path in programs['service'].parent.glob('*.velt'):
        (w/'service'/path.name).write_bytes(path.read_bytes())
    launch(cli('cache','warm'),'warm.log')
    assert 'no warm-up' not in Path('warm.log').read_text()
    print('warm', Path('warm.log').read_text()[-400:],flush=True)
    for name in programs:
        log=Path(name+'.log')
        call(name,'stats','base',log,flags=['-v'],VELT_UNITS_SAY='1',VELT_STD_OBJECT_STATS='1',TRIAL_TRACE='1')
        text=log.read_text()
        assert 'pinned zig' not in text
        if name=='readFile': assert re.search(r'(?:sched|program_thread): object found', text)
        weights=re.findall(r'trial-map items=(\d+) weight=(\d+) us=(\d+)',text)
        print(name,weights,flush=True)
        for side in ['min','pool','base']:
            report=Path(name+'-'+side+'.log')
            args=cli('check',name+'.velt','-v') if name=='service' else cli('build',name+'.velt','-o',name+'.out','-v')
            if name=='service':args[2]='service/main.velt'
            write(name,side+'control')
            args=[os.environ.get('STRACE','/usr/bin/strace'),'-f','-qq','-e','trace=clone,clone3','-o',name+'-'+side+'.clone',*args]
            launch(args,report,side,VELT_SEMA_TIMINGS='1',VELT_UNITS_SAY='1')
def clock(check,turns):
    rng=random.Random(825)
    out=os.environ.get('OUT','check' if check else 'run')
    with open(out+'.csv','w') as f:
        put=csv.writer(f)
        put.writerow(('program','turn','side','ms','usr','sys','rss','faults','load'))
        for name in os.environ.get('ONLY',','.join(programs)).split(','):
            data={s:[] for s in os.environ.get('SIDES','base,copy,min,pool').split(',')}
            for i in range(-1,turns):
                for s in rng.sample(list(data),len(data)):
                    load=os.getloadavg()[0]
                    vals=call(name,str(time.time_ns()),s,'last.log',check)
                    if i>=0:
                        put.writerow([name,i,s,*vals,load])
                        f.flush()
                        data[s].append(vals)
            for s,rows in data.items():
                print(name,s,round(min(x[0] for x in rows),2),*[round(statistics.median(col),2) for col in zip(*rows)],flush=True)
def dev():
    for mode in ('base','min','pool'):
        ok()
        def save(i):
            body=('function n():number{return ' + ('1 + ' if i%2 else '') + str(i*2)+';}\n'
                  'async function main(){let last=-1;while(true){const next=n();'
                  'if(last!==next)console.log("mark "+next);last=next;await sleep(1);}}\n')
            Path('pending').write_text(body)
            os.replace('pending','main.velt')
        save(0)
        path=Path('dev-'+mode+'.log')
        stats=[]
        with path.open('w') as f:
            p=subprocess.Popen(cli('dev','-v','main.velt'),env=env(mode,VELT_DEV_VERIFY='1',
                VELT_DEV_WARM='1',VELT_PREBUILT_HOOKS='0'),stdin=subprocess.DEVNULL,
                stdout=f,stderr=f,start_new_session=True)
            try:
                for i in range(31):
                    ok()
                    t=time.perf_counter()
                    if i: save(i)
                    while ('mark '+str(i*2+i%2)+'\n') not in path.read_text():
                        if p.poll() is not None or time.perf_counter()-t>90:
                            raise RuntimeError(path.read_text()[-1600:])
                        time.sleep(.005)
                    wait=1000*(time.perf_counter()-t)
                    rss=threads=0
                    for pid in [str(p.pid)]+Path(f'/proc/{p.pid}/task/{p.pid}/children').read_text().split():
                        try:
                            proc=Path(f'/proc/{pid}/status').read_text()
                            rss+=int(re.search(r'VmRSS:\s*(\d+)',proc)[1])
                            threads+=int(re.search(r'Threads:\s*(\d+)',proc)[1])
                        except (FileNotFoundError,TypeError): pass
                    stats.append((i,wait,rss/1024,threads))
            finally:
                assert p.pid>1
                if p.poll() is None:
                    p.send_signal(signal.SIGINT)
                    try:p.wait(6)
                    except subprocess.TimeoutExpired:
                        os.killpg(p.pid,signal.SIGKILL)
                        p.wait()
        text=path.read_text()
        assert not any(w in text for w in ('is not the cold one','panicked','error:','internal compiler error')), text[-1200:]
        with open('dev-'+mode+'.csv','w') as log:csv.writer(log).writerows(stats)
        print(mode, 'dev ms',round(statistics.median(r[1] for r in stats[1:]),2),
              'RSS first last max',stats[0][2],stats[-1][2],max(r[2] for r in stats),
              'threads first last',stats[0][3],stats[-1][3],flush=True)
if __name__=='__main__':
    if sys.argv[1]=='dev':dev()
    if sys.argv[1]=='prep':prep()
    elif sys.argv[1] in ('check','run'):clock(sys.argv[1]=='check',int(sys.argv[2]))
