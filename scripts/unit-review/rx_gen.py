P={
'li_forms':'''const re = /a/g;
const v = (re.lastIndex = 5);
console.log(v, re.lastIndex);
re.lastIndex += 2;
console.log(re.lastIndex);
re.lastIndex++;
console.log(re.lastIndex, re.lastIndex-- , re.lastIndex);
re["lastIndex"] = 3;
console.log(re.lastIndex);
const k = "lastIndex";
re[k] = 4;
console.log(re.lastIndex);
re.lastIndex = NaN;
console.log(re.lastIndex, re.exec("ba")?.index);
re.lastIndex = -1;
console.log(re.lastIndex, re.exec("ba")?.index, re.lastIndex);
re.lastIndex = 1.5;
console.log(re.exec("aab")?.index, re.lastIndex);
re.lastIndex = Infinity;
console.log(re.test("a"), re.lastIndex);
''',
'li_destr':'''const re = /a/g;
[re.lastIndex] = [3];
console.log(re.lastIndex);
({ n: re.lastIndex } = { n: 7 });
console.log(re.lastIndex);
for (re.lastIndex of [1, 2]) {
  console.log(re.lastIndex);
}
let u: number | undefined = undefined;
re.lastIndex = u ?? 9;
console.log(re.lastIndex);
''',
'li_generic':'''interface HasIndex {
  lastIndex: number;
}
function reset<T extends HasIndex>(x: T, n: number): void {
  x.lastIndex = n;
}
const re = /a/g;
reset(re, 6);
console.log(re.lastIndex);
const h: HasIndex = re;
h.lastIndex = 2;
console.log(re.lastIndex, h.lastIndex);
const all: HasIndex[] = [/b/g, { lastIndex: 1 }];
for (const x of all) {
  x.lastIndex = 8;
}
console.log(all[0].lastIndex, all[1].lastIndex);
''',
'li_sub':'''class Sub extends RegExp {
  override get lastIndex(): number {
    return super.lastIndex;
  }
  override set lastIndex(v: number) {
    console.log("set", v);
    super.lastIndex = v;
  }
}
const s = new Sub("a", "g");
s.lastIndex = 1;
console.log(s.exec("aaa")?.index, s.lastIndex);
const r: RegExp = s;
r.lastIndex = 0;
console.log(r.test("a"));
console.log("aXa".replace(s, "b"), "aXa".replace(s, () => "c"));
''',
'li_subplain':'''class Sub extends RegExp {
  reset(): this {
    this.lastIndex = 0;
    super.lastIndex = 1;
    return this;
  }
}
const s = new Sub("a", "g");
console.log(s.reset().lastIndex, s);
console.log([s, /x/y], { s });
''',
'li_any':'''const re = /a/g;
const a: any = re;
a.lastIndex = "3";
console.log(re.lastIndex);
a["lastIndex"] = 2;
console.log(re.lastIndex, a.lastIndex);
Object.assign(re, { lastIndex: 1 });
console.log(re.lastIndex);
Reflect.set(re, "lastIndex", 4);
console.log(re.lastIndex, Object.keys(re), JSON.stringify(re));
''',
'li_frozen':'''const re = Object.freeze(/a/);
try {
  (re as any).lastIndex = 3;
  console.log("set", re.lastIndex);
} catch (e) {
  console.log(String(e));
}
''',
'li_opt':'''function f(re: RegExp | null, n: number | null): number {
  if (re) {
    re.lastIndex = n ?? 0;
    return re.lastIndex;
  }
  return -1;
}
console.log(f(/a/g, 3), f(/a/g, null), f(null, 1));
const m = new Map<string, RegExp>([["a", /a/g]]);
m.get("a")!.lastIndex = 2;
console.log(m.get("a")!.lastIndex, m);
class H {
  re = /b/g;
}
const h = new H();
h.re.lastIndex = 1;
console.log(h);
''',
'inter':'''class Mid extends RegExp {}
class Low extends Mid {
  tag = "t";
}
const l: RegExp = new Low("q", "i");
console.log(l, String(l), l.test("Q"));
console.log(new Mid("z"));
console.log([new Low("q")], "%o", new Map([[1, new Mid("m")]]));
''',
'extmap':'''class Names extends Map<string, number> {}
const n = new Names([["a", 1]]);
console.log(n, /a/g, /a/);
class B {}
class C extends B {}
console.log(new C(), new B(), /b/);
''',
'json_any':'''class P {
  constructor(public n: number) {}
  get twice(): number {
    return this.n * 2;
  }
  go(): string {
    return "go" + this.n;
  }
}
const x: any = JSON.parse('{"a":{"b":[1,{"c":2}]}}');
console.log(x.a.b[1].c, x.a.b.length, x.zz?.y);
const held: any[] = [new P(2)];
console.log(held[0].twice, held[0].go(), held[0].n);
const c: any = structuredClone({ p: 1, q: [2] });
console.log(c.q[0], c.p);
''',
'caught':'''class E1 extends Error {
  code = 5;
  get kind(): string {
    return "k" + this.code;
  }
}
function boom(n: number): void {
  if (n > 0) {
    throw new E1("m");
  }
  throw { code: 7, kind: "o" };
}
for (const n of [1, 0]) {
  try {
    boom(n);
  } catch (e: any) {
    console.log(e.code, e.kind, e.message);
  }
}
Promise.reject(new E1("r")).catch((e: any) => console.log(e.kind));
''',
'gen':'''class P {
  constructor(public n: number) {}
  get twice(): number {
    return this.n * 2;
  }
}
function* g(): Generator<any> {
  yield new P(1);
  yield { twice: 5 };
}
for (const v of g()) {
  console.log(v.twice);
}
const it: any = g();
console.log(it.next().value.twice, it.next().value.twice, it.next().done);
''',
'rec_view':'''interface Conf {
  a: number;
  b?: string;
}
const c: Conf = { a: 1 };
const r = c as unknown as Record<string, any>;
r["b"] = "x";
r.a += 1;
console.log(c, Object.keys(r), "b" in r, r);
delete r["b"];
console.log(c.b, Object.entries(r));
''',
'rec_generic':'''function list<T>(r: Record<string, T>): string {
  return Object.entries(r).map(([k, v]) => `${k}=${v}`).join();
}
function put(r: Record<string, unknown>, k: string, v: unknown): void {
  r[k] = v;
}
class Shape {
  n = 1;
}
const s = new Shape();
put(s as unknown as Record<string, unknown>, "n", 4);
console.log(s.n, list({ a: 1, b: 2 }), list(s as unknown as Record<string, number>));
''',
'rec_fnprops':'''function f(): number {
  return 1;
}
const r: Record<string, () => number> = { f };
const a: any = r;
a.f.tag = 3;
console.log((f as any).tag, r.f());
const v = { f } as Record<string, any>;
v.f.other = 4;
console.log((f as any).other, Object.keys(f));
''',
'rec_plain':'''const r: Record<string, number> = {};
r.b = 1;
r["a"] = 2;
r[1] = 3;
console.log(r, Object.keys(r), "a" in r, r.zz, JSON.stringify(r));
delete r.b;
for (const k in r) {
  console.log(k, r[k]);
}
const g = { ...r, c: 5 };
console.log(g, Object.values(g), structuredClone(r));
''',
'groups':'''const m = "2024-05".match(/(?<y>\\d+)-(?<m>\\d+)/);
console.log(m?.groups?.y, m!.groups!["m"], m);
const g: Record<string, string> = m!.groups!;
g.z = "q";
console.log(Object.keys(g), { ...g });
for (const x of "a1b2".matchAll(/(?<l>[a-z])(?<d>\\d)/g)) {
  console.log(x.groups, x.index, x[1]);
}
console.log("ab".replace(/(?<p>a)/, (all, p, at, str, gr) => `${all}${p}${at}${str}${JSON.stringify(gr)}`));
''',
'proxy':'''const t: Record<string, number> = { a: 1 };
const p = new Proxy(t, {
  get(o, k) {
    return k in o ? (o as any)[k] : 42;
  },
  set(o, k, v) {
    (o as any)[k] = v * 2;
    return true;
  },
});
p.b = 4;
console.log(p.a, p.b, p.zz, t);
''',
'round_late':'''interface Opts {
  size: number;
}
class Late {
  constructor(private v: unknown) {}
  get size(): number {
    return (this.v as Opts).size;
  }
}
function make(n: number): unknown {
  return n > 0 ? new Late(make(n - 1)) : { size: 9 };
}
const o = make(3) as Opts;
console.log(o.size, (make(0) as any).size);
const f: (x: any) => any = (x) => x.size;
console.log([make(1), make(2)].map(f), /a/.test("a"));
''',
'text_concat':'''class T {
  constructor(public n: number) {}
  toString(): string {
    return "T" + this.n;
  }
  concat(x: string): string {
    return "C" + this.n + x;
  }
}
const xs: unknown[] = [new T(1), "s", 3, /r/g];
console.log(xs.join("|"), `${xs[0]}`, String(xs));
const a: any = xs[0];
console.log(a.concat("z"), ("q" as any).concat("w"));
''',
'typed_sub':'''class V extends Uint8Array {}
const v = new V([1, 2, 3]);
console.log(v.map((x) => x * 2), v.slice(1), v.subarray(1).length, v.filter((x) => x > 1));
const f = new Float32Array([1.5, 2]);
console.log(f.map((x) => x + 1), f.slice(1));
''',
'prom_sub':'''class M extends Set<RegExp> {}
const m = new M([/a/g]);
for (const r of m) {
  r.lastIndex = 1;
}
console.log(m, [...m][0].lastIndex);
const o = { re: /k/g, get x() { return this.re.lastIndex; } };
o.re.lastIndex = 3;
console.log(o.x, o);
''',
'split':'''class Sp extends RegExp {
  override [Symbol.split](s: string, n?: number): string[] {
    return ["own", ...super[Symbol.split](s, n)];
  }
}
console.log("a,b".split(new Sp(",")), "a,b".split(/,/));
console.log("aXbX".replaceAll(/x/gi, "-"), "abc".search(/c/), "abab".match(/a/g));
''',
}
import os
for k,v in P.items(): open(f'p/{k}.ts','w').write(v)
print(len(P))
C='''class P {
  constructor(public n: number) {}
  get twice(): number {
    return this.n * 2;
  }
  set twice(v: number) {
    this.n = v / 2;
  }
  go(): string {
    return "go" + this.n;
  }
  get length(): number {
    return this.n;
  }
}
'''
Q={
'caught':P['caught'].replace('throw { code: 7, kind: "o" };','throw new E1("other");').replace('catch (e: any)','catch (e)').replace('console.log(e.code, e.kind, e.message)','const x: any = e;\n    console.log(x.code, x.kind, x.message)'),
'groups':P['groups'].replace('"2024-05".match(/(?<y>\\d+)-(?<m>\\d+)/)','/(?<y>\\d+)-(?<m>\\d+)/.exec("2024-05")').replace('console.log("ab".replace(/(?<p>a)/, (all, p, at, str, gr) => `${all}${p}${at}${str}${JSON.stringify(gr)}`));\n',''),
'li_any':'const re = /a/g;\nconst a: any = re;\na.lastIndex = "3";\nconsole.log(re.lastIndex);\na["lastIndex"] = 2;\nconsole.log(re.lastIndex, a.lastIndex);\nconst k: string = ["lastIndex"][0];\na[k] = 5;\nconsole.log(re.lastIndex, Reflect.get(re, "lastIndex"));\n',
'thenable':'class Th {\n  then(ok: (v: number) => void): void {\n    ok(5);\n  }\n}\nconst t: any = new Th();\nconsole.log(await t);\nconst u: unknown = new Th();\nconsole.log(await u, await Promise.resolve(t));\nconsole.log(await Promise.all([t, 1]));\n',
'reflect':C+'const p = new P(3);\nconsole.log(Reflect.get(p, "twice"), Reflect.has(p, "go"), Reflect.has(p, "zz"));\nconsole.log(Object.entries(p), Object.keys(p));\n',
'reflectset':C+'const p = new P(3);\nReflect.set(p, "twice", 10);\nconsole.log(p.n);\n',
'arrlike':C+'const x: any = { length: 2, 0: "a", 1: "b" };\nconsole.log(Array.from(x), Array.from({ length: 2 }, (_, i) => i));\n',
'iterany':'class It {\n  *[Symbol.iterator](): Generator<number> {\n    yield 1;\n    yield 2;\n  }\n}\nconst x: any = new It();\nconsole.log(Array.from(x), [...(x as Iterable<number>)], new Set(x as Iterable<number>));\n',
'inspect':C+'const xs: unknown[] = [new P(1), { a: new P(2) }, [new P(3)]];\nconsole.log(xs);\nconsole.log("%s %o %j", "a", { b: 1 }, { c: 2 });\n',
'jsonget':C.replace('get length(): number {\n    return this.n;\n  }\n','toJSON(): unknown {\n    return { t: this.twice };\n  }\n')+'const x: unknown = { a: [new P(1)], b: new P(2) };\nconsole.log(JSON.stringify(x), JSON.stringify([x], null, 1));\n',
'clone':C+'const c = structuredClone({ p: [1, { q: 2 }], m: new Map([[1, /a/g]]) });\nconsole.log(c);\nconst x: unknown = c;\nconsole.log(structuredClone(x));\n',
'anyre':'const re: any = /(\\d)(?<k>[a-z])/g;\nconst fn: any = (m: string, d: string, k: string) => k + d;\nconst s: any = "1a2b";\nconsole.log(s.replace(re, fn), s.match(re), s.search(re), s.split(re));\nconsole.log(re.lastIndex, re.source, re.flags, re.exec("1a").groups.k);\n',
'reonlystd':'function use(p: any, s: string): string {\n  return s.replace(p, (m: string) => `<${m}>`);\n}\nconsole.log(use(/b/g, "abab"), use("a", "abab"));\n',
'sortany':C+'const xs: any[] = [new P(3), new P(1)];\nxs.sort((a, b) => a.n - b.n);\nconsole.log(xs.map((x) => x.twice), xs.toSorted((a, b) => b.twice - a.twice).map((x) => x.go()));\n',
'recsub':'class R extends RegExp {\n  constructor(s: string) {\n    super(s, "g");\n  }\n  extra(): number {\n    return this.lastIndex;\n  }\n}\nconst x: any = new R("a");\nx.lastIndex = 2;\nconsole.log(x.extra(), x, x.constructor.name);\nconst r: Record<string, R> = { a: new R("q") };\nr.a.lastIndex = 4;\nconsole.log(r, r.a.extra());\n',
'recviewstd':'interface C {\n  a: number;\n}\nfunction dump(r: Record<string, unknown>): string {\n  return Object.keys(r).sort().join() + JSON.stringify(r);\n}\nconst c: C = { a: 1 };\nconsole.log(dump(c as unknown as Record<string, unknown>), dump({ z: 1, y: "q" }));\n',
'recclassval':C+'const r: Record<string, P> = { x: new P(1) };\nr["y"] = new P(2);\nconsole.log(r, r.x.twice, Object.values(r).map((p) => p.go()));\nconst u: Record<string, unknown> = r;\nconsole.log((u.x as P).twice, u);\n',
'eventish':'type H = (...a: any[]) => void;\nclass Em {\n  hs: Record<string, H[]> = {};\n  on(k: string, h: H): void {\n    (this.hs[k] ??= []).push(h);\n  }\n  emit(k: string, ...a: any[]): void {\n    for (const h of this.hs[k] ?? []) {\n      h(...a);\n    }\n  }\n}\nconst e = new Em();\ne.on("a", (x, y) => console.log(x.n, y));\ne.emit("a", { n: 1 }, /z/);\n',
'spreadview':'class S {\n  n = 1;\n  m = "x";\n}\nconst o: any = { ...new S(), k: /a/ };\nconst r: Record<string, any> = { ...o };\nr.q = 1;\nconsole.log(o, r, Object.assign({}, r));\n',
'viewfn':'interface Api {\n  run: (n: number) => number;\n}\nconst api: Api = { run: (n) => n + 1 };\nconst v = api as unknown as Record<string, any>;\nv.run.label = "L";\nconsole.log((api.run as any).label, v.run(1), Object.keys(v));\nv.run = (n: number) => n * 10;\nconsole.log(api.run(2), (api.run as any).label);\n',
}
P.update(Q)
for k,v in P.items(): open(f'p/{k}.ts','w').write(v)
print(len(P))
