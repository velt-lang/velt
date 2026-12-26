"""five.py <layout> <homes> <edits> <firsts>: hello, wordfreq, regex, json, readfile as a user has them: 0.6.0 twice, the layout with nothing set and with VELT_UNITS=always"""
import sys; LAY,HM,N0,F0=sys.argv[1],sys.argv[2],int(sys.argv[3]),int(sys.argv[4]); src=open('/home/user/b9/user.py').read(); sys.argv=['x','0','0']; exec(src[:src.index("try:\n    for c in CF:\n")])
P={k:(k+'.velt',0) for k in ('hello','wordfreq','regex','json','readfile')}; V=f'{D}/pk/{LAY}/bin/velt'; old=lambda p:f'{D}/sm060/{P[p][0]}'; new=lambda p:f'{D}/st/small/{P[p][0]}'
CF={'0.6.0':(R+'/bin/velt',old),'0.6.0 b':(R+'/bin/velt',old),'nothing':(V,new),'always':(V,new)}; L=list(CF); home=lambda c:f'{D}/{HM}/{c.replace(" ","")}'
_E=E
def E(c,say=False): return {**_E(c,say),**({'VELT_UNITS':'always'} if c=='always' else {})}
T={CF[c][1](p):open(CF[c][1](p)).read() for c in CF for p in P}
def fresh(c): shutil.rmtree(home(c),ignore_errors=True); shutil.copytree(home(c)+'-warm',home(c),symlinks=True)
def runs(c,p,mark):
    q=subprocess.run([f'{D}/tr/e-{c}-{p}'],cwd=D+'/tip',capture_output=True,text=True); assert q.returncode==0 and mark in q.stdout,(c,p,mark,q); return q.stdout.replace(mark,'')
try:
    for c in L:
        if not os.path.isdir(home(c)+'-warm'):
            os.makedirs(home(c)); t=time.time(); q=subprocess.run([CF[c][0],'cache','warm'],env=E(c),capture_output=True,text=True); assert q.returncode==0,q.stderr[-400:]; print(c,'warm-up',round(time.time()-t,1),'s',flush=True); shutil.copytree(home(c),home(c)+'-warm',symlinks=True)
    for p in P:
        for k,m1 in (('first',F0),('edit',N0)):
            A={c:[] for c in L}
            if k=='edit':
                for c in L: fresh(c); ed(c,p,'warm'); velt(c,p); restore()
            for n in range(m1):
                O=set()
                for c in L[n%4:]+L[:n%4]:
                    if k=='first': fresh(c)
                    ed(c,p,f'{k} {n} {c}'); r,_=velt(c,p); A[c].append(r); O.add(runs(c,p,f'{k} {n} {c}')); restore()
                assert len(O)==1,O
            for c in L: r=A[c]; m=lambda x: st.median(y[x] for y in r); print(f"{p:9}{k:6}{c:8} n={len(r)} wall {m('wall'):5.0f} best {min(y['wall'] for y in r):5.0f} cpu {m('cpu'):5.0f} | "+' '.join(f'{s} {m(s):.0f}' for s in S),flush=True)
        for c in L[2:]: ed(c,p,'say'); _,said=velt(c,p,True); print('  ',c,[l[12:120] for l in said.splitlines() if 'velt-units' in l],flush=True); restore()
finally: restore()
print('fiveend',flush=True)
