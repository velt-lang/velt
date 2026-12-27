"""five.py <rounds>: five small programs, 0.6.0 and batch 17 in turn: check / build / build --release, first and after a one-line edit, then run time and size.
first = a file of a name and text never built before (the home is warmed, so the toolchain and std are ready); edit = the same file, one line changed."""
import os,subprocess,sys,time,statistics as st,json,shutil,socket,random
D='/home/user/rows'; N=int(sys.argv[1]); W=D+'/five'; ONLY=sys.argv[2:]
Z='/home/user/zighome/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig'
S={'0.6.0':D+'/v060/bin/velt','b17':D+'/b17/bin/velt'}
P={
'hello':'function main() {\n  const mark = "@";\n  console.log("hello", mark);\n}\n',
'words':'import { readFile } from "velt/fs";\nasync function main() {\n  const mark = "@";\n  const text = (await readFile("text.txt"));\n  const counts = new Map<string, number>();\n  for (const w of text.split(/\\s+/)) if (w.length > 0) counts.set(w, (counts.get(w) ?? 0) + 1);\n  const all = [...counts].sort((a, b) => b[1] - a[1] || (a[0] < b[0] ? -1 : 1));\n  for (const [w, n] of all.slice(0, 5)) console.log(w, n);\n  console.log(mark);\n}\n',
'sum':'import { readFile } from "velt/fs";\nasync function main() {\n  const mark = "@";\n  let sum = 0;\n  for (const line of (await readFile("numbers.txt")).split("\\n")) if (line.length > 0) sum += parseFloat(line);\n  console.log(sum);\n  console.log(mark);\n}\n',
'sort':'struct Item { id: i64; score: i64; }\nfunction main() {\n  const mark = "@";\n  const items: Item[] = [];\n  let x: i64 = 12345;\n  for (let i: i64 = 0; i < 1000000; i++) { x = (x * 1103515245 + 12345) % 2147483648; items.push({ id: i, score: x }); }\n  items.sort((a, b) => a.score < b.score ? -1 : a.score > b.score ? 1 : 0);\n  console.log(items[0].score, items[500000].score, items[999999].score);\n  console.log(mark);\n}\n',
'http':'import { serve } from "http-server";\nasync function main() {\n  const mark = "@";\n  const port = parseInt(process.env.PORT ?? "0", 10);\n  const server = await serve({ port: port as u16 }, async (req: Request): Promise<Response> => new Response("Hello, " + mark));\n  console.log(`listening on ${server.port}`);\n}\n'}
def env(s):
    e={k:v for k,v in os.environ.items() if k in ('PATH','LANG') or k.lower() in ('http_proxy','https_proxy','no_proxy')}
    h=f'{D}/h17-{s}'; return {**e,'HOME':h,'VELT_HOME':h+'/velt','TMPDIR':D+'/tmp','VELT_ZIG':Z}
def busy():
    for p in os.listdir('/proc'):
        if p.isdigit():
            try:
                if os.readlink(f'/proc/{p}/exe').startswith((D+'/v060/',D+'/b17/')): return True
            except OSError: pass
def idle():
    t=time.time()
    while busy(): assert time.time()-t<300; time.sleep(.05)
def go(s,f,cmd,o):
    a=[S[s]]+cmd+[f]+(['-o',o] if cmd[0]=='build' else []); b=time.perf_counter()
    q=subprocess.run(a,cwd=os.path.dirname(f),env=env(s),capture_output=True,text=True); w=(time.perf_counter()-b)*1000
    assert q.returncode==0,(a,q.stdout[-800:],q.stderr[-2500:]); idle(); return w
def execute(p,o,mark):
    b=time.perf_counter()
    if p!='http':
        q=subprocess.run([o],cwd=W,capture_output=True,text=True); w=(time.perf_counter()-b)*1000
        assert q.returncode==0 and mark in q.stdout,(o,q); return w,q.stdout.replace(mark,'')
    port=random.randint(20000,50000); q=subprocess.Popen([o],cwd=W,env={'PORT':str(port)},stdout=subprocess.PIPE,text=True)
    try:
        assert str(port) in q.stdout.readline()
        c=socket.create_connection(('127.0.0.1',port)); c.setsockopt(6,1,1); buf=b''; b=time.perf_counter()
        for i in range(5000):
            c.sendall(b'GET / HTTP/1.1\r\nHost: a\r\n\r\n')
            while b'\r\n\r\n' not in buf: buf+=c.recv(4096) or 1/0
            h,buf=buf.split(b'\r\n\r\n',1); n=int([l.split(b':')[1] for l in h.lower().split(b'\r\n') if l.startswith(b'content-length')][0])
            while len(buf)<n: buf+=c.recv(4096) or 1/0
            assert h.startswith(b'HTTP/1.1 200') and mark.encode() in buf[:n],(h,buf); buf=buf[n:]
        c.close(); return (time.perf_counter()-b)*1000,'2000 answers'
    finally: q.kill(); q.wait()
random.seed(1); words=[f'w{int(random.paretovariate(1))%5000}' for _ in range(1000000)]
open(W+'/text.txt','w').write('\n'.join(' '.join(words[i:i+12]) for i in range(0,len(words),12))); open(W+'/numbers.txt','w').write('\n'.join(str(random.randint(0,99999)) for _ in range(1000000)))
CMD={'check':['check'],'debug':['build'],'release':['build','--release']}; res={}; T=str(int(time.time())); L=list(S)
for p in P:
    if ONLY and p not in ONLY: continue
    out={}; rt={s:{c:[] for c in ('debug','release')} for s in L}; size={}
    for c in CMD:
        R={(s,k):[] for s in L for k in ('first','edit')}
        for r in range(-1,N):
            for s in (L if r%2 else L[::-1]):
                n=f'{p}_{c}_{r+1}_{s.replace(".","")}_{T}'; f=f'{D}/five-{s}/five/{n}.velt' if p=='http' else f'{W}/{n}.velt'; o=f'{W}/out_{s}'
                for k in ('first','edit'):
                    m=f'{k}{r}x{T}{s}'; open(f,'w').write(P[p].replace('@',m)); w=go(s,f,CMD[c],o)
                    if r>=0: R[s,k].append(w)
                if c!='check':
                    w,t=execute(p,o,m); size[s,c]=os.path.getsize(o); assert out.setdefault(p,t)==t,(t,out)
                    if r>=0: rt[s][c].append(w)
                os.remove(f)
        for k in ('first','edit'):
            a,b=(st.median(R[s,k]) for s in L); print(f'{p:6} {c:8} {k:6} 0.6.0 {a:7.0f} ms  b17 {b:7.0f} ms  {(b/a-1)*100:+5.0f} %',flush=True); res[f'{p} {c} {k}']={s:R[s,k] for s in L}
    for c in ('debug','release'):
        a,b=(st.median(rt[s][c]) for s in L); print(f'{p:6} run {c:8}    0.6.0 {a:7.1f} ms  b17 {b:7.1f} ms | size {size[L[0],c]/1e3:.0f} KB, {size[L[1],c]/1e3:.0f} KB | {out[p][:60]!r}',flush=True); res[f'{p} run {c}']={s:rt[s][c] for s in L}
json.dump(res,open(D+'/five-'+'-'.join(ONLY or ['all'])+'.json','w')); print('all exit codes 0; outputs the same in both')
