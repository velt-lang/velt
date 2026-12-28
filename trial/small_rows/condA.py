"""condA.py warm | time N | icount N | stages N: debug builds after a one-line edit, installed 0.6.0 and now, in turn. SIDES=name=dir,... names the installs."""
import os,sys,subprocess,time,statistics as st,shutil,json,re,glob
while os.path.exists("/home/user/rows/HOLD"): time.sleep(2)
D='/home/user/rows'; W=D+'/ca'; Z='/home/user/zighome/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig'
S=dict(x.split('=') for x in os.environ.get('SIDES',f'0.6.0={D}/v060,now={D}/now').split(','))
G='/home/user/wci/tests/golden/std/'
def long():
    t=''.join(f'''class Part{i} {{ n: number = {i}; name: string; constructor(name: string) {{ this.name = name; }}
  area(k: number): number {{ return this.n * k + {i}; }}
  text(): string {{ return `${{this.name}}-${{this.n}}`; }} }}
function use{i}(xs: number[]): number {{
  const p = new Part{i}("p{i}");
  let sum = 0;
  for (const x of xs) {{
    if (x > {i}) {{ sum += p.area(x); }} else {{ sum -= x; }}
  }}
  return sum + p.text().length;
}}
''' for i in range(15))
    return t+'const xs = [1, 5, 9, 14, 20];\nlet all = 0;\n'+''.join(f'all += use{i}(xs);\n' for i in range(15))+'console.log(all);\n'
P={'readFile':'import { readFile } from "velt/fs";\nconst text = await readFile("examples/wordfreq.out");\nconsole.log(text);\n',
'order':open(G+'promise_combinators_order.velt').read(),'order_root':open(G+'promise_combinators_order_root.velt').read(),
'wordfreq':open('/home/user/wci/examples/wordfreq.velt').read(),
'regex':'const text = "the year 2024 and 1999";\nconst years = text.match(/\\d{4}/g);\nconsole.log(years);\nconsole.log(text.replace(/\\d+/g, "N"));\n',
'hello':'console.log("hello");\n','plain200':long()}
def env(s,**x):
    h=f'{W}/home-{s}'; return {'PATH':'/usr/bin:/bin','LANG':'C.UTF-8','HOME':h,'VELT_HOME':h+'/velt','TMPDIR':W+'/tmp','VELT_ZIG':Z,**x}
def busy():
    for p in os.listdir('/proc'):
        if p.isdigit():
            try:
                if os.readlink(f'/proc/{p}/exe').startswith(tuple(d+'/' for d in S.values())): return True
            except OSError: pass
def idle():
    t=time.time()
    while busy(): assert time.time()-t<600; time.sleep(.05)
def edit(s,p,mark):
    """One line changed, in the program's own code: what it prints first."""
    f=f'{W}/{p}-{s}.velt'; t=P[p]; i=t.rindex('\nconsole.log(')+1 if '\nconsole.log(' in t else t.index('console.log(')
    open(f,'w').write(t[:i]+f'console.log("{mark}"); '+t[i:]); return f,f'{W}/{p}-{s}.out'
def build(s,p,mark,pre=(),flags=(),**x):
    f,o=edit(s,p,mark); a=[*pre,S[s]+'/bin/velt','build',*flags,f,'-o',o]; b=time.perf_counter()
    q=subprocess.run(a,cwd=W,env=env(s,**x),capture_output=True,text=True); w=(time.perf_counter()-b)*1000
    assert q.returncode==0,(a,q.stderr[-2000:]); idle(); return w,q
def runs(s,p,mark):
    r=subprocess.run([f'{W}/{p}-{s}.out'],cwd=W,capture_output=True,text=True); assert mark in r.stdout and (r.returncode==0 or s=='0.6.0' and p.startswith('order')),(s,p,r); return r.stdout.replace(mark,'')
def icount(s,p,mark):
    d=W+'/cg'; shutil.rmtree(d,ignore_errors=True); os.makedirs(d)
    build(s,p,mark,pre=['valgrind','--tool=cachegrind','--cache-sim=no','--trace-children=yes',f'--cachegrind-out-file={d}/%p'])
    n=0
    for f in glob.glob(d+'/*'):
        n+=int(re.search(r'^summary: (\d+)',open(f).read(),re.M)[1])
    return n/1e6
if __name__=='__main__':
    what=sys.argv[1]; N=int(sys.argv[2]) if len(sys.argv)>2 else 0; only=sys.argv[3:] or list(P)
    if what=='warm':
        for s in S if N==0 else ():
            h=env(s)['HOME']; shutil.rmtree(h,ignore_errors=True); os.makedirs(h); b=time.time()
            q=subprocess.run([S[s]+'/bin/velt','cache','warm'],env=env(s),capture_output=True,text=True); assert q.returncode==0,q.stderr; idle(); print(s,'warm',round(time.time()-b,1),'s',flush=True)
        for p in P:
            o={s:None for s in S}
            for s in S:
                for k in range(3): m=f'first {k} {time.time()}'; build(s,p,m); o[s]=runs(s,p,m)
            print(p,'lines',P[p].count('\n'),'same output' if len(set(o.values()))==1 else 'OTHER OUTPUT',flush=True)
    else:
        res={}
        for p in only:
            R={s:[] for s in S}
            for r in range(-1 if what=='time' else 0,N):
                for s in (list(S) if r%2 else list(S)[::-1]):
                    m=f'{what} {r} {time.time()}'
                    w=build(s,p,m)[0] if what=='time' else icount(s,p,m); runs(s,p,m); r>=0 and R[s].append(w)
            res[p]=R; k=list(S); a=st.median(R[k[0]])
            print(f'{p:11}'+' | '.join(f'{s} {st.median(w):7.0f} (min {min(w):.0f})' for s,w in R.items())+' | '+' '.join(f'{(st.median(R[s])/a-1)*100:+.0f} %' for s in k[1:]),flush=True)
        json.dump(res,open(f'{W}/{what}.json','w'))
