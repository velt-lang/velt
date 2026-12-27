import subprocess,os,shutil,time,statistics as st,sys
W='/home/user/w'; B='/home/user/branches'; V=f'{W}/bin-H2/velt'; T=f'{W}/hg'; P=eval(sys.argv[1]); N=int(sys.argv[2])
R={}
def run(side,p,extra,home,out):
    d,m=P[p]; cwd=f'{T}/{side}/{d}'
    e=dict(os.environ,VELT_STD=f'{B}/h2req/std',VELT_ZIG=open(f'{W}/zig.path').read().strip(),VELT_HOME=home,VELT_BUILD_CACHE=home+'/c')
    t=time.time(); r=subprocess.run([V,'build',*extra,*( [m] if m else []),'-o',out],cwd=cwd,env=e,capture_output=True,text=True)
    if r.returncode: print(side,p,extra,r.stderr[:600]); sys.exit(1)
    return time.time()-t
for k in range(N):
    for p in P:
        for side in (['main','head'] if k%2==0 else ['head','main']):
            h=f'{T}/home'; shutil.rmtree(h,ignore_errors=True); os.makedirs(h); o=f'{T}/out-{p}-{side}'
            R.setdefault((p,side,'debug, first'),[]).append(run(side,p,[],h,o))
            d,m=P[p]; f=f'{T}/{side}/{d}/'+(m or 'src/main.velt'); s=open(f).read(); open(f,'w').write(s+f'\n// edit {k}\n')
            R.setdefault((p,side,'debug, after an edit'),[]).append(run(side,p,[],h,o)); 
            R.setdefault((p,side,'debug size'),[]).append(os.path.getsize(o)/1e6)
            open(f,'w').write(s)
            if k<3:
                R.setdefault((p,side,'release'),[]).append(run(side,p,['--release'],h,o+'-r')); R.setdefault((p,side,'release size'),[]).append(os.path.getsize(o+'-r')/1e6)
for p in P:
    for w in ('debug, first','debug, after an edit','release','debug size','release size'):
        a,b=(st.median(R[(p,s,w)]) for s in ('main','head')); print(f'| {p} | {w} | {a:.2f} | {b:.2f} | {(b/a-1)*100:+.0f} % | n={len(R[(p,"main",w)])} spread {min(R[(p,"main",w)]):.2f}-{max(R[(p,"main",w)]):.2f} / {min(R[(p,"head",w)]):.2f}-{max(R[(p,"head",w)]):.2f}')
