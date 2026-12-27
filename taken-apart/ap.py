#!/usr/bin/env python3
"""ap.py <dir> <n> <seed>: a value with texts and a function taken apart in every way, in a program that gives closures to tasks"""
import sys,random,os,itertools
out,n,seed=sys.argv[1],int(sys.argv[2]),int(sys.argv[3]); random.seed(seed)
HEAD='''type Row = { name: string; note: string | null; go: (t: string) => string; sub: { tag: string; at: number }; tags: string[]; pair: [string, () => string] };
const said: string[] = [];
let made = 0;
function text(s: string): string { made += 1; return `${s} number ${made} of a run-time text`; }
function row(s: string): Row {
  const own = text(s);
  return { name: own, note: made % 3 === 0 ? null : text("note"), go: (t) => `${t}<${own.length}>`, sub: { tag: text("tag"), at: made }, tags: [text("one"), text("two")], pair: [text("left"), () => own] };
}
function noise(): string { const a: string[] = []; for (let i = 0; i < 6; i++) a.push(text("noise" + i)); return a.join("").slice(0, 3); }
'''
TASK={
 'timer':'''async function waits(): Promise<number> {
  let n = 0;
  const up = () => { n += 1; };
  await new Promise<void>((done) => { setTimeout(() => { up(); done(); }, 1); });
  return n;
}
''',
 'counter':'''function counter(): { inc: () => number; name: string } { let n = 0; return { inc: () => { n += 1; return n; }, name: text("counter") }; }
async function ran(f: () => number): Promise<number> { await null; return f() + f(); }
async function waits(): Promise<number> { const { inc, name } = counter(); const v = await ran(inc); said.push(name); return v; }
''',
 'step':'''async function waits(): Promise<number> {
  let step: (() => string) | null = null;
  const run = (go: () => void) => { go(); };
  run(() => { step ??= () => text("step"); });
  await new Promise<void>((done) => { const t = setTimeout(() => done(), 1); });
  return step === null ? 0 : 1;
}
'''}
# each: code of a function body `(k: number)`; ends with said.push of what it read, noise() between
W={
 'param':('function take({ name, go, sub: { tag } }: Row): void { noise(); said.push(name, go("p"), tag, name); }','take(row("param"));'),
 'paramheld':('function take({ name, go }: Row): void { noise(); said.push(name, go("p"), name); }','const r = row("held"); take(r); take(r); said.push(r.name);'),
 'paramdef':('function take({ name = "none", note = "nil", go }: Partial<Row>): void { noise(); said.push(name, note ?? "null", go === undefined ? "-" : go("d")); }','take(row("def")); take({});'),
 'paramrest':('function take({ name, ...rest }: Row): void { noise(); said.push(name, rest.go("r"), rest.sub.tag, name); }','take(row("rest"));'),
 'const':('','const { name, note, go } = row("const"); noise(); said.push(name, note ?? "null", go("c"), name);'),
 'let':('','let { name, go } = row("let"); noise(); said.push(name); name = name + "!"; noise(); said.push(name, go("l"));'),
 'nested':('','const { sub: { tag, at }, tags: [first, second], pair: [left, right] } = row("nested"); noise(); said.push(tag, first, second, left, right(), String(at > 0));'),
 'array':('function two(): [string, () => string, string] { const t = text("two"); return [t, () => t, text("three")]; }','const [a, f, b] = two(); noise(); said.push(a, f(), b);'),
 'rows':('','const [{ name }, { name: other, go }] = [row("a"), row("b")]; noise(); said.push(name, other, go("x"));'),
 'swap':('','let a = row("a"); let b = row("b"); [a, b] = [b, a]; const { name } = a; noise(); said.push(name, b.name);'),
 'assign':('','let name = "", go: ((t: string) => string) | null = null; ({ name, go } = row("assign")); noise(); said.push(name, go === null ? "" : (go as (t: string) => string)("s"));'),
 'forof':('','for (const { name, go, note } of [row("x"), row("y")]) { noise(); said.push(name, go("f"), note ?? "null", name); }'),
 'forheld':('','const rows = [row("x"), row("y")]; for (const { name, go } of rows) { noise(); said.push(name, go("f")); } for (const { name } of rows) said.push(name);'),
 'formap':('','const m = new Map<string, Row>([[text("key"), row("m")]]); for (const [key, { name, go }] of m) { noise(); said.push(key, name, go("m")); }'),
 'entries':('','for (const [i, { name, go }] of [row("e"), row("g")].entries()) { noise(); said.push(String(i), name, go("e")); }'),
 'closure':('','[row("c1"), row("c2")].forEach(({ name, go, sub: { tag } }) => { noise(); said.push(name, go("c"), tag); });'),
 'mapped':('','said.push(...[row("m1"), row("m2")].map(({ name, go }) => { const f = () => name + go("m"); noise(); return f(); }));'),
 'kept':('','const fs: (() => string)[] = []; for (const { name, go } of [row("k1"), row("k2")]) fs.push(() => name + go("k")); noise(); for (const f of fs) said.push(f());'),
 'catch':('class Bad extends Error { constructor(readonly tag: string, readonly go: () => string) { super(text("bad")); } }\nfunction fail(): void { const t = text("t"); throw new Bad(t, () => t); }','try { fail(); } catch (e) { const { tag, go, message } = e as Bad; noise(); said.push(tag, go(), message); }'),
 'field':('class Held { row: Row = row("field"); }','const h = new Held(); const { name, go } = h.row; h.row = row("new"); noise(); said.push(name, go("h"), h.row.name);'),
 'call':('function id(r: Row): Row { return r; }\nfunction len(s: string): string { noise(); return s + s.length; }','const { name, go } = id(row("call")); said.push(len(name), len(go("i")), name);'),
 'cond':('','const { name, note, go } = made % 2 === 0 ? row("even") : row("odd"); const v = note ?? name; noise(); said.push(v, go(v), name);'),
 'opt':('function maybe(k: number): Row | null { return k === 0 ? null : row("maybe"); }','const m = maybe(1); if (m !== null) { const { note, name, go } = m; noise(); said.push(note ?? "null", name, go("o")); } const { name } = maybe(0) ?? row("other"); noise(); said.push(name);'),
 'union':('type U = { kind: "a"; name: string; go: () => string } | { kind: "b"; other: string; go: () => string };\nfunction u(k: number): U { const t = text("u"); return k === 0 ? { kind: "a", name: t, go: () => t } : { kind: "b", other: t, go: () => t }; }','for (const k of [0, 1]) { const v = u(k); if (v.kind === "a") { const { name, go } = v; noise(); said.push(name, go()); } else { const { other, go } = v; noise(); said.push(other, go()); } }'),
 'method':('class Tuner { n = 0; run(f: () => string): void { this.n += 1; said.push(f()); }\n  add({ name, go }: Row): void { const [field, key] = [`style.${name}`, `mark ${name}`]; this.run2(() => `${name}|${field}|${key}|${go("a")}`); }\n  run2(f: () => string): void { noise(); said.push(f()); } }','const t = new Tuner(); const r = row("method"); t.add(r); t.add(row("fresh")); said.push(r.name);'),
 'async':('async function later({ name, go }: Row): Promise<string> { await null; noise(); await null; return name + go("l"); }','said.push(await later(row("later"))); const r = row("twice"); said.push(...await Promise.all([later(r), later(r)])); said.push(r.name);'),
 'asyncfor':('async function all(rows: Row[]): Promise<void> { for (const { name, go, sub: { tag } } of rows) { const put = () => name + tag; await null; noise(); said.push(put(), go("w"), name); await null; said.push(name); } }','await all([row("w1"), row("w2")]);'),
 'gen':('function* each(): Generator<Row> { yield row("g1"); yield row("g2"); }','for (const { name, go, note } of each()) { noise(); said.push(name, note ?? "null", go("g")); }'),
 'ctor':('class Box { readonly label: string; readonly f: () => string; constructor({ name, go }: Row) { noise(); this.label = name; this.f = () => name + go("b"); } }','const b = new Box(row("ctor")); noise(); said.push(b.label, b.f());'),
 'spread':('','const { name, go } = { ...row("spread"), note: "x" }; noise(); said.push(name, go("s"));'),
 'getter':('class G { get row(): Row { return row("getter"); } }','const g = new G(); const { name, go } = g.row; const { row: { sub: { tag } } } = g; noise(); said.push(name, go("g"), tag);'),
}
MODE=['main','fn','loop','task']
os.makedirs(out,exist_ok=True); ix=open(out+'/index.txt','w')
L=[(t,w,w2,m) for t in TASK for w in W for m in MODE for w2 in [None]]
L=[(t,w,random.choice(list(W)),m) for t,w,_,m in L]; random.shuffle(L)
for k,(t,w,w2,m) in enumerate(L[:n]):
    s=HEAD+TASK[t]
    ws=[w] if k%2 else [w,w2] if w!=w2 and not (W[w][0] and W[w][0][:14]==W[w2][0][:14]) and not {'param','paramheld','paramdef','paramrest'}>={w,w2} else [w]
    for x in ws: s+=W[x][0]+'\n' if W[x][0] else ''
    if {'method'} & set(ws): s=s.replace('run(f: () => string): void { this.n += 1; said.push(f()); }','')
    b=''
    for i,x in enumerate(ws):
        c=W[x][1]
        if m=='main': b+='  { '+c+' }\n'
        elif m=='loop': b+='  for (let turn = 0; turn < 3; turn++) { '+c+' }\n'
        elif m=='fn': s+=f'async function part{i}(): Promise<void> {{ {c} }}\n'; b+=f'  await part{i}();\n'
        else: s+=f'async function part{i}(): Promise<number> {{ {c} await null; return said.length; }}\n'; b+=f'  const p{i} = part{i}(); said.push(String(await p{i} > 0));\n'
    s+='async function main(): Promise<void> {\n  said.push(String(await waits()));\n'+b+'  said.push(String(await waits()));\n  console.log(said.join("\\n"));\n}\nmain();\n'
    f=f'{out}/x{k:04d}'
    for e in('velt','mts'): open(f+'.'+e,'w').write(s)
    ix.write(f'x{k:04d} {t} {"+".join(ws)} {m}\n')
print(min(n,len(L)))
