"""speed.py <rounds> <sides> [filter]: bench/regex and regex-redux, --release: clock in turn, best and median; per printed row where the program prints times"""
import sys,os,subprocess,time,glob,statistics as st,shutil
D='@WORK@'; N=int(sys.argv[1]); SD=sys.argv[2].split(','); FL=sys.argv[3].split(',') if len(sys.argv)>3 else ['']; R='@TREES@/rf/bench/'; Z=glob.glob(D+'/zighome/cache/zig/*/*/zig')[0]; os.makedirs(D+'/sp',exist_ok=True)
V=lambda c:glob.glob(D+'/r060/*/bin/velt')[0] if c[0]=='0' else f"{D}/pk/{c if os.path.isdir(f'{D}/pk/{c}') else c[:-1]}/bin/veltc" 
B={os.path.basename(f)[:-5]:(f,[],None) for f in glob.glob(D+'/sp/ml/*.velt')} if os.environ.get('METHODS') else {os.path.basename(f)[:-5]:(f,[],None) for f in glob.glob(R+'regex/*.velt')}
if not os.environ.get('METHODS'): B['regex-redux']=(glob.glob(R+'benchmarks-game/regex-redux/*.velt')[0],[],D+'/sp/fasta.txt')
if not os.environ.get('METHODS'):
    c=B.pop('calls')[0]
    for m,n in (('exec',2000000),('match',2000000),('search',2000000),('matchG',400000),('matchAll',400000)): B['calls-'+m]=(c,[m,'180','issue','two',str(n)],None)
E=dict(PATH=os.environ['PATH'],VELT_ZIG=Z,VELT_CLANG=D+'/zigclang')
def bld(c,f,o):
    h=f'{D}/H/sp-{c}'; k=f"{D}/H/keep-{c}"
    if not os.path.isdir(h): shutil.copytree(k,h,symlinks=True) if os.path.isdir(k) else os.makedirs(h)
    e=dict(E,HOME=h); c[0]!='0' and e.pop('VELT_CLANG'); q=subprocess.run([V(c),'build','--release',f,'-o',o],capture_output=True,text=True,env=e); return q.returncode==0 or print(c,f,q.stderr[-300:])
if not os.path.exists(D+'/sp/fasta.txt'):
    bld('base',glob.glob(R+'benchmarks-game/fasta/*.velt')[0],D+'/sp/fasta'); open(D+'/sp/fasta.txt','wb').write(subprocess.run([D+'/sp/fasta','1000000'],capture_output=True).stdout)
for n,(f,a,i) in sorted(B.items()):
    if not any(x in n for x in FL): continue
    S=[c for c in SD if bld(c,f,f'{D}/sp/{n}.{c}')]; T={c:[] for c in S}; O={}
    for r in range(-1,N):
        for c in (S if r%2 else S[::-1]):
            b=time.perf_counter(); q=subprocess.run([f'{D}/sp/{n}.{c}',*a],stdin=open(i) if i else subprocess.DEVNULL,capture_output=True,env=dict(PATH='/usr/bin')); w=(time.perf_counter()-b)*1000; assert q.returncode==0,(n,c,q.stderr[-300:])
            O[c]=q.stdout; r>=0 and T[c].append(w)
    b=S[0]; print(f'{n:15}'+'  '.join(f"{c} {st.median(T[c]):.0f}/{min(T[c]):.0f} ({(st.median(T[c])/st.median(T[b])-1)*100:+.1f}/{(min(T[c])/min(T[b])-1)*100:+.1f}%)" for c in S),'same output' if len(set(O.values()))==1 else 'output differs (times?)',flush=True)
    open(f'{D}/sp/{n}.outs','w').write('\n'.join(c+'\n'+O[c].decode()[:2500] for c in S))
