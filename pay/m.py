# m.py <install> <N> <modes,comma> [programs]: edit builds and checks by the clock, interleaved; ms (median) + std bodies said
import os,re,subprocess,sys,glob,statistics as st,time,shutil
D='/home/user/b/pay'; T=sys.argv[1]; N=int(sys.argv[2]); M=sys.argv[3].split(','); P=sys.argv[4].split(',') if len(sys.argv)>4 else sorted(os.path.basename(f)[:-5] for f in glob.glob(D+'/p/*.velt'))
KIND=os.environ.get('KIND','build,check').split(',')
base={k:v for k,v in os.environ.items() if not k.startswith('VELT')}; base['VELT_ZIG']=open('/home/user/b/zigpath').read().strip()
def run(mode,kind,p,i,say=False):
    inst,_,u=mode.partition(':'); u=u or 'auto'
    root=f'/home/user/b/inst/{inst}'; w=f'{D}/w/{inst}_{u}_{kind}/{p}'; os.makedirs(w,exist_ok=True); 
    if not os.path.exists(w+'/data.txt'): shutil.copy(D+'/p/data.txt',w)
    f=w+f'/{p}.velt'; open(f,'w').write(open(f'{D}/p/{p}.velt').read()+f'\nconsole.log("e{i}");\n')
    e=dict(base,VELT_UNITS=u,VELT_HOME=f'{D}/w/{inst}_{u}_home',VELT_BUILD_CACHE=f'{D}/w/{inst}_{u}_cache')
    if say: e['VELT_UNITS_SAY']='1'
    a=[root+'/bin/veltc','build',f,'-o',w+'/x'] if kind=='build' else [root+'/bin/veltc','check',f]
    t=time.perf_counter(); r=subprocess.run(a,cwd=w,env=e,capture_output=True,text=True); t=(time.perf_counter()-t)*1e3
    assert r.returncode==0,(mode,kind,p,r.stderr[-600:]); return t,r.stderr
M=[(T+':'+m if ':' not in m else m) for m in M]
for kind in KIND:
    for p in P:
        first=[run(m,kind,p,'a',True)[1] for m in M]
        for m in M:
            for k in 'bc': run(m,kind,p,k)
        R={m:[] for m in M}
        for i in range(N):
            for m in M: R[m].append(run(m,kind,p,i)[0])
        s=[run(m,kind,p,'z',True)[1] for m in M]
        info=[(('unit' if 'loaded from disk' in x else 'whole')+('/again' if 'loaded again' in x else '')+' '+''.join(re.findall(r'std bodies (\d+ left \d+)',x))+' r'+''.join(re.findall(r'took (\d+) rounds',x)[-1:])+' m'+''.join(re.findall(r'(\d+) modules of std',x)[-1:])) for x in s]
        print(f'{kind:5} {p:14}',' | '.join(f'{st.median(R[m]):6.0f} {min(R[m]):5.0f} {i}' for m,i in zip(M,info)),'| first',['unit' if 'loaded from disk' in x else 'whole' for x in first],flush=True)
