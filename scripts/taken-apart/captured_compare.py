# cmp.py <seed> [jobs]: base, head and Node; prints what differs
import subprocess,sys,os,glob,shutil,concurrent.futures as cf,collections
D='/home/user/r7718'; seed=sys.argv[1]; T=['main7748','p7718']
def one(f):
    n=os.path.basename(f)[:-5]; m=f'{D}/n/{n}.mts'; open(m,'w').write(open(f).read().replace('import { installOnWorkers } from "velt/task";','')); out={}
    r=subprocess.run(['node','--no-warnings','--experimental-transform-types','--import',D+'/shim.mjs',m],capture_output=True,text=True,timeout=60); out['node']=(r.returncode,r.stdout)
    if r.returncode: return n,out,r.stderr[-300:]
    err=''
    for t in T:
        w=f'{D}/w/{t}/{n}'; os.makedirs(w,exist_ok=True); shutil.copy(f,w+'/m.velt')
        e=dict(os.environ,VELT_STD=f'/home/user/wt/{t}/std',VELT_HOME=f'{D}/h/{t}',VELT_BUILD_CACHE=f'{D}/h/{t}/cache',VELT_DEBUG_ALLOC='1',VELT_PREBUILT_HOOKS='fill',VELT_ZIG=open('/home/user/zigpath').read().strip()); e.pop('VELT_UNITS',None)
        r=subprocess.run([f'/home/user/chain/{t}/velt','run','m.velt'],cwd=w,env=e,capture_output=True,text=True,timeout=120)
        ref='error' in r.stderr and r.stdout==''; al='debug-alloc' in r.stderr
        out[t]=('REFUSED' if ref else 'ALLOC' if al else 'rc%d'%r.returncode if r.returncode else 'ok' if r.stdout==out['node'][1] else 'WRONG',r.stdout); 
        if t=='p7718': err=r.stderr[:400]
    return n,out,err
os.makedirs(D+'/n',exist_ok=True); done={l.split()[1] for l in open(D+'/c'+seed+'_part.txt') if l.startswith('. ')} if os.path.exists(D+'/c'+seed+'_part.txt') else set(); fs=[f for f in sorted(glob.glob(f'{D}/g/s{seed}_*.velt')) if os.path.basename(f)[:-5] not in done]; C=collections.Counter(); show={}
with cf.ThreadPoolExecutor(int(sys.argv[2]) if len(sys.argv)>2 else 4) as ex:
    for n,o,err in ex.map(one,fs):
        k=(o['main7748'][0],o['p7718'][0]) if 'p7718' in o else ('node',o['node'][0]); C[k]+=1; print('.',n,k,flush=True); head=open(f'{D}/g/{n}.velt').readline().strip()
        show.setdefault(k,[]).append((n,head,o,err))
for k,v in C.most_common(): print(k,v)
for k,l in show.items():
    if k[0]=='node' or k[0]!=k[1] or k[0]=='WRONG' or 'ALLOC' in k or any(x.startswith('rc') for x in k):
        print('==',k); 
        for n,h,o,err in l[:20]: print('  ',n,h,[o[x][1].strip().replace(chr(10),' ') for x in o],err.split('\n')[0][:160] if k[1]=='REFUSED' or k[0]=='node' else '')
