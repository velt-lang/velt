// The type of `x || a` with `a: any` spreads by inference (#5458): to results, fields, elements, type
// arguments, closures, defaults and variables. What takes no `any` converts it to the type of `x`
// there. Its Node twin is the `.mjs`.
const s = "";
const z = 0;
const t = { nm: "nm", n: 2, x: 1, xs: [3, 1, 2], o: { k: 1 } };
const nx = [null, [1]][0];
                       
const nk = [null, { k: 2 }][0];

function str(x) {
  return x + "!";
}

function strs(x) {
  return x.length;
}

function obj(x) {
  return x.a;
}

const list = ["a", "b", "c"];

class C {
  p = s || t.nm;
  n = z || t.n;
  m() {
    return s || t.nm;
  }
  get g() {
    return s || t.nm;
  }
  static st = s || t.nm;
}

const c = new C();
console.log(str(c.p), list[c.n], c.m().length, str(c.g), C.st.length, c.p.toUpperCase());
c.p = "new";
console.log(c.p);
switch (c.p) {
  case "new":
    console.log("n");
}
c.n += 2;
console.log(c.n);

{
  function f(v) {
    return s || v.nm;
  }
  console.log(str(f(t)), f(t).length, f({ nm: 5 }));
  switch (f(t)) {
    case "nm":
      console.log("m");
  }
  const r = f(t);
  console.log(list.indexOf(r), r.toUpperCase());
  function g(v) {
    return z || v.n;
  }
  console.log(list[g(t)], g(t) + 1);
}

{
  const o = { a: s || t.nm, n: z || t.n, l: nx || t.xs };
  console.log(obj(o), o.a.length, list[o.n], o.l.map((x) => x + 1));
  switch (o.a) {
    case "nm":
      console.log("m");
  }
  const o2 = { a: s || t.x };
  console.log(o2.a, o2);
  const { a, n } = o;
  console.log(a.padEnd(3), list[n]);
}

{
  const a = [s || t.nm, "k"];
  console.log(strs(a), a.map((q) => q.length), a.indexOf("k"));
  for (const q of a) {
    switch (q) {
      case "k":
        console.log("k");
        break;
      default:
        console.log("d", q.length);
    }
  }
  const b = [s || t.x, s || t.nm];
  console.log(b, b.length);
  const l3 = [s || t.nm];
  console.log(l3);
}

{
  function id (x) {
    return x;
  }
  console.log(id(s || t.nm).length, id(s || t.x), str(id(s || t.nm)));
  class Box {
    v;
    constructor(v) {
      this.v = v;
    }
    get() {
      return this.v;
    }
  }
  const b = new Box(s || t.nm);
  console.log(b.get().length, str(b.get()), b.v);
  const b2 = new Box(s || t.nm);
  console.log(b2.get());
}

{
  const f = () => s || t.nm;
  console.log(str(f()), f().length, list[(() => z || t.n)()]);
  const fs = [f];
  console.log(fs[0]());
  function run(h) {
    return h();
  }
  console.log(run(f), run(() => s || t.nm));
  console.log([1, 2].map(() => s || t.nm).join(), [1, 2].map((i) => z || i).length);
  const ar = [1].map(() => s || t.nm);
  console.log(strs(ar));
}

{
  let v = s || t.nm;
  v = "later";
  console.log(v.length, str(v));
  v = s || t.x;
  console.log(v);
  let w = z || t.n;
  w += 1;
  w++;
  console.log(w, list[0]);
  let q = s || t.nm;
  q += "x";
  q += s || t.x;
  console.log(q, `${s || t.nm}-${s || t.x}`);
  let e = s || t.nm;
  e = e.trim();
  console.log(e);
}

{
  function d(a = s || t.nm, b = z || t.n) {
    return a + b;
  }
  console.log(d(), d("q"), d("q", 7));
  function d3({ p = s || t.nm }) {
    return p;
  }
  console.log(d3({}), d3({ p: "z" }));
}

{
  async function f(v) {
    await null;
    return s || v.nm;
  }
  const r = await f(t);
  console.log(str(r), r.length, list.includes(r));
  const p = f(t);
  console.log(await p);
  function* g() {
    yield s || t.nm;
  }
  for (const y of g()) {
    console.log(y.length);
  }
  const all = await Promise.all([f(t), f(t)]);
  console.log(strs(all), all);
}

{
  const m = new Map([["a", s || t.nm]]);
  console.log(m.get("a") .length, str(m.get("a")));
  const st = new Set([s || t.nm]);
  for (const q of st) {
    console.log(str(q));
  }
  const m2 = new Map([["a", s || t.nm]]);
  console.log(m2.size);
  const pr = Object.entries({ a: s || t.nm });
  console.log(pr[0][1].length);
  const tup = [s || t.nm, z || t.n];
  console.log(tup[0].length);
}

{
  const y = nk || t.o;
  console.log(y.k + 1, list[y.k]);
  const { k } = y;
  console.log(list[k]);
  const spread = { ...(nk || t.o), z: 1 };
  console.log(spread);
  const ob = y;
  console.log(ob.k);
  const ks = [nk || t.o];
  console.log(ks[0].k);
  console.log(Object.keys(y).length, "k" in y, y?.k, JSON.stringify(y));
}

{
  const x = s || t.nm;
  if (typeof x === "string") {
    console.log(x.length);
  }
  if (x) {
    console.log(str(x));
  }
  const u = x || "d";
  console.log(u.length, str(u));
  const v = x === "" ? "e" : x;
  console.log(str(v), v.length);
  console.log(x ?? "n", !x, x && x.length);
  const w = true ? x : "k";
  console.log(str(w));
  const n = x;
  console.log(n.length);
  let copy = x;
  copy = "c";
  console.log(copy.length);
}

{
  const r = { a: s || t.nm };
  console.log(r);
  const r2 = { ["k" + 1]: s || t.nm };
  console.log(r2);
  const nested = { i: { a: s || t.nm } };
  console.log(obj(nested.i), nested.i.a.length);
  const arrs = [[s || t.nm]];
  console.log(strs(arrs[0]), arrs[0][0].length);
  const fnO = { f: () => s || t.nm };
  console.log(fnO.f().length);
               
              
   
  const i1 = { a: s || t.nm };
  console.log(i1.a);
  const os = [{ a: s || t.nm }];
  console.log(obj(os[0]), os.map((q) => q.a.length));
}

{
  const sorted = (nx || t.xs).slice().sort((a, b) => a - b);
  console.log(
    sorted,
    (nx || t.xs).length,
    (nx || t.xs)[1],
    [...(nx || t.xs), 9],
    (nx || t.xs).some((x) => x == 3),
    (nx || t.xs).find((x) => x > 2),
    Math.max(...(nx || t.xs)),
    (nx || t.xs).fill(0),
    (s || t.nm).match(/n/) .length,
  );
  const [p0, p1] = nx || t.xs;
  console.log(p0 + p1);
}
