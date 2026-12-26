import random,sys
seed=int(sys.argv[1]); r=random.Random(seed)
# state: object `st` of class Box { v; kids; m; set(); each(); all(); get() }
PRE='''type H = (n: number) => Promise<string>;
class Kid { v = 1; }
class Box {
  v = 1; kids: Kid[] = [new Kid(), new Kid()]; m = new Map<string, number>([["a", 1]]); tags: string[] = ["t"]; o: { x: number } = { x: 1 }; opt?: number;
  set(n: number): void { this.v = n; }
  get first(): Kid { return this.kids[0]; }
  set size(n: number) { this.v = n; }
  each(f: (k: Kid) => void): void { for (const k of this.kids) f(k); }
  *all(): Generator<Kid> { for (const k of this.kids) yield k; }
  self(): Box { return this; }
  setter(): (n: number) => void { return (n) => { this.v = n; }; }
  read(): string { return `${this.v} ${this.kids.map((k) => k.v).join()} ${this.m.get("a")} ${this.tags.join()} ${this.o.x} ${this.opt}`; }
}
interface Named { set(n: number): void }
class Bus { fs: ((n: number) => void)[] = []; on(f: (n: number) => void): void { this.fs.push(f); } emit(n: number): void { for (const f of this.fs) f(n); } }
class Holder { b: Box; constructor(b: Box) { this.b = b; } }
class Up extends Holder { bump(n: number): void { this.b.v = n; } }
function setTo(b: Box, n: number): void { b.v = n; }
function gset<T extends { v: number }>(b: T, n: number): void { b.v = n; }
function same<T>(x: T): T { return x; }
function run(f: () => void): void { f(); }
async function later(f: () => void): Promise<void> { await null; f(); }
'''
# (early setup before install, change after) using object X
CH={
'direct':('','X.v = 5;'),'method':('','X.set(5);'),'setter':('','X.size = 5;'),'alias':('','const q = X; q.v = 5;'),'alias_early':('const q = X;','q.v = 5;'),
'cb':('','[X].forEach((c) => { c.v = 5; });'),'fnarg':('','setTo(X, 5);'),'generic':('','gset(X, 5);'),'same':('','same(X).v = 5;'),'any':('','const a: any = X; a.v = 5;'),'any_early':('const a: any = X;','a.v = 5;'),
'timer':('','await new Promise<void>((ok) => setTimeout(() => { X.v = 5; ok(); }, 1));'),'kept_arr':('const ks: (() => void)[] = []; ks.push(() => { X.v = 5; });','for (const k of ks) k();'),
'kept_map':('const km = new Map<string, () => void>(); km.set("a", () => { X.v = 5; });','km.get("a")!();'),'bus':('const bus = new Bus(); bus.on((n) => { X.v = n; });','bus.emit(5);'),
'loop':('','for (const c of [X]) c.v = 5;'),'bound':('','const f = X.set.bind(X); f(5);'),'bound_early':('const f = X.set.bind(X);','f(5);'),'closure':('const f = X.setter();','f(5);'),
'kid':('','X.kids[0].v = 5;'),'kid_get':('','X.first.v = 5;'),'kid_early':('const k = X.kids[1];','k.v = 5;'),'each':('','X.each((k) => { k.v = 5; });'),'gen':('','for (const k of X.all()) k.v = 5;'),
'keptparam':('','let kp: Kid | null = null; X.each((k) => { kp = k; }); kp!.v = 5;'),'weakref':('const w = new WeakRef(X);','w.deref()!.v = 5;'),'mapset':('','X.m.set("a", 5);'),'push':('','X.tags.push("u");'),
'len':('','X.tags.length = 0;'),'splice':('','X.kids.splice(0, 1);'),'destruct':('','const { o } = X; o.x = 5;'),'destruct_to':('','[X.v] = [5];'),'assign':('','Object.assign(X.o, { x: 5 });'),'optset':('','X.opt ??= 5;'),'del':('','X.m.delete("a");'),
'iface':('','const nm = X as Named; nm.set(5);'),'holder':('const hd = new Up(X);','hd.bump(5);'),'holder2':('const hd = new Holder(X);','hd.b.o.x = 5;'),'self':('','X.self().set(5);'),'narrow':('','const u: unknown = X; if (u instanceof Box) u.v = 5;'),
'async':('','await later(() => { X.v = 5; });'),'run':('','run(() => X.set(5));'),'promise':('const pr = Promise.resolve(X);','(await pr).v = 5;'),'tuple':('const tp: [Box, number] = [X, 1];','tp[0].v = 5;'),'rec':('const rc: Record<string, Box> = { a: X };','rc["a"].v = 5;'),
'mapof':('const mo = new Map([["a", X]]);','mo.get("a")!.v = 5;'),'setof':('const so = new Set([X]);','for (const s of so) s.v = 5;'),'wm':('const kk = {}; const wm = new WeakMap<object, Box>(); wm.set(kk, X);','wm.get(kk)!.v = 5;'),'sort':('','X.kids.sort((a, b) => { a.v = 5; return 0; });'),'reduce':('','[1].reduce((b, n) => { b.v = 5; return b; }, X);'),
'cond':('','(X.v > 0 ? X : new Box()).v = 5;'),'incr':('','X.v++;'),'finally':('','try { X.v = 5; } finally { }'),'entries':('','for (const [i, k] of X.kids.entries()) k.v = i + 4;'),'find':('','X.kids.find((k) => k.v > 0)!.v = 5;'),'at':('','X.kids.at(-1)!.v = 5;'),'thisfn':('const ob = { b: X, go() { this.b.v = 5; } };','ob.go();'),
'reflect':('','Reflect.set(X, "v", 5);'),'call':('','X.set.call(X, 5);'),'iter':('','X.kids[Symbol.iterator]().next().value!.v = 5;'),'genfn':('function* gg() { yield X; }','for (const g of gg()) g.v = 5;'),'thrown':('','try { throw new Holder2(X); } catch (e) { if (e instanceof Holder2) e.b.v = 5; }'),
}
IN={
'direct':('','H'),'var':('const h1 = H;','h1'),'arr':('const ha: H[] = []; ha.push(H);','ha[0]'),'map':('const hm = new Map<string, H>(); hm.set("k", H);','hm.get("k")!'),'obj':('const ho = { h: H };','ho.h'),'fn':('function give(x: H): H { return x; }','give(H)'),
'set':('let hs: H = async (n) => ""; new Set<H>([H]).forEach((x) => { hs = x; });','hs'),'await':('const hp = Promise.resolve(H);','await hp'),'gen':('function* hg(x: H): Generator<H> { yield x; }','[...hg(H)][0]'),'wrap':('const hw = (x: H): H => async (n) => "w" + (await x(n));','hw(H)'),
'cls':('class HC { constructor(readonly h: H) {} go(): H { return this.h; } }','new HC(H).go()'),'cond':('','seedy > 0 ? H : (async (n: number) => "")'),'spread':('const hx = { ...{ h: H } };','hx.h'),'reduce':('','[H].reduce((a, b) => b)'),
}
c=r.choice(list(CH)); i=r.choice(list(IN)); scope=r.choice(['local','module']); when=r.choice(['after','after','after','before','other','inside','otherafter'])
if len(sys.argv)>2: c,i,scope,when=sys.argv[2:6]
early,chg=CH[c]; ip,ie=IN[i]
o=['import { installOnWorkers } from "velt/task";',PRE if c=='closure' else '\n'.join(l for l in PRE.split('\n') if 'setter()' not in l)]
if c=='thrown': o.append('class Holder2 extends Error { constructor(readonly b: Box) { super("h"); } }')
o.append(f'const seedy = {seed};')
decl='const st = new Box(); const oth = new Box();'
if scope=='module': o.append(decl)
o.append('async function main() {')
if scope=='local': o.append('  '+decl)
tgt='oth' if when in('other','otherafter') else 'st'
E,Cg=early.replace('X',tgt),chg.replace('X',tgt)
if when=='inside':
    if 'await new' in Cg or 'await later' in Cg: pass
    o.append(f'  const h0: H = async (n) => {{ {E} {Cg} return st.read(); }};')
else: o.append('  const h0: H = async (n) => st.read();')
if ip: o.append('  '+ip.replace('H;','h0;').replace('(H)','(h0)').replace('H]','h0]').replace(': H }',': h0 }').replace(', H)',', h0)').replace('H[]','H[]').replace('const h1 = H','const h1 = h0'))
if when!='inside': o.append('  '+E)
if when=='before': o.append('  '+Cg)
x=ie.replace('(H)','(h0)').replace('[H]','[h0]').replace('? H','? h0')
if x=='H': x='h0'
o.append(f'  const inst = installOnWorkers({x});')
if when in('after','otherafter','other'): o.append('  '+Cg)
o.append('  for (const w of [0, 1, 0]) console.log(await inst.spawnOn(w, async (f: H): Promise<string> => await f(1)));')
o.append('  console.log(st.read(), oth.v);' if when!='inside' else '  console.log(st.read());')
o.append('}\nawait main();')
print('// '+' '.join([c,i,scope,when])); print('\n'.join(o))
