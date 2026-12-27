import os,re,subprocess,statistics as st,sys
B='/home/user/b/inst'; Z=open('/home/user/b/zigpath').read().strip()
V={'0.6.0':(B+'/../v060/velt-0.6.0-x86_64-unknown-linux-gnu/bin/velt','060'),'batch15':(B+'/t15/bin/veltc','15')}
P=sys.argv[1:] or ['http_hello.velt','todo_api.velt','apps/chat/src/main.velt','wordfreq.velt']
for p in P:
    R={k:[] for k in V}
    for i in range(9):
        for k,(b,n) in V.items():
            f=f'{B}/src{n}/examples/{p}'; s=open(f).read(); s=re.sub(r'\n  if \(process.argv.length > 9\d\) console.log\("e\d+"\);','',s)
            m=re.search(r'function main\([^)]*\)[^{]*\{',s); s=(s[:m.end()]+f'\n  if (process.argv.length > 9{i%10}) console.log("e{i}");'+s[m.end():]) if m else s+f'\nif (process.argv.length > 90) console.log("e{i}");\n'
            open(f,'w').write(s)
            e={x:y for x,y in os.environ.items() if not x.startswith('VELT')}; e.update(VELT_HOME=f'{B}/home_u{n}',VELT_BUILD_CACHE=f'{B}/cache_u{n}',VELT_ZIG=Z)
            r=subprocess.run([b,'build','-v',f,'-o',f'{B}/ed_{n}'],cwd=os.path.dirname(f),env=e,capture_output=True,text=True); t=r.stderr+r.stdout
            assert r.returncode==0,t[-400:]
            if i>1: R[k].append({a:float(c) for a,c in re.findall(r'velt: ([a-z ]+?)\s+([\d.]+) ms',t)}|{'fns':int((re.search(r'of (\d+) functions',t) or [0,0])[1])})
    for k in V:
        print(p,k,{a:round(st.median(x.get(a,0) for x in R[k]),1) for a in ('sema','lower','verify','optimize','compile','codegen','link','total','fns')},flush=True)
