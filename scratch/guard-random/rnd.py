# random programs about one guarded unknown: tests, reads, writes, reassignment, closures, loops, awaits
import random, sys
PRE='''type Msg = { kind: "a"; v: number } | { kind: "b"; s: string } | { kind: "c"; n?: number; t: string | null };
function isMsg(x: unknown): x is Msg { if (typeof x !== "object" || x === null) return false; const k = (x as { kind?: unknown }).kind; return k === "a" || k === "b" || k === "c"; }
const mk = (i: number): unknown => { const j = ((i % 6) + 6) % 6; if (j === 0) return { kind: "a", v: i }; if (j === 1) return { kind: "b", s: "s" + i }; if (j === 2) return { kind: "c", t: null }; if (j === 3) return { kind: "c", n: i, t: "t" + i }; if (j === 4) return i; return { kind: "c", n: 0, t: "" }; };
const tick = () => new Promise<void>((r) => setTimeout(r, 0));
'''
R=random.Random(int(sys.argv[1])); N=int(sys.argv[2]); 
class G:
    def __init__(s): s.k=0; s.depth=0; s.loop=0
    def uid(s): s.k+=1; return s.k
    def test(s,p):
        return R.choice([f'{p}.kind === "a"',f'{p}.kind === "b"',f'{p}.kind !== "c"',f'{p}.kind !== "a"',f'{p}.kind === "c" && {p}.n !== undefined',f'{p}.kind === "c" && {p}.t !== null',f'{p}.kind === "c" && {p}.t',f'{p}.kind === "a" && {p}.v > 2',f'!({p}.kind === "b")',f'isMsg({p})',f'"s" in {p}',f'{p}.kind === "a" || {p}.kind === "b"'])
    def use(s,p):
        return R.choice([f'out += {p}.v;',f'out += {p}.s.length;',f'out += {p}.kind;',f'out += ({p}.n ?? "-");',f'out += {p}.n + 1;',f'out += {p}.t.length;',f'out += String({p}.t);',f'{p}.v += 1;',f'{p}.s += "x";',f'{p}.n = 5;',f'{p}.n = undefined;',f'{p}.t = null;',f'{p}.t = "tt";',f'out += JSON.stringify({p});'])
    def st(s,p,d):
        r=R.random(); ind=""
        if r<.42 or d>3: return s.use(p)
        if r<.62: return f'if ({s.test(p)}) {{\n{s.block(p,d+1)}\n}}'+(f' else {{\n{s.block(p,d+1)}\n}}' if R.random()<.5 else '')
        if r<.70: return f'if (!isMsg({p})) {{ {R.choice(["return out;","out += typeof "+p+"; return out;",f"{p} = mk(0); if (!isMsg({p})) return out;"])} }}'
        if r<.76: return f'{p} = mk({R.randrange(12)}); if (!isMsg({p})) return out + "n";'
        if r<.80: return f'{p} = mk({R.randrange(12)});'
        if r<.86:
            i=s.uid(); s.loop+=1; b=s.block(p,d+1); s.loop-=1
            return f'for (let i{i} = 0; i{i} < 3; i{i}++) {{\n{b}\n}}'
        if r<.90 and s.loop: return f'if ({s.test(p)}) {R.choice(["break","continue"])};'
        if r<.93: i=s.uid(); return f'const y{i} = {p};\n{s.use("y%d"%i)}\n{s.use("y%d"%i)}'
        if r<.96: i=s.uid(); return f'const g{i} = () => {{\n{s.use(R.choice([p,"c"]))}\nreturn 1; }}; g{i}();'
        if r<.98: return 'await tick();'
        return f'try {{\n{s.block(p,d+1)}\n}} finally {{\n{s.use(p)}\n}}'
    def block(s,p,d): return '\n'.join(s.st(p,d) for _ in range(R.randrange(1,4)))
fs=[]
for q in range(N):
    g=G(); p=R.choice(["x","x","x","c","o.m"])
    body='\n'.join(g.st(p,0) for _ in range(R.randrange(3,8)))
    fs.append(f'async function f(a: unknown): Promise<string> {{ let out = ""; let x: unknown = a; const c: unknown = a; const o: {{ m: unknown }} = {{ m: a }}; if (!isMsg({p})) return "no"; if (!isMsg(c)) return "no";\n{body}\nreturn out; }}\n')
import os
d=sys.argv[3]; os.makedirs(d,exist_ok=True)
for i,f in enumerate(fs):
    open(f'{d}/r{i}.velt','w').write(PRE+f+'async function main() { for (let i = 0; i < 6; i++) { try { console.log(i, await f(mk(i))); } catch (e) { console.log(i, "threw", e instanceof TypeError); } } }\nmain();\n')
