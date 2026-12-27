import subprocess as sp,os,re,sys,random,time,concurrent.futures as cf,json
C='RVDIR/w/errs'; G='RVDIR/w/rd/g'
R='RVDIR/px'
fs=sp.run(['git','ls-tree','-r','--name-only','refs/tmp/errs','tests/golden/lang/'],cwd='VELTDIR',capture_output=True,text=True).stdout.split()
fs=[f for f in fs if re.fullmatch(r'tests/golden/lang/\w+\.velt',f) and re.search('view|any|union|literal|field|kept|grow|late|record|proxy|round|const|extra|key|spread',f)]
random.seed(5); random.shuffle(fs); os.makedirs(G,exist_ok=True)
E0=dict(os.environ,VELT_STD='RVDIR/w/ul/std',VELT_SUPPORT_LIB=C+'/libvelt_support.a',VELT_UNITS_SAY='1',VELT_HOME='RVDIR/w/rd/home',VELT_BUILD_CACHE='RVDIR/w/rd/cache',VELT_UNITS_DISK='RVDIR/w/rd/units')
def rounds(p,units):
    e=dict(E0,VELT_UNITS=units)
    if units!='off': e['VELT_UNITS_MAKE']='1'
    e['VELT_SEMA_TIMINGS']='1'
    try: r=sp.run([C+'/velt','check',p],env=e,capture_output=True,text=True,errors='replace',timeout=60)
    except sp.TimeoutExpired: return None
    return r.stderr
def one(f):
    p=f'{G}/{os.path.basename(f)}'; open(p,'w').write(sp.run(['git','show','refs/tmp/errs:'+f],cwd='VELTDIR',capture_output=True,text=True).stdout)
    o=[]
    for u in ('off','2'):
        s=rounds(p,u) or ''; o.append(len(re.findall(r'^.*\bround\b.*$',s,re.M)))
    return os.path.basename(f),o
if __name__=='__main__':
    if sys.argv[1:]==['try']: p=G+'/t.velt'; open(p,'w').write(sp.run(['git','show','refs/tmp/errs:tests/golden/lang/any_object_field_deleted.velt'],cwd='VELTDIR',capture_output=True,text=True).stdout); print(rounds(p,'off')[-1500:]); print('=====',rounds(p,'2')[-1500:]); sys.exit()
    def one2(f):
        p=f'{G}/{os.path.basename(f)}'; open(p,'w').write(sp.run(['git','show','refs/tmp/errs:'+f],cwd='VELTDIR',capture_output=True,text=True).stdout); o={}
        for u in ('off','2'): o[u]=re.findall(r'round \d+ starts: (.*)',rounds(p,u) or '')
        return os.path.basename(f)[:-5],o
    t=time.time(); out=open('rd.txt','a')
    print(len(fs))
    with cf.ThreadPoolExecutor(2) as ex:
        it=iter(fs); live=set()
        while time.time()-t<float(sys.argv[1]):
            while len(live)<4:
                f=next(it,None)
                if f is None: break
                live.add(ex.submit(one2,f))
            if not live: break
            d,live=cf.wait(live,return_when=cf.FIRST_COMPLETED)
            for x in d:
                n,o=x.result(); w,u=len(o['off']),len(o['2'])
                if max(w,u)>1: out.write(json.dumps([w,u,n,o])+'\n'); out.flush()
    print('end',time.time()-t)
