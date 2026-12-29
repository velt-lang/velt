"""Linux/x86_64 GDB script. Observe first reads of an already checked, read-only unit in a private compiler run."""
import gdb
import os

def command(s):
    return gdb.execute(s, to_string=True)

def perms(lo, size, mode):
    command('set scheduler-locking on')
    try:
        gdb.set_convenience_variable('ok',gdb.parse_and_eval('(int) mprotect((void*)%d, %d, %d)'%(lo,size,mode)))
        assert int(gdb.convenience_variable('ok'))==0, 'page observation unavailable'
    finally:
        command('set scheduler-locking off')

def profile():
    command('set pagination off')
    command('set confirm off')
    command('set print thread-events off')
    command('set disable-randomization off')
    command('set language c')
    command('set environment VELT_SEMA_THREADS 1')
    command('set environment VELT_UNITS_SAY 1')
    command('set debuginfod enabled off')
    command("tbreak 'velt_sema::units::codec::unit::checksum'")
    result=command('run')
    print(result[-380:],flush=True)
    inf=gdb.selected_inferior()
    pagesize=os.sysconf('SC_PAGE_SIZE')
    assert pagesize==4096
    with open('/proc/%d/maps'%inf.pid) as maps:
        units=[x.strip() for x in maps if x.strip().endswith('.unit')]
    print(units,flush=True)
    assert len(units)==1
    region,rights,offset,_,_,name=units[0].split(None,5)
    assert rights in ('r--p','r--s') and int(offset,16)==0
    start,end=[int(x,16) for x in region.split('-')]
    length=os.stat(name).st_size
    assert end-start==(length+4095)//4096*4096
    assert int(gdb.parse_and_eval('$rdi'))==start+16
    assert int(gdb.parse_and_eval('$rsi'))==length-16
    print(command('finish')[-200:],flush=True)
    command('handle SIGSEGV stop nopass noprint')
    command('handle SIGSEGV stop nopass')
    perms(start,end-start,0)
    pages=set()
    while True:
        reply=command('continue')
        if not inf.pid:
            print(reply[-180:],flush=True)
            assert int(gdb.parse_and_eval('$_exitcode'))==0
            break
        addr=int(gdb.parse_and_eval('$_siginfo._sifields._sigfault.si_addr'))
        assert start<=addr<end,(hex(addr),reply[-300:])
        i=(addr-start)//4096
        assert i not in pages,(i,reply[-300:])
        pages.add(i)
        perms(start+i*4096,4096,1)
        if len(pages)%512==1: print('pages',len(pages),flush=True)
    for k in (4096,16384,65536):
        blocks={i*4096//k for i in pages}
        unused=set(range((length+k-1)//k))-blocks
        print(k,'blocks',len(blocks),'of',len(blocks)+len(unused),'unused bytes',sum(min(k,length-i*k) for i in unused))
    print('seen',','.join(str(p) for p in sorted(pages)))
    print('complete')
profile()
