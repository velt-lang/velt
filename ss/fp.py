import os,re,subprocess,sys,shutil,tempfile,statistics as st
R='/home/user/b/std_u'; D='/home/user/b/ss'
P={'hw':D+'/hw.velt','wf':R+'/examples/wordfreq.velt','hello':R+'/examples/http_hello.velt'}
base={k:v for k,v in os.environ.items() if not k.startswith('VELT')}; base.update(VELT_STD=R+'/std',VELT_ZIG=open('/home/user/b/zigpath').read().strip(),VELT_SUPPORT_LIB='/home/user/b/libvelt_support_u0.a',VELT_UNITS='always')
def setup(V):
    d='/home/user/b/fp_'+os.path.basename(V); os.makedirs(d,exist_ok=True); return d
def build(V,n,i,vg=None):
    d=setup(V); s=open(P[n]).read(); t=f'{d}/{n}.velt' if n!='hello' else R+f'/examples/zz883_{os.path.basename(V)}.velt'; open(t,'w').write(f'// {i}\n'+s)
    a=[V,'build','-v',t,'-o',d+'/x']; 
    if vg: a=['valgrind','--tool=callgrind','--callgrind-out-file='+vg]+a
    r=subprocess.run(a,cwd=os.path.dirname(t),env=dict(base,VELT_BUILD_CACHE=d+'/c',VELT_HOME=d),capture_output=True,text=True); o=r.stderr+r.stdout; assert r.returncode==0,o[-300:]
    if n=='hello': os.remove(t)
    return o
if __name__=='__main__':
    V=sys.argv[1].split(','); N=int(sys.argv[2])
    for n in (sys.argv[3].split(',') if len(sys.argv)>3 else P):
        L={v:[] for v in V}; T={v:[] for v in V}
        for v in V: build(v,n,'a'); build(v,n,'b')
        for i in range(N):
            for v in V:
                o=build(v,n,i); L[v].append(float(re.search(r'velt: lower\s+([\d.]+)',o)[1])); T[v].append(float(re.search(r'velt: total\s+([\d.]+)',o)[1]))
        print(n,{os.path.basename(v):(round(st.median(L[v]),2),round(min(L[v]),2),round(st.median(T[v]),1)) for v in V},flush=True)
