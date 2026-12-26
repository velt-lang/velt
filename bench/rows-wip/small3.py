"""small.py <edits> <firsts>: hello world and wordfreq as a user has them; nothing set, and VELT_UNITS=off"""
import sys; N,F=int(sys.argv[1]),int(sys.argv[2]); PKN=sys.argv[3] if len(sys.argv)>3 else 'trial4'; src=open('/home/user/b9/user.py').read(); i=src.index("try:\n    for c in CF:\n"); K=(N,F); sys.argv=['x','0','0']; exec(src[:i]); N,F=K
P={k:(k+'.velt',0) for k in ('regex','json','readfile')}; V=D+f'/pk/{PKN}/bin/velt'
CF={'0.6.0':(R+'/bin/velt',lambda p:f'{D}/sm060/{P[p][0]}'),'0.6.0 b':(R+'/bin/velt',lambda p:f'{D}/sm060/{P[p][0]}'),'trial':(V,lambda p:f'{D}/st/small/{P[p][0]}'),'units off':(V,lambda p:f'{D}/st/small/{P[p][0]}')}
hm={'0.6.0':'0.6.0','0.6.0 b':'0.6.0b','trial':'trial3','units off':'trial3off'}; home=lambda c:f'{D}/u/{hm[c]}'
if not os.path.isdir(D+'/u/trial3off-warm'): shutil.copytree(D+'/u/trial3-warm',D+'/u/trial3off-warm',symlinks=True)
_E=E
def E(c,say=False): return {**_E(c,say),**({'VELT_UNITS':'always'} if c=='units off' else {})}
T={CF[c][1](p):open(CF[c][1](p)).read() for c in CF for p in P}; L=list(CF)
def fresh(c): shutil.rmtree(home(c),ignore_errors=True); shutil.copytree(home(c)+'-warm',home(c),symlinks=True)
def runs(c,p,mark):
    q=subprocess.run([f'{D}/tr/e-{c}-{p}'],cwd=D+'/tip',capture_output=True,text=True); assert q.returncode==0 and mark in q.stdout,(c,p,mark,q)
    return q.stdout.replace(mark,'')
def row(p,k,A):
    for c in L: r=A[c]; m=lambda x: st.median(y[x] for y in r); print(f"{p:9}{k:6}{c:10} n={len(r)} wall {m('wall'):5.0f} best {min(y['wall'] for y in r):5.0f} cpu {m('cpu'):5.0f} | "+' '.join(f'{s} {m(s):.0f}' for s in S),flush=True)
try:
    for p in P:
        for k,n1 in (('first',F),('edit',N)):
            A={c:[] for c in L}
            if k=='edit':
                for c in L: fresh(c); ed(c,p,'warm'); velt(c,p); restore()
            for n in range(n1):
                O=set()
                for c in L[n%4:]+L[:n%4]:
                    if k=='first': fresh(c)
                    ed(c,p,f'{k} {n} {c}'); r,_=velt(c,p); A[c].append(r); O.add(runs(c,p,f'{k} {n} {c}')); restore()
                assert len(O)==1,O
            row(p,k,A)
        ed('trial',p,'say'); _,said=velt('trial',p,True); print('   nothing set says:',[l for l in said.splitlines() if 'velt-units' in l],flush=True); restore()
finally: restore()
print('smallend',flush=True)
