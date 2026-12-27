import os,re,subprocess,tempfile,shutil,sys,statistics
R='/home/user/branches/sw2'; D='/home/user/b/ss'
P={'hello':'examples/http_hello.velt','chat':'examples/apps/chat/src/main.velt','ssr':'examples/apps/ssr-blog/src/main.velt','hw':D+'/hw.velt','wf':'examples/wordfreq.velt'}
base=dict(os.environ,VELT_STD=R+'/std',VELT_ZIG=open('/home/user/b/zigpath').read().strip(),VELT_SUPPORT_LIB='/home/user/b/libvelt_support_rA.a',VELT_BUILD_STAMP='off'); base.pop('VELT_LOWER_PROFILE',None)
C={'r0':('/home/user/b/velt_r0',{}),'rA':('/home/user/b/velt_rA',{}),'rec':('/home/user/b/velt_rA',{'VELT_TRIAL_RECORD':'1'})}
def run(n,k,extra={},vg=False,d=None):
    f=P[n]; f=f if f[0]=='/' else R+'/'+f; V,e=C[k]
    for q in ('counted','fn','cl'):
        for x in subprocess.run(['find',d+'/c','-maxdepth','3','-name',q],capture_output=True,text=True).stdout.split(): shutil.rmtree(x)
    a=[V,'build','-v',f,'-o',d+'/x']
    if vg: a=['valgrind','--tool=cachegrind','--cache-sim=no','--cachegrind-out-file=/dev/null']+a
    r=subprocess.run(a,cwd=os.path.dirname(f),env=dict(base,VELT_BUILD_CACHE=d+'/c',VELT_HOME=d,**e,**extra),capture_output=True,text=True); t=r.stderr+r.stdout; assert r.returncode==0,t[-300:]
    return t
for n in P:
    ds={k:tempfile.mkdtemp(dir='/home/user/b/r10/f2') for k in ('r0','rA')}; ds['rec']=ds['rA']
    for k in ('r0','rA'): run(n,k,d=ds[k])
    L={k:[] for k in C}; T={k:[] for k in C}
    for i in range(9):
        for k in C:
            t=run(n,k,d=ds[k]); L[k].append(float(re.search(r'velt: lower\s+([\d.]+)',t)[1])); T[k].append(float(re.search(r'velt: total\s+([\d.]+)',t)[1]))
    I={k:int(re.search(r'I\s+refs:\s+([\d,]+)',run(n,k,vg=True,d=ds[k]))[1].replace(',',''))/1e6 for k in C}
    a=re.findall(r'velt-trial: (.*)',run(n,'rec',{'VELT_TRIAL_ASK':'1'},d=ds['rec'])); K=re.findall(r'velt-trial:   (.*)',run(n,'rec',{'VELT_TRIAL_ASK':'1','VELT_TRIAL_KINDS':'1'},d=ds['rec']))
    m=statistics.median
    print(n,*(f'| {k} lower {m(L[k]):.0f} total {m(T[k]):.0f} ms {I[k]:.0f} M' for k in C),f"| rec vs rA {100*(I['rec']/I['rA']-1):+.1f}% instr {100*(m(T['rec'])/m(T['rA'])-1):+.1f}% ms; vs r0 {100*(I['rec']/I['r0']-1):+.1f}%"); print('   ',a[-1]); print('   ','; '.join(K[:14]),flush=True)
    for d in set(ds.values()): shutil.rmtree(d)
