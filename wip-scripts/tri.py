# tri.py <N> <programs,> [arms]: first --release build in a warmed home, and after an edit; arms: base (r17), A, B, old (0.6.0); interleaved; ms median (least); size stripped
import os,subprocess,sys,statistics as st,time,shutil,glob
D='/home/user/rp/tri'; N=int(sys.argv[1]); P=sys.argv[2].split(','); ARMS=(sys.argv[3] if len(sys.argv)>3 else 'base,A,B,old').split(',')
OLD=glob.glob('/home/user/dl/velt-0.6.0-x86_64-unknown-linux-gnu')[0]; NEW='/home/user/inst/r17'
base={k:v for k,v in os.environ.items() if not k.startswith('VELT')}; base['VELT_ZIG']=open('/home/user/zigpath').read().strip()
exe=lambda a:(OLD+'/bin/veltc' if os.path.exists(OLD+'/bin/veltc') else OLD+'/bin/velt') if a=='old' else NEW+'/bin/veltc'
def env(a,home):
    e=dict(base,VELT_HOME=home,VELT_BUILD_CACHE=home+'/cache',VELT_CACHE_WARM='off',VELT_BUILD_STAMP='off')
    if a in('A','B'): e['VELT_TRIAL']=a
    return e
def warm(a):
    h=f'{D}/{a}/warm'
    if not os.path.exists(h):
        os.makedirs(h)
        if a!='old':
            r=subprocess.run([exe(a),'cache','warm'],env=dict(env(a,h),VELT_CACHE_WARM='on'),capture_output=True,text=True); print('warm',a,r.returncode,(r.stdout+r.stderr)[-200:].replace('\n',' '),flush=True)
    return h
def build(a,w,h,stat=False):
    e=env(a,h)
    if stat: e['VELT_STD_OBJECT_STATS']='1'
    t=time.perf_counter(); r=subprocess.run([exe(a),'build','--release','m.velt','-o','x']+(['--timings'] if stat else []),cwd=w,env=e,capture_output=True,text=True); t=(time.perf_counter()-t)*1e3
    assert r.returncode==0,(a,w,r.stderr[-600:]); return t,r.stdout+r.stderr
for p in P:
    src=open(p if p.endswith('.velt') else f'/home/user/pay/p/{p}.velt').read(); n=os.path.basename(p).replace('.velt','')
    F={a:[] for a in ARMS}; E={a:[] for a in ARMS}
    for i in range(N):
        for k in range(len(ARMS)):
            a=ARMS[(i+k)%len(ARMS)]; h=f'{D}/{a}/home'; w=f'{D}/{a}/{n}'; shutil.rmtree(h,ignore_errors=True); shutil.copytree(warm(a),h,symlinks=True); os.makedirs(w,exist_ok=True)
            if not os.path.exists(w+'/data.txt'): shutil.copy('/home/user/pay/p/data.txt',w)
            open(w+'/m.velt','w').write(src); F[a].append(build(a,w,h)[0])
            open(w+'/m.velt','w').write(src+f'\nconsole.log("e{i}");\n'); E[a].append(build(a,w,h)[0])
    for a in ARMS:
        w=f'{D}/{a}/{n}'; shutil.rmtree(f'{D}/{a}/home'); shutil.copytree(warm(a),f'{D}/{a}/home',symlinks=True); open(w+'/m.velt','w').write(src); _,o=build(a,w,f'{D}/{a}/home',a!='old'); open(f'{D}/{a}.{n}.log','w').write(o)
        subprocess.run(['strip','-o',w+'/s',w+'/x']); out=subprocess.run([w+'/x'],cwd=w,capture_output=True,text=True)
        print(f"{n:12} {a:4} first {st.median(F[a]):5.0f} ({min(F[a]):5.0f}) edit {st.median(E[a]):5.0f} ({min(E[a]):5.0f}) size {os.path.getsize(w+'/s')} exit {out.returncode} out {hash(out.stdout)%99991 if False else out.stdout[:40]!r}",flush=True)
