"""first.py <rounds>: a new user's first builds: an empty home each time, without and with the installer's warm-up; `velt new` and its first and second build, and hello's"""
import sys,os; NN=int(sys.argv[1]); sys.argv=['x','0','x','x']; R=__import__('glob').glob('/home/user/b9/r060/*/bin/velt')[0]; N=os.environ['NAME']; G=f'/home/user/b9/pk/{N}/bin/velt'; os.environ['SIDES']=f"0.6.0={R} 0.6.0b={R} {N}={G}"
exec(open('/home/user/b9/bench.py').read().replace("if __name__=='__main__': main()",''))
W=D+'/first'; os.makedirs(W,exist_ok=True); L=list(SIDES); A={}; rows=[]; seq=[0]; stamp=str(int(time.time()))[-6:]
def fresh(name):
    seq[0]+=1; q=f'{W}/old-{stamp}-{seq[0]}'; p=f'{W}/{name}'
    if os.path.exists(p): os.rename(p,q)
    os.makedirs(p); return p
def cmd(c,h,cwd,*a):
    e={k:v for k,v in env(c,'').items() if k!='VELT_UNITS_SAY'}; e['HOME']=h; l=left(); assert not l,l
    b=time.perf_counter(); q=subprocess.run([SIDES[c],*a],cwd=cwd,env=e,capture_output=True,text=True); w=(time.perf_counter()-b)*1000; assert q.returncode==0,(c,a,q.stderr[-900:]); return w,settle()
def warmed(c):
    h=fresh('home'); t=f'{W}/warmed-{stamp}-{c}'
    if not os.path.exists(t): A.setdefault((True,'the warm-up itself (once)'),{}).setdefault(c,[]).append(cmd(c,h,W,'cache','warm')[0]); shutil.copytree(h,t,symlinks=True)
    else: os.rmdir(h); shutil.copytree(t,h,symlinks=True)
    return h
for warm in (False,True):
    for n in range(NN):
        for c in L[n%3:]+L[:n%3]:
            h=warmed(c) if warm else fresh('home'); d=fresh('work'); put=lambda k,v: A.setdefault((warm,k),{}).setdefault(c,[]).append(v)
            put('velt new app',cmd(c,h,d,'new','app')[0]); a=d+'/app'
            t,s=cmd(c,h,a,'build'); put('velt new: first build',t); put('  work left in the background, s',s)
            m=[f for f in glob.glob(a+'/src/*.velt')+glob.glob(a+'/*.velt') if os.path.basename(f) in('main.velt','index.velt')][0]; x=open(m).read(); i=x.index('console.log('); open(m,'w').write(x[:i]+f'console.log("second {n}"); '+x[i:]); put('velt new: build after an edit',cmd(c,h,a,'build')[0])
            h=warmed(c) if warm else fresh('home')
            open(d+'/hello.velt','w').write(f'console.log("hello {n}");\n'); put('hello: first build',cmd(c,h,d,'build','hello.velt','-o','hello')[0]); r=subprocess.run([d+'/hello'],capture_output=True,text=True).stdout; assert f'hello {n}' in r
            open(d+'/hello.velt','w').write(f'console.log("hello again {n}");\n'); put('hello: build after an edit',cmd(c,h,d,'build','hello.velt','-o','hello')[0])
for (w,k),v in A.items(): print(f"{'warmed ' if w else 'empty  '}{k:36}"+'  '.join(f'{c} {st.median(v[c]):7.1f} (best {min(v[c]):.1f}, worst {max(v[c]):.1f})' for c in L))
print('FIRSTEND')
