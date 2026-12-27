"""plain.py <layout>:<home>:<units> ...: velt build after the same edits, whole process, in turns; own folder for each compiler.
Each edit is built from a tree that was built just before with the first text."""
import os,shutil,subprocess,sys,time,statistics as st
D=os.environ['TRIAL']; Z=D+'/zighome/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig'; N=9
A=[a.split(':') for a in sys.argv[1:]]
C={'hello':('  const n = 41;\n','function main() {\n','n = 41','n = 4%d'),'http_hello':('    counter.add(1);\n','async function main() {\n','port: 8080','port: 81%02d')}
def edits(p,s):
    at,m,a,b=C[p]; assert s.count(at)==1 and s.count(m)==1 and s.count(a)==1
    out={'number':[],'line':[],'new function':[]}
    for i in range(N):
        n=100+os.getpid()%1000*10+i
        out['number'].append(s.replace(a,b%(i+2)).replace('ello','elo%d'%n,1) if False else s.replace(a,b%(i+2)))
        out['line'].append(s.replace(at,at+f'    console.log("line {n}");\n'))
        out['new function'].append(s.replace(m,f'function twice{n}(x: string): string {{\n  return x + "{n}";\n}}\n\n'+m).replace(m,m+f'  console.log(twice{n}("ab"));\n'))
    return out
for p in os.environ.get('PROGS','hello,http_hello').split(','):
    s=open(f'{D}/k1/{p}/first.txt').read(); ED=edits(p,s); T={}
    for K,H,U in A:
        w=f'{D}/k1/plain/{K}-{U}-{p}'; os.makedirs(w,exist_ok=True)
        if p=='http_hello': open(w+'/package.velt','w').write(open(f'{D}/k1/{p}/package.velt').read().replace(D+'/kb',D+'/k1/p060' if K=='060' else D+'/kb'))
        os.makedirs(H,exist_ok=True)
        T[(K,U)]=(w,dict(PATH=os.environ['PATH'],HOME=H,TMPDIR=D+'/tmp',VELT_ZIG=Z,VELT_NATIVE_FROM_SOURCE='1',VELT_UNITS=U),{k:[] for k in ED})
    def go(K,w,E,text):
        open(w+'/main.velt','w').write(text); t=time.time()
        q=subprocess.run([f'{D}/pk/{K}/bin/'+('velt' if K=='060' else 'veltc'),'build','main.velt','-o','app'],cwd=w,env=E,capture_output=True,text=True); d=1000*(time.time()-t)
        assert q.returncode==0,(K,q.stderr[-700:]); return d
    for kind,L in ED.items():
        for i in range(N):
            for (K,U),(w,E,R) in T.items():
                if kind!='number' or i==0: go(K,w,E,s)
                R[kind].append(go(K,w,E,L[i]))
    for (K,U),(w,E,R) in T.items(): print(f"{p:11}{K:5}{U:6}"+' | '.join(f"{k} {st.median(v):.0f} (best {min(v):.0f})" for k,v in R.items()),flush=True)
