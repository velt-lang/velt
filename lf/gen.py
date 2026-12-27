# programs where one fact's round could turn another's: a stopped conversion (fills) beside left-out fields, copies of records, deleted props
P={
'left_fill':'''interface Slim { a: number; b?: string }
function pad(o: Slim): Slim { return { ...o, a: o.a + 1 }; }
const wide = { a: 1, b: "x", c: true };
const s: Slim = pad(wide);
console.log(JSON.stringify(s), Object.keys(s).length, "c" in s);
''',
'left_fill_write':'''interface Slim { a: number }
interface More { a: number; b?: string }
const wide = { a: 1, c: true };
const copy: Slim = { ...wide };
function set(m: More): void { m.b = "set"; }
set(copy as More);
console.log(JSON.stringify(copy), JSON.stringify(wide));
''',
'left_then_named':'''interface Slim { a: number }
interface More { a: number; b?: string }
const wide = { a: 1, b: "own", c: true };
const copy: Slim = { ...wide };
const m = copy as More;
m.b = "two";
console.log(m.b, JSON.stringify(copy), Object.keys(copy).join());
''',
'copy_fill':'''type R1 = Record<string, number>;
type R2 = Record<string, number | string>;
function put(r: R2): void { r["z"] = "s"; }
const r: R1 = { x: 1 };
put(r);
interface A { a: number } interface B { a: number; n?: number }
const a: A = { a: 1 }; const b: B = a; b.n = 3;
console.log(JSON.stringify(r), JSON.stringify(a), a === b);
''',
'del_fill':'''interface A { a: number; k?: string } interface B { a: number; k?: string; n?: number }
const a: A = { a: 1, k: "k" }; const b: B = a; delete b.k; b.n = 2;
console.log(JSON.stringify(a), "k" in a, "n" in a);
''',
'frozen_left':'''interface Slim { a: number }
const wide = { a: 1, c: [1] };
const s: Slim = Object.freeze({ ...wide });
try { (s as { a: number }).a = 5; } catch (e) { console.log((e as Error).name); }
console.log(JSON.stringify(s), Object.isFrozen(s));
''',
'made_fill':'''interface Shape { kind: string } interface Round extends Shape { r: number }
function isRound(s: Shape): s is Round { return "r" in s; }
const s: Shape = { kind: "sq" };
console.log(isRound(s));
function make(): Round { return { kind: "c", r: 2 }; }
const t: Shape = make(); if ("r" in t) console.log((t as Round).r);
interface A { a: number } interface B { a: number; n?: number }
const a: A = { a: 1 }; const b: B = a; b.n = 3; console.log(JSON.stringify(a));
''',
'static_view':'''class K { static n = 3; m = 1; }
const a: any = K; console.log(a.n);
interface A { a: number } interface B { a: number; n?: number }
const x: A = { a: 1 }; const y: B = x; y.n = 4; console.log(JSON.stringify(x));
type R2 = Record<string, number | string>; const r: Record<string, number> = { q: 1 }; const w: R2 = r; w["k"] = "v"; console.log(JSON.stringify(r));
''',
'union_ret':'''type T = { t: "a"; v: number } | { t: "b"; w?: string };
function mk(n: number) { return n ? { t: "a" as const, v: 1 } : { t: "b" as const, w: "x" }; }
const x: T = mk(1); if (x.t === "a") x.v = 5; console.log(JSON.stringify(x));
interface A { a: number } interface B { a: number; n?: number }
const a: A = { a: 1 }; const b: B = a; b.n = 3; delete b.n; console.log(JSON.stringify(a));
''',
}
import os
for n,s in P.items(): open(f'/home/user/b/lf/t/{n}.velt','w').write(s); open(f'/home/user/b/lf/t/{n}.ts','w').write(s)
