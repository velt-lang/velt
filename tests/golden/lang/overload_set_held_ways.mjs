// The ways an overload set gets into an `any`: through generic code, a base class, containers, an
// interface and a `catch`. Each holds the function the set was made from.
const f = ((x) => x);
class Box { v; constructor(v) { this.v = v; } any() { return this.v; } }
class SB extends Box { }
const b = new Box(f); const u = b.any(); console.log(u(1));
const sb = new SB(f); const w = sb.any(); console.log(w('w'));
function hold(x) { return x; }
const h = hold(f); console.log(h(4));
const it = [f, f];
for (const g of it) console.log(g(2));
const a = it; for (const g of a) console.log(g('q'));
const m = new Map ([['k', f]]); const ma = m; console.log(ma.get('k')(7));
const st = new Set ([1]); console.log([...st].map((x) => f(x)).join());
                          const ho = { s: f }; const ha = ho; console.log((ha).s(5));
const tup = [f, 1]; const ta = tup; console.log(ta[0]('t'));
const arr = [f]; const e = arr.entries(); const ea = [...e]; console.log(ea[0][1](8));
class A { get() { return f; } }
const hh = new A();
const ah = hh; console.log(ah.get()("z"));
try { throw f; } catch (e) { console.log((e)(3)); }
