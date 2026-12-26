R={
'fnval':('const mk = (x: H) => ({ get: (): H => x }); const o = mk(h);','o.get()'),
'fnval2':('const ids: ((x: H) => H)[] = [(x) => x];','ids[0](h)'),
'gen':('function* g(): Generator<H> { yield h; }','g().next().value as H'),
'gen2':('function* g(x: H): Generator<H> { yield x; } let got: H | null = null; for (const y of g(h)) got = y;','got!'),
'async':('async function a(x: H): Promise<H> { await null; return x; }','await a(h)'),
'asyncval':('const a = async (x: H): Promise<{ h: H }> => ({ h: x });','(await a(h)).h'),
'weakmap':('const k = {}; const w = new WeakMap<object, H>(); w.set(k, h);','w.get(k)!'),
'map':('const m = new Map<string, H>(); m.set("a", h);','m.get("a")!'),
'mapvals':('const m = new Map<string, H>([["a", h]]);','[...m.values()][0]'),
'mapfe':('const m = new Map<string, H>([["a", h]]); let got: H | null = null; m.forEach((v) => { got = v; });','got!'),
'setfe':('const m = new Set<H>([h]); let got: H | null = null; for (const v of m) got = v;','got!'),
'thrown':('class E2 extends Error { constructor(readonly h: H) { super("e"); } } let got: H | null = null; try { throw new E2(h); } catch (e) { if (e instanceof E2) got = e.h; }','got!'),
'promise':('const p = new Promise<H>((ok) => { ok(h); });','await p'),
'pall':('const p = await Promise.all([Promise.resolve(h)]);','p[0]'),
'then':('const p = Promise.resolve(1).then(() => h);','await p'),
'static':('class St { static h: H | null = null; } St.h = h;','St.h!'),
'getter':('class Gt { constructor(private x: H) {} get h(): H { return this.x; } } const g = new Gt(h);','g.h'),
'iface':('interface Src { take(): H } class Sr implements Src { constructor(private x: H) {} take(): H { return this.x; } } const s: Src = new Sr(h);','s.take()'),
'gencls':('class Cell<T> { constructor(private x: T) {} read(): T { return this.x; } } const c = new Cell<H>(h);','c.read()'),
'any':('const a: any = { h };','a.h as H'),
'anyarr':('const a: any[] = [h];','a[0] as H'),
'rec':('const r: Record<string, H> = {}; r["a"] = h;','r["a"]'),
'destr':('const { f } = { f: h };','f'),
'tuple':('const [f] = [h, 1] as [H, number];','f'),
'spread':('const o = { ...{ h } };','o.h'),
'wrap':('const w: H = async (n) => await h(n);','w'),
'wrapobj':('const o = { h }; const w: H = async (n) => await o.h(n);','w'),
'wraparr':('const o = [h]; const w: H = async (n) => await o[0](n);','w'),
'wrapcls':('class App { hs: H[] = []; use(x: H): void { this.hs.push(x); } get(): H { return async (n) => await this.hs[0](n); } } const app = new App(); app.use(h);','app.get()'),
'compose':('const mws: ((n: H) => H)[] = [(n) => async (x) => await n(x)]; const w = mws.reduce((acc, m) => m(acc), h);','w'),
'bind':('const o = { h };','o.h.bind(null)'),
'chan':('const q: H[] = []; q.unshift(h);','q.shift()!'),
'pop':('const q: H[] = [h];','q.pop()!'),
'find':('const q: H[] = [h];','q.find((x) => true)!'),
'filter':('const q: H[] = [h];','q.filter((x) => true)[0]'),
'flat':('const q: H[][] = [[h]];','q.flat()[0]'),
'concat':('const q: H[] = ([] as H[]).concat([h]);','q[0]'),
'entries':('const o = { h }; let got: H | null = null; for (const [k, v] of Object.entries(o)) got = v;','got!'),
'cb':('let got: H | null = null; const reg = (x: H): void => { got = x; }; [h].forEach(reg);','got!'),
'later':('let got: H | null = null; await new Promise<void>((ok) => setTimeout(() => { got = h; ok(); }, 1));','got!'),
'modvar':('kept = h;','kept!'),
'modfn':('keepIt(h);','kept!'),
'assign':('const o: { h?: H } = {}; Object.assign(o, { h });','o.h!'),
'closure':('const mk = (): H => h;','mk()'),
'cond':('const o: H | null = Date.now() > 0 ? h : null;','o!'),
'nn':('const o: { h: H | null } = { h: null }; o.h ??= h;','o.h!'),
'iter':('const it = [h][Symbol.iterator]();','it.next().value as H'),
'iterable':('class It { *[Symbol.iterator](): Generator<H> { yield h; } }','[...new It()][0]'),
}
import os
for i,(k,(p,e)) in enumerate(R.items()):
    for w in ('chg','own'):
        body='hits.n++; return `${hits.n}`;' if w=='chg' else 'return `${hits.n + n}`;'
        t=f'''// {k} {w}
import {{ installOnWorkers }} from "velt/task";
type H = (n: number) => Promise<string>;
let kept: H | null = null;
function keepIt(x: H): void {{ kept = x; }}
async function main() {{
  const hits = {{ n: 0 }};
  const h: H = async (n) => {{ {body} }};
  {'await h(1);' if w=='chg' else ''}
  {p}
  const inst = installOnWorkers({e});
  for (const w of [0, 1, 0]) console.log(await inst.spawnOn(w, async (f: H): Promise<string> => await f(1)));
}}
await main();
'''
        open(f'p2/{k}_{w}.velt','w').write(t); open(f'p2/{k}_{w}.mts','w').write(t.replace('"velt/task"','"./shim.mjs"'))
