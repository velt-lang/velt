# damaged units on disk, by the real compiler: each must be refused and the check be right; time set back
import os,random,subprocess as sp,sys,shutil,time,resource,collections
D='RVDIR/w/dmg'; os.makedirs(D,exist_ok=True); C='RVDIR/w/cwm'; P=D+'/p.velt'
open(P,'w').write('''async function f(n: number): Promise<string> { return [n, 2].map((x) => String(x)).join("-"); }
async function main() { const m = new Map<string, number>([["a", 1]]); m.forEach((v, k) => console.log(k, v)); console.log(await f(3), JSON.stringify({ a: [1, "b"] })); const e: string = 5; }
main();
''')
def run(U,make):
    e=dict(os.environ,VELT_UNITS='2',VELT_UNITS_MAKE=make,VELT_UNITS_SAY='1',VELT_UNITS_DISK=U,VELT_BUILD_CACHE='off',VELT_STD='RVDIR/px/std',VELT_SUPPORT_LIB=C+'/libvelt_support.a')
    lim=lambda: resource.setrlimit(resource.RLIMIT_AS,(6<<30,6<<30))
    t=time.time(); r=sp.run([C+'/velt','check',P],env=e,capture_output=True,text=True,errors='replace',timeout=120,preexec_fn=lim); return r,time.time()-t
G=D+'/good'; shutil.rmtree(G,ignore_errors=True); r,_=run(G,'1'); f=[x for x in os.listdir(G) if x.endswith('.unit')][0]
good=open(f'{G}/{f}','rb').read(); st=os.stat(f'{G}/{f}'); r,t0=run(G,'0'); want='\n'.join(l for l in r.stderr.split('\n') if not l.startswith('velt-units')); print('good:',r.returncode,round(t0,1),'s',[l for l in r.stderr.split('\n') if l.startswith('velt-units')][:1],repr(want[:120]))
random.seed(int(sys.argv[2])); N=int(sys.argv[1]); c=collections.Counter(); worst=0; bad=[]
U=D+'/u'; shutil.rmtree(U,ignore_errors=True); os.makedirs(U)
for i in range(N):
    b=bytearray(good); n=len(b); k=random.choice(['flip','many','cut','zero','big','swap','head','text']); at=random.randrange(16,n)
    if k=='flip': b[at]^=1<<random.randrange(8)
    if k=='many':
        for _ in range(300): b[random.randrange(16,n)]=random.randrange(256)
    if k=='cut': b=b[:at]
    if k=='zero': b[at:at+4096]=bytes(len(b[at:at+4096]))
    if k=='big': a=random.randrange(16,min(n-8,400000)); b[a:a+8]=b'\xff'*random.choice([4,8])+b''; 
    if k=='swap': a=random.randrange(16,n-9000); b[a:a+4096],b[a+4096:a+8192]=b[a+4096:a+8192],b[a:a+4096]
    if k=='head': a=random.randrange(8,3000); b[a]=random.randrange(256)
    if k=='text': b[at:at+64]=bytes(random.randrange(128,256) for _ in range(len(b[at:at+64])))
    if bytes(b)==good: c['same']+=1; continue
    p=f'{U}/{f}'; open(p,'wb').write(b); os.utime(p,ns=(st.st_atime_ns,st.st_mtime_ns))
    try: r,t=run(U,'0')
    except sp.TimeoutExpired: bad.append((i,k,'timeout')); continue
    said=[l for l in r.stderr.split('\n') if l.startswith('velt-units')]; got='\n'.join(l for l in r.stderr.split('\n') if not l.startswith('velt-units'))
    worst=max(worst,t); ok=got==want and not any('loaded' in l for l in said); c[(k,'right' if ok else 'WRONG')]+=1
    if not ok: bad.append((i,k,r.returncode,said[:1],got[:300]))
print(dict(c)); print('slowest',round(worst,1)); print('bad',len(bad)); [print(x) for x in bad[:6]]
