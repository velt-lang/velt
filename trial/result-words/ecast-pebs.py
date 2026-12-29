"""Linux x86-64, profile the child only, userspace only. Run after ecast.py."""
import os,ctypes,signal,subprocess as sp,mmap,struct,time,random,statistics,re,sys,json
from pathlib import Path
from collections import Counter
libc=ctypes.CDLL(None,use_errno=True)
pagesize=mmap.PAGESIZE
def expire(*args):raise TimeoutError
signal.signal(signal.SIGALRM,expire)
def record(exe,expected,cfg,precision,period):
    rd,wr=os.pipe()
    pid=os.fork()
    if pid==0:
        os.setsid()
        os.close(wr)
        if not os.read(rd,1): os._exit(1)
        os.close(rd)
        os.dup2(os.open('one.out',os.O_CREAT|os.O_TRUNC|os.O_WRONLY,0o600),1)
        os.execv(str(exe),[str(exe)])
    assert pid>1
    os.close(rd)
    attr=ctypes.create_string_buffer(128)
    flags=1|(1<<5)|(1<<6)|(1<<8)|(1<<12)|(precision<<15)
    struct.pack_into('IIQQQQQ',attr,0,0,128,cfg,period,1,1|2,flags)
    fd=libc.syscall(298,ctypes.byref(attr),pid,-1,-1,8)
    if fd<0:
        err=ctypes.get_errno()
        os.close(wr)
        os.waitpid(pid,0)
        raise OSError(err,os.strerror(err))
    ring=mmap.mmap(fd,pagesize*129,flags=mmap.MAP_SHARED,prot=mmap.PROT_READ|mmap.PROT_WRITE)
    os.write(wr,b'1')
    os.close(wr)
    signal.alarm(12)
    try: _,status,ru=os.wait4(pid,0)
    except TimeoutError:
        os.killpg(pid,signal.SIGKILL)
        os.waitpid(pid,0)
        raise
    finally:signal.alarm(0)
    assert status==0 and Path('one.out').read_bytes()==expected
    count,enabled,running=struct.unpack('QQQ',os.read(fd,24))
    assert running and enabled==running,(enabled,running)
    head=struct.unpack_from('Q',ring,1024)[0]
    assert head<128*pagesize
    data=ring[pagesize:pagesize+head]
    ring.close()
    os.close(fd)
    pos=0
    ips=Counter()
    mapping=None
    exact=0
    while pos<len(data):
        kind,misc,length=struct.unpack_from('IHH',data,pos)
        assert length and kind!=2
        if kind==1:
            _,_,start,size,off=struct.unpack_from('IIQQQ',data,pos+8)
            path=data[pos+40:pos+length].split(b'\0')[0]
            if path==bytes(exe):mapping=(start,size,off)
        if kind==9:
            ip,=struct.unpack_from('Q',data,pos+8)
            if mapping and mapping[0]<=ip<mapping[0]+mapping[1]:
                ips[ip-mapping[0]+mapping[2]]+=1
                exact+=bool(misc&(1<<14))
            else:ips[-1]+=1
        pos+=length
    assert mapping and ips
    return count,ru.ru_utime*1000,ips,exact
def code(side,name):
    f=Path(side,name)
    elf=sp.check_output(['readelf','-WS',f],text=True)
    addr,offset=[int(x,16) for x in re.search(r'\.text\s+PROGBITS\s+(\w+)\s+(\w+)',elf).groups()]
    syms={}
    for line in Path(str(f)+'.map').read_text().splitlines():
        p=line.split()
        if p and p[-1] in ('_V1CM4size','_V1BM4size','velt_main'):
            syms[p[-1]]=(int(p[0],16),int(p[2],16))
    assert len(syms)==3
    listing=sp.check_output(['objdump','--no-show-raw-insn','-d','-Mintel',f],text=True)
    asm={int(pc,16):line for pc,line in re.findall(r'^\s*([0-9a-f]+):\s+([^\n]+)',listing,re.M)}
    return offset-addr,asm,syms
name=os.getenv('PROGRAM','w_castslot-cranelift')
rng=random.Random(8261)
cfg=int(os.getenv("EVENT","0"))
precision=int(os.getenv('PRECISE','2'))
period=int(os.getenv("PERIOD","700001"))
turns=int(sys.argv[1])
expected=Path('old',name+'-count.out').read_bytes()
for side in ('old','new'): assert expected==Path(side,name+'-count.out').read_bytes()
values={s:[] for s in ('old','new')}
for turn in range(turns):
    for side in (['old','new'] if turn%2 else ['new','old']):
        if (Path.home()/'velt-build/QUIET').exists():raise RuntimeError('quiet')
        data=record(Path(side,name).resolve(),expected,cfg,precision,period+rng.randrange(100003))
        values[side].append(data)
for side,rows in values.items():
    start,asm,syms=code(side,name)
    hits=sum((x[2] for x in rows),Counter())
    ms=statistics.median(x[1] for x in rows)
    events=statistics.median(x[0] for x in rows)
    print(side,'median events',events,'user ms',round(ms,2),'samples',hits.total(),'exact',sum(x[3] for x in rows))
    with open(f'{side}-{name}-{cfg}-{precision}.annotated','w') as notes:
        for sym,(pos,length) in syms.items():
            n=sum(times for off,times in hits.items() if pos<=off-start<pos+length)
            print(sym, '%.2f%% %.1f M'%(100*n/hits.total(),events*n/hits.total()/1e6))
            for pc,line in asm.items():
                if pos<=pc<pos+length and hits[pc+start]:
                    print('%6.2f%% %s+%04x %s'%(100*hits[pc+start]/hits.total(),sym,pc-pos,line),file=notes)
    for ip,n in hits.most_common(26):
        pc=ip-start
        print('%6.2f%% %06x %s'%(100*n/hits.total(),pc,asm.get(pc,'other')))
    Path(f'{side}-{name}-{cfg}-{precision}.json').write_text(json.dumps([start,rows]))
