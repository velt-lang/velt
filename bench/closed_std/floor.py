"""floor.py <rounds> <debug|release> <programs> <tag>: builds after an edit (debug), or the first --release build in a copy of the warmed home and
one after an edit, of 0.6.0, a copy, the compiler with its own std (base) and with the cut ones (A, B, all), in turn. Programs of a cut std aren't run."""
import sys; NN,KIND,PROGS,TG=int(sys.argv[1]),sys.argv[2],sys.argv[3].split(','),sys.argv[4]; sys.argv=['x','0','x','x']
import os,glob; D='/home/user/b9'; R=glob.glob(D+'/r060/*/bin/velt')[0]
os.environ['SIDES']=os.environ.get('SIDES') or f'0.6.0={R} 0.6.0b={R} '+' '.join(f'{x}={D}/pk/{x}/bin/velt' for x in ('base','A','B','all'))
exec(open(D+'/bench.py').read().replace("if __name__=='__main__': main()",'')); import random
P.update({k:(f'small/{k}.velt',0) for k in ('replace','throw','caught')}); L=list(SIDES); CUT=('A','B','all','sig'); stamp=str(int(time.time()))[-6:]
e0=env
def env(c,p,stats=False):
    e=e0(c,p,stats); e.pop('VELT_UNITS_SAY',None)
    if c.startswith('0.6.0'): e['VELT_CLANG']=D+'/zigclang'
    if FRESH: e['HOME']=D+'/first/home'
    return e
FRESH=False
def ran(c,p,m):
    if c in CUT: return
    if p=='readfile' and not os.path.exists(PROG+'/examples'): os.makedirs(PROG+'/examples'); shutil.copy(D+'/tip/examples/wordfreq.out',PROG+'/examples/')
    answers(c,p,m)
for c in SIDES:
    if not os.path.isdir(home(c)):
        os.makedirs(home(c)); t=time.time(); q=subprocess.run([SIDES[c],'cache','warm'],env=env(c,''),capture_output=True,text=True); w=time.time()-t; s=settle(); print(c,'warmed rc',q.returncode,round(w,1),'s, background',s,'s',q.stderr[-200:].replace('\n',' / '),flush=True)
        shutil.copytree(home(c),f'{D}/H/keep-{c}',symlinks=True)
A={}; F=f'{D}/first'; os.makedirs(F,exist_ok=True); n0=0
def one(c,p,what,n):
    m=f'{what}{n} {stamp}'; rel=KIND=='release'
    with turn(c): edit(c,p,m); r,o=run(c,p,'build',(*(['--release'] if rel else []),'-o',f'{D}/tr/{c}-{p}','--timings')); ran(c,p,m)
    settle(); open(f'{D}/out/fl-{KIND}-{p}-{c}-{what}.txt','w').write(o); r['said']=o.count('warning')
    if n>=0: A.setdefault(f'{p}|{what}|{c}',[]).append({k:r[k] for k in ('wall','cpu','stages')})
try:
    for p in PROGS:
        for c in L: SRC[c,p]=open(f'{tree(c)}/{P[p][0]}').read()
        for n in range(-2 if KIND=='debug' else 0,NN):
            o=L[n%len(L):]+L[:n%len(L)]; o=o[::-1] if n%2 else o
            for c in o:
                if KIND=='debug': one(c,p,'edit',n); continue
                FRESH=True
                if os.path.exists(F+'/home'): os.rename(F+'/home',f'{F}/old-{stamp}-{n0}'); n0+=1
                shutil.copytree(f'{D}/H/keep-{c}',F+'/home',symlinks=True); one(c,p,'first',n); one(c,p,'edit',n)
        for what in (['edit'] if KIND=='debug' else ['first','edit']):
            g=lambda c,k='wall': [r[k] for r in A[f'{p}|{what}|{c}']]; b=st.mean(st.median(g(c)) for c in L if c[0]=='0')
            print(f'{p} {KIND} {what}, {NN} rounds, load {os.getloadavg()[0]:.1f}')
            ss=[]
            for c in L[::-1]:
                for s in g(c,'stages'): ss+=[x for x in s if x not in ss]
            for c in L: print(f"  {c:7} {st.median(g(c)):6.0f} ms ({min(g(c)):.0f}..{max(g(c)):.0f}) {(st.median(g(c))/b-1)*100:+6.1f}%  cpu {st.median(g(c,'cpu')):5.0f} | "+' '.join(f"{s} {st.median(x.get(s,0) for x in g(c,'stages')):.0f}" for s in ss if st.median(x.get(s,0) for x in g(c,'stages'))>=.5))
            sys.stdout.flush()
        json.dump(A,open(f'{D}/out-{TG}.json','w'))
finally:
    for (c,p),s in SRC.items(): open(f'{tree(c)}/{P[p][0]}','w').write(s)
print('FLOOREND')
