import subprocess as sp,sys,os,glob,shutil
W='RVDIR/w/rx'; C=sys.argv[1]; only=sys.argv[2:]
def go(cmd,env={},cwd=W):
    try: r=sp.run(cmd,cwd=cwd,env=dict(os.environ,**env),capture_output=True,text=True,errors='replace',timeout=150)
    except sp.TimeoutExpired: return 'TIMEOUT',9,''
    return r.stdout,r.returncode,r.stderr
for f in sorted(glob.glob(W+'/p/*.ts')):
    n=os.path.basename(f)[:-3]
    if only and n not in only: continue
    d=f'{W}/d/{n}'; os.makedirs(d,exist_ok=True); shutil.copy(f,d+'/main.velt'); shutil.copy(f,d+'/main.ts')
    N=go(['node','--no-warnings','--experimental-transform-types','main.ts'],cwd=d); r=[]
    for name,env in (('whole',dict(VELT_UNITS='off')),('unit',dict(VELT_UNITS='2',VELT_UNITS_MAKE='1',VELT_UNITS_DISK=W+'/units'))):
        o=go([C+'/velt','run','main.velt'],dict(env,VELT_STD=C+'/std',VELT_SUPPORT_LIB=C+'/libvelt_support.a',VELT_BUILD_CACHE=W+'/cache',VELT_DEBUG_ALLOC='1'),d)
        e='\n'.join(l for l in o[2].split('\n') if not l.startswith('velt-units')); r.append((o[0],o[1],e))
    st=['ok' if x[0]==N[0] else 'DIFF' for x in r]; print(n,st,'same' if r[0]==r[1] else 'WHOLE!=UNIT',flush=True)
    if 'DIFF' in st or r[0]!=r[1]:
        a,b=N[0].split('\n'),r[0][0].split('\n')
        print('   node/whole:',[(x,y) for x,y in zip(a+['']*9,b+['']*9) if x!=y][:4],r[0][1],r[0][2][:300].replace('\n','|'))
        if r[0]!=r[1]: print('   unit:',r[1][0][:200].replace('\n','|'),r[1][1],r[1][2][:300].replace('\n','|'))
