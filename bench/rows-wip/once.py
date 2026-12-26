"""once.py <firsts> <edits>: head lower-once-trial, first builds after the warm-up and edits, with and without the start sets, beside 0.6.0 twice"""
import sys; K=int(sys.argv[1]),int(sys.argv[2]); src=open('/home/user/b9/user.py').read(); i=src.index("try:\n    for c in CF:\n"); sys.argv=['x','0','0']; exec(src[:i]); F,N=K
P={k:P[k] for k in ('http_hello','todo-api','chat-app')}; O=D+'/tonce'; V=D+'/pk/once/bin/velt'; SETS=':'.join(f'{O}/share/velt/start/{s}.set' for s in ('http_hello','todo_api','chat'))
old=lambda p:f'{V6}/{P[p][0]}'; new=lambda p:f'{O}/{P[p][0]}'
CF={'0.6.0':(R+'/bin/velt',old),'0.6.0 b':(R+'/bin/velt',old),'without':(V,new),'with sets':(V,new)}; C={c:(None,None,V6 if c[0]=='0' else O) for c in CF}
home=lambda c:f'{D}/uo/{c.replace(" ","")}'
_E=E
def E(c,say=False): return {**_E(c,say),**({'VELT_START_SETS':SETS} if c=='with sets' else {})}
T={CF[c][1](p):open(CF[c][1](p)).read() for c in CF for p in P}; L=list(CF)
def fresh(c): shutil.rmtree(home(c),ignore_errors=True); shutil.copytree(home(c)+'-warm',home(c),symlinks=True)
try:
    for c in CF:
        os.makedirs(home(c)); q=subprocess.run([V if c[0]!='0' else R+'/bin/velt','cache','warm'],env=E(c),capture_output=True,text=True); assert q.returncode==0,q.stderr[-400:]; print(c,q.stderr.strip()[-60:].replace('\n',' '),flush=True); shutil.copytree(home(c),home(c)+'-warm',symlinks=True)
    for p in P:
        for c in L[2:]:
            fresh(c); ed(c,p,'look'); e={**E(c),'VELT_LOWER_PROFILE':'1'}; q=subprocess.run([V,'build',new(p),'-o',D+'/tr/look'],cwd=os.path.dirname(new(p)),env=e,capture_output=True,text=True); print('  passes',p,c,re.findall(r'velt-lower: pass (\d: [\d.]+ ms, \d+ functions)',q.stderr),q.returncode,flush=True); restore()
        for k,m1 in (('first',F),('edit',N)):
            A={c:[] for c in L}
            if k=='edit':
                for c in L: fresh(c); ed(c,p,'warm'); velt(c,p); restore()
            for n in range(m1):
                for c in L[n%4:]+L[:n%4]:
                    if k=='first': fresh(c)
                    ed(c,p,f'{k} {n} {c}'); r,_=velt(c,p); A[c].append(r); answers(c,p,f'{k} {n} {c}'); restore()
            for c in L: r=A[c]; m=lambda x: st.median(y[x] for y in r); print(f"{p:11}{k:6}{c:10} n={len(r)} wall {m('wall'):5.0f} best {min(y['wall'] for y in r):5.0f} cpu {m('cpu'):5.0f} | "+' '.join(f'{s} {m(s):.0f}' for s in S+('generate',)),flush=True)
finally: restore()
print('onceend',flush=True)
