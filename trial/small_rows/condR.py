"""condR.py <build|check> N [names]: whole against by the unit, after an edit: ms, functions, modules, lines"""
import sys; A=sys.argv; sys.argv=['x','none']
src=open('/home/user/rows/condA.py').read().split("if __name__")[0]; exec(src)
cmd,N=A[1],int(A[2])
Q=dict(P)
def imp(i,b): return i+'\n'+b+'\nconsole.log(done);\n'
Q.update({
'readSync':imp('import { readFileSync } from "velt/fs";','const done = readFileSync("examples/wordfreq.out").length;'),
'writeFile':imp('import { writeFile } from "velt/fs";','await writeFile("tmp/w.txt", "x");\nconst done = 1;'),
'readDir':imp('import { readDir } from "velt/fs";','const done = (await readDir("examples")).length;'),
'exists':imp('import { existsSync } from "velt/fs";','const done = existsSync("examples");'),
'path':imp('import { join, basename } from "velt/path";','const done = basename(join("a", "b.txt"));'),
'sleep':'await sleep(1);\nconsole.log("x");\n',
'timer':'setTimeout(() => {\nconsole.log("x"); }, 1);\n',
'all':'async function f(n: number): Promise<number> { await sleep(1); return n; }\nconst r = await Promise.all([f(1), f(2)]);\nconsole.log(r);\n',
'json':'type T = { a: number; b: string[] };\nconst t = JSON.parse<T>("{\\"a\\":1,\\"b\\":[\\"x\\"]}");\nconsole.log(JSON.stringify(t));\n',
'date':'const d = new Date(0);\nconsole.log(d.toISOString());\n',
'url':'const u = new URL("http://a.b/c?d=e");\nconsole.log(u.pathname, u.searchParams.get("d"));\n',
'map':'const m = new Map<string, number>([["a", 1]]);\nconsole.log(m);\n',
'fmt':'const x = 3.14159;\nconsole.log(x.toFixed(2), (12).toString(16), "a".padStart(4), [3, 1].sort());\n',
'errors':'class E extends Error { code = 1; }\ntry { throw new E("a"); } catch (e) { \nconsole.log(e); }\n',
'any':'const a: any = { x: 1, f: () => 2 };\nconsole.log(a.x, a.f(), a);\n',
'set':'const s = new Set([1, 2, 3]);\nconsole.log([...s].map((x) => x * 2).filter((x) => x > 2).join());\n',
'fetch':'console.log(typeof fetch);\n',
'child':imp('import { spawn } from "velt/process/child";','const c = spawn("/bin/true", []);\nconst done = (await c.wait());'),
'crypto':imp('import { createHash } from "velt/crypto";','const done = createHash("sha256").update("a").digest("hex");'),
'bank':open('/home/user/wci/examples/bank.velt').read()})
P=Q; names=A[3:] or list(Q)
W2={'whole':'off','unit':'always'}
rows=[]
def go(p,v,mark):
    f,o=edit(os.environ.get('NOW','now'),p,mark); a=[S[os.environ.get('NOW','now')]+'/bin/velt',cmd,'-v',f]+(['-o',o] if cmd=='build' else []); b=time.perf_counter()
    q=subprocess.run(a,cwd=W,env=env(os.environ.get('NOW','now'),VELT_UNITS=W2.get(v,'auto'),VELT_UNITS_SAY='1'),capture_output=True,text=True); w=(time.perf_counter()-b)*1000; idle(); return w,q
print(f'{cmd:10}{"whole":>7}{"unit":>7}{"unit-whole":>11} | functions whole/unit, std lines whole/unit, modules, auto goes')
for p in names:
    R={v:[] for v in W2}; I={}
    bad=None
    for r in range(-2,N):
        for v in (list(W2) if r%2 else list(W2)[::-1]):
            w,q=go(p,v,f'{r} {time.time()}')
            if q.returncode: bad=q.stderr[:200]; break
            r>=0 and R[v].append(w); I[v]=q.stderr
        if bad: break
    if bad: print(p,'FAILS',bad.replace('\n',' ')[:180]); continue
    for k in range(2): _,q=go(p,'auto',f'a{k} {time.time()}')
    fn=lambda t:(re.search(r'looked at (\d+) functions of std and left (\d+)',t) or [0,'?','?'])
    ln=lambda t:(re.search(r'(\d+) std lines loaded',t) or [0,'0'])[1]
    au=[l.replace('velt-units: ','') for l in q.stderr.splitlines() if 'costs less' in l]
    md=(re.search(r'with (\d+) modules',' '.join(au)) or [0,'?'])[1]
    a,b=st.median(R['whole']),st.median(R['unit'])
    n=(fn(I['whole'])[1],fn(I['unit'])[2])
    print(f'{p:10}{a:7.0f}{b:7.0f}{b-a:+7.0f} {(b/a-1)*100:+3.0f}% | {n[0]}/{n[1]}, {ln(I["whole"])}/{ln(I["unit"])}, {md}, {"unit" if au and au[0].startswith("std") else "whole"}: {(au or ["?"])[0][-60:]}',flush=True)
