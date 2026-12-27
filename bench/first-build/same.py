"""same.py <programs>: a program after an edit, its first build started from the warm-up's servers, against one built from nothing: byte for byte. And the passes of the first build without the start's interface tables (is one pass luck of their numbers?)"""
import sys,hashlib,struct,zlib; A=sys.argv[1:]; sys.argv=['x','0','hello','hello']; exec(open('/home/user/b/s2/step1.py').read().split("if __name__")[0])
if not os.path.isdir(WH):
    shutil.rmtree(H,ignore_errors=True); os.makedirs(H); q=subprocess.run([V,'cache','warm'],env=env(),capture_output=True,text=True); settle(); assert q.returncode==0,q.stderr[-900:]; os.rename(H,WH)
E0=env
def dig(p): return hashlib.sha256(open(f'{D}/out-{os.path.basename(p)}','rb').read()).hexdigest()[:16]
def recs(d):
    for i in glob.glob(d+'/*.idx'):
        x=open(i,'rb').read(); pk=i[:-3]+'pack'
        for j in range(0,len(x),56): yield i,pk,x[j:j+32],*struct.unpack('<QI',x[j+32:j+44])
def notables():
    for f in glob.glob(H+'/.velt/build-cache/v*/counted-start/large/*/*'):
        if '.' in os.path.basename(f): continue
        t=open(f,'rb').read()[16:].decode(); n=[('i'+str(int(l[1:])*7+1000) if re.fullmatch(r'i\d+',l) else l) for l in t.split('\n')]; cut=sum(bool(re.fullmatch(r'i\d+',l)) for l in t.split('\n')); b='\n'.join(n).encode()
        open(f,'wb').write(struct.pack('<QQ',len(b),zlib.crc32(b))+b); return cut
    d=glob.glob(H+'/.velt/build-cache/v*/counted-start')[0]; (i,pk,k,off,ln),=recs(d); t=open(pk,'rb').read()[off:off+ln].decode()
    n=[('i'+str(int(l[1:])*7+1000) if re.fullmatch(r'i\d+',l) else l) for l in t.split('\n')]; cut=sum(bool(re.fullmatch(r'i\d+',l)) for l in t.split('\n')); b='\n'.join(n).encode(); o=os.path.getsize(pk); open(pk,'ab').write(b); open(i,'ab').write(k+struct.pack('<QIQI',o,len(b),zlib.crc32(b),int(time.time()/60))); return cut
for p in A[0].split(','):
    SRC={p:open(f'{T}/examples/{p}.velt').read()}
    fresh(); _,o=build(p,'one',True); first=dig(p); size=os.path.getsize(f'{D}/out-{os.path.basename(p)}'); _,o2=build(p,'two',True); a=dig(p)
    env=lambda prof=False: dict(E0(prof),VELT_COUNTED_START='off')
    fresh(); _,o3=build(p,'one',True); cold=dig(p); csize=os.path.getsize(f'{D}/out-{os.path.basename(p)}'); env=E0; build(p,'two',True); b=dig(p)
    fresh(); cut=notables(); _,o4=build(p,'one',True)
    open(f'{D}/same-{os.path.basename(p)}.txt','w').write(o)
    print(f'{os.path.basename(p):13} first {passes(o)} from nothing {passes(o3)} | first the same bytes: {first==cold} size {csize} -> {size} | AFTER AN EDIT THE SAME BYTES: {a==b} ({a} {b}), its passes {passes(o2)} | with {cut} table numbers changed: {passes(o4)}',flush=True)
