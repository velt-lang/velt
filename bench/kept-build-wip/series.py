"""series.py <layout> <units> <home>: medians of the trial's steps over 9 texts, 9 added lines, 6 lines with std code new to the program; hello and http_hello; no comparison"""
import os,re,subprocess,sys,statistics as st
D=os.environ['TRIAL']; K,U,H=sys.argv[1:4]; ONLY=sys.argv[4].split(',') if len(sys.argv)>4 else ['hello','http_hello']; VER=len(sys.argv)>5
Z=D+'/zighome/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig'
os.makedirs(H,exist_ok=True); E=dict(PATH=os.environ['PATH'],HOME=H,TMPDIR=D+'/tmp',VELT_ZIG=Z,VELT_NATIVE_FROM_SOURCE='1')
V=f'{D}/pk/{K}/bin/veltc'
if not os.path.exists(H+'/.warm'): q=subprocess.run([V,'cache','warm'],env=E,capture_output=True,text=True); assert q.returncode==0,q.stderr; open(H+'/.warm','w')
C={'hello':('"hello "','  const n = 41;\n',['  console.log("abc".toUpperCase());\n','  console.log("a-b".split("-").length);\n','  console.log(Math.max(n, 3));\n','  console.log([3, 1, 2].sort().join("|"));\n','  console.log(new Map<string, number>().size);\n','  console.log(parseInt("12", 10));\n']),
 'http_hello':('"Hello, World!");\n  });','    counter.add(1);\n',['    console.log(req.headers.get("host") ?? "none");\n','    console.log(req.method.toUpperCase());\n','    console.log(new Map<string, number>().size);\n','    console.log([3, 1, 2].sort().join("|"));\n','    console.log(Math.max(1, 3));\n','    console.log("a-b".split("-").length);\n'])}
for p in ONLY:
    w=f'{D}/k1/{p}'; s=open(w+'/first.txt').read(); t,at,new=C[p]; assert s.count(t)==1 and s.count(at)==1
    for kind in ('text','line','std'):
        L=[]; cur=s
        for i in range(9 if kind!='std' else len(new)):
            if kind=='text': cur=s.replace(t,t.replace('ello','e'+'l'*(i+3)+'o'))
            elif kind=='line': cur=cur.replace(at,at+f'    console.log("line {i}");\n')
            else: cur=s.replace(at,at+new[i])
            open(f'{w}/{kind}{i}.txt','w').write(cur); L.append(f'main.velt={kind}{i}.txt')
        open(w+'/main.velt','w').write(s)
        e=dict(E,VELT_UNITS=U,VELT_KEPT_EXE=';'.join(L),VELT_UNITS_SAY='1')
        if VER: e['VELT_DEV_VERIFY']='1'
        q=subprocess.run([V,'build','main.velt','-o','app'],cwd=w,env=e,capture_output=True,text=True)
        R=[]; F=[]; kept=''
        for l in q.stdout.splitlines():
            m=re.match(r'kept: (\S+): warm \((.*?)\): ([\d.]+) ms \| (.*)',l)
            if m: R.append((float(m.group(3)),{a.rsplit(' ',1)[0]:float(a.rsplit(' ',1)[1]) for a in m.group(4).split(' | ')},m.group(2)))
            elif 'REFUSED' in l: F.append(l[6:170])
            elif 'first build' in l: print(f'{p} {U} first build',l.split(': ',2)[2][:260]); 
            elif 'kept the check' in l and not kept: kept=l[6:]
            elif 'stopped' in l or 'WRONG' in l: print('   ',l[:300])
        right=q.stdout.count('RIGHT')
        by=[l for l in q.stderr.splitlines() if 'velt-units' in l][:2]
        if R:
            ks=[k for k in R[-1][1]]
            print(f"{p:11}{U:7}{kind:5} warm {len(R)} of {len(L)}"+(f' right {right}' if VER else '')+f": {st.median(r[0] for r in R):.0f} ms (best {min(r[0] for r in R):.0f}) | "+' '.join(f"{k} {st.median(r[1].get(k,0) for r in R):.1f}" for k in ks)+' | '+R[-1][2],flush=True)
        for f in F[:6]: print('   ',f)
        if not R and not F: print(p,U,kind,'nothing:',q.stdout[-300:],q.stderr[-300:])
        if kind=='text': print('   ',kept,by)
