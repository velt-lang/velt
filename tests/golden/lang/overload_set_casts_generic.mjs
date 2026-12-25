// Casts between overload sets of generic signatures (#5461): the signature with the same bounds is
// taken, also where results are written with conditional types.
function sig(t) { return t; }
const f = function (i, name) { return i; };
const g1 = ((x, tag) => typeof x === 'object' ? x : [x]);
const g2 = g1;
console.log(g2(3).length, g2({ a: 7 }).a, g2('s')[0]);
const g3 = g1;
console.log(g3(3).length, g3({ a: 7 }).a, g3('s')[0]);
const u = g1;
const g4 = u;
console.log(g4(3).length, g4({ a: 7 }).a, g4('s')[0]);
const g5 = g1;
console.log(g5({ b: 1 }).b);
const g6 = g1;
console.log(g6({ b: 2 }).b);
const g7 = g1;
console.log(g7({ c: 9 }).c);
const m = new Map ();
function signal(t) {
  return made(t);
}
function made(t) {
  if (typeof t === "object") { return { a: t.a, $set(n) { m.set("set", n); } }; }
  return { value: t };
}
function createTrackingSignal(m) {
  return function (initial, name) {
    const s = made(initial);
    m.set(name ?? 'k' + m.size, s);
    return s;
  };
}
const g = createTrackingSignal(m);
const c = g(3);
c.value = 9;
console.log(c.value, m.size);
const o = g({ a: 1 });
o.$set({ a: 5 });
console.log(o.a, m.get("set").a);
const viaUnknown = createTrackingSignal(m);
console.log(viaUnknown("s").value, viaUnknown({ a: 2 }).a);
function conv(bx, x) { const c = bx; console.log(c([x, x])); const u = bx; const d = u; console.log(d([x])); return d(x); }
const bx = ((x, n) => Array.isArray(x) ? x.length : x);
console.log(conv(bx, 'hey'));
const nb = ((x, n) => Array.isArray(x) ? x.length : x);
console.log(conv(nb, 4));
const w = (x) => x;
const anyGen = w;
console.log(anyGen(4), anyGen('s'));
function gen(x, n) { return n === undefined ? x : [x]; }
const gg = gen;
console.log(gg(1), gg('a', 1)[0]);
const hh = gen;
const ii = hh;
console.log(ii(1), ii('a', 1)[0]);
const jj = gen;
console.log(jj(1), jj('a', 1)[0]);
const uu = hh;
const kk = uu;
console.log(kk(1), kk('a', 1)[0]);
