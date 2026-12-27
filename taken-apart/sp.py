#!/usr/bin/env python3
"""sp.py <dir> <n> <seed>: names that refer into a value a spawn is given a part of, read after it; temporaries of calls of function values"""
import sys,random,os,itertools
src=open('ap.py').read(); g={'__name__':'x'}
exec(src[src.index("HEAD='''"):src.index("W={")],g); HEAD,TASK=g['HEAD'],g['TASK']
out,n,seed=sys.argv[1],int(sys.argv[2]),int(sys.argv[3]); random.seed(seed)
NAME={ # from r: Row; what is read after
 'field':('const name = r.name;','name'),'pat':('const { name } = r;','name'),'two':('const { name, note } = r;','name + (note ?? "null")'),
 'sub':('const s = r.sub;','s.tag + s.at'),'subpat':('const { sub: { tag } } = r;','tag'),'elem':('const t = r.tags[1];','t'),'arr':('const ts = r.tags;','ts.join()'),
 'arrpat':('const [one, two] = r.tags;','one + two'),'pair':('const [left, right] = r.pair;','left + right()'),'opt':('const note = r.note ?? r.name;','note'),
 'alias':('const q = r;','q.name + q.go("q")'),'clo':('const f = () => r.name;','f()'),'find':('const t = r.tags.find((x) => x.includes("two")) ?? "no";','t'),
 'holder':('const h = { r, extra: text("e") };','h.r.name + h.extra'),'list':('const l = [r];','l[0].name'),'map':('const m = new Map<string, Row>([["k", r]]);','(m.get("k")?.name ?? "none")'),
 'let':('let name = r.name; if (made < 0) name = "x";','name'),'narrow':('const note = r.note; if (note === null) said.push("nil");','note ?? r.sub.tag'),
}
GIVE={ # what goes to the task, awaited or later
 'go':'spawn(ran1(r.go))','fn':'spawn(ran0(r.pair[1]))','row':'spawn(ranr(r))','clo':'spawn(ran0(() => r.name))','up':'spawn(ran0(() => { n += 1; return r.name; }))','both':'spawn(ran2(r.go, r.pair[1]))',
}
SHAPE={
 'plain':'const r = row("s"); {N} const p = {G}; noise(); said.push({R}); said.push(await p); said.push({R});',
 'awaited':'const r = row("s"); {N} said.push(await {G}); noise(); said.push({R});',
 'loop':'for (let i = 0; i < 3; i++) { const r = row("s" + i); {N} said.push(await {G}); noise(); said.push({R}); }',
 'forof':'for (const r of [row("a"), row("b")]) { {N} const p = {G}; noise(); said.push({R}, await p); }',
 'cond':'const r = row("s"); {N} if (made > 2) { said.push(await {G}); noise(); } else said.push("few"); said.push({R});',
 'try':'const r = row("s"); {N} try { said.push(await {G}); } finally { noise(); said.push({R}); }',
 'expr':'const r = row("s"); {N} said.push((await {G}) + noise() + ({R}));',
 'two':'const r = row("s"); {N} const p = {G}; const q = {G}; noise(); said.push({R}, await p, await q, {R});',
 'param':None,
}
RUN='''async function ran0(f: () => string): Promise<string> { await null; noise(); return f(); }
async function ran1(f: (t: string) => string): Promise<string> { await null; return f("ran"); }
async function ran2(f: (t: string) => string, h: () => string): Promise<string> { await null; return f(h()); }
async function ranr(r: Row): Promise<string> { await null; return r.name + r.go("r"); }
'''
TEMP=[
 'const f = pick(made % 2); said.push(String(f(row("t").name) + f(row("u").name)));',
 'const f = pick(1); const t = text("x"); said.push(String(f(t) + t.length), t);',
 'const g: (r: Row) => boolean = (r) => { kept.push(r.name); return r.name.length > 3; }; said.push(String(g(row("t"))), kept[kept.length - 1]);',
 'const g: (s: string, h: () => string) => void = (s, h) => { kept.push(s); later.push(h); }; const s = text("y"); g(s + "!", () => s + "?"); noise(); said.push(kept[kept.length - 1], later[later.length - 1]());',
 'const { inc, name } = made < 0 ? { inc: () => 0, name: "" } : count(); said.push(String(inc() + inc() * 10), name);',
 'said.push(String(count().inc() + (await spawn(num(count().inc)))));',
 'const g: (r: Row) => number = ({ name, go }) => { kept.push(name); later.push(() => go(name)); return name.length; }; const k = g(row("z")); noise(); said.push(String(k > 0), kept[kept.length - 1], later[later.length - 1]());',
 'const h = { cb: (s: string): number => { kept.push(s); return s.length; } }; const v = h.cb(text("a")) + h.cb(text("b")); noise(); said.push(String(v > 0), kept.slice(-2).join());',
 'let last = ""; const g: (s: string) => number = (s) => { last = s; return 1; }; const v = g(text("c")) + (await spawn(num(count().inc))); noise(); said.push(String(v), last);',
 'const m = new Map<string, (r: Row) => boolean>([["k", (r) => { kept.push(r.sub.tag, ...r.tags); return true; }]]); if (m.get("k")!(row("w"))) { noise(); said.push(kept.slice(-3).join()); }',
 'const c: symbol[] = []; const g: (r: Row) => symbol = (r) => Symbol(r.name); const y = g(row("sym")); c.push(y); noise(); said.push(String(c[0].description));',
]
TH='''const kept: string[] = [];
const later: (() => string)[] = [];
function pick(k: number): (s: string) => number { return k === 0 ? (s) => s.length : (s) => { kept.push(s); return s.length + 1; }; }
function count(): { inc: () => number; name: string } { let n = 0; return { inc: () => { n += 1; return n; }, name: text("count") }; }
async function num(f: () => number): Promise<number> { await null; return f() + f(); }
'''
L=[(t,a,b,c) for t in TASK for a in NAME for b in GIVE for c in SHAPE if c!='param']; random.shuffle(L)
L=[('T',t,i,m) for t in TASK for i in range(len(TEMP)) for m in('one','loop','async')]+L
os.makedirs(out,exist_ok=True); ix=open(out+'/index.txt','w')
for k,c in enumerate(L[:n]):
    if c[0]=='T':
        _,t,i,m=c; b=TEMP[i]; s=HEAD+TASK[t]+TH; b=f'for (let q = 0; q < 3; q++) {{ {b} }}' if m=='loop' else b
        if m=='async': s+=f'async function part(): Promise<void> {{ {b} }}\n'; b='await part(); await part();'
    else:
        t,a,w,sh=c; N,R=NAME[a]; b='let n = 0; '+SHAPE[sh].replace('{N}',N).replace('{G}',GIVE[w]).replace('{R}',R)+' said.push(String(n));'; s=HEAD+TASK[t]+RUN
    v=s+f'async function main(): Promise<void> {{\n  said.push(String(await waits()));\n  {b}\n  console.log(said.join("\\n"));\n}}\nmain();\n'
    f=f'{out}/y{k:04d}'; open(f+'.velt','w').write(v); open(f+'.mts','w').write('const spawn = <T>(p: Promise<T>): Promise<T> => p;\n'+v)
    ix.write(f'y{k:04d} {" ".join(map(str,c))}\n')
print(min(n,len(L)))
