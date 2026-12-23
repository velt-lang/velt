// `x || a` with `x: T` and `a: any` is `a`'s value as it is (#5458), as in TypeScript, where the type is
// `any`: also in a chain, a condition, `??`, `&&`, the assignments `||=`, `&&=` and `??=`, and as an
// argument. A typed target converts it, and so does an `x` of an array or object type, which stays that
// type. Its Node twin is the `.mjs`.
{
  const s = "";
  const f = "full";
  const t = { x: 1, o: { k: 2 }, n: null, z: 0, s: "str" };
  console.log(s || t.y, s || t.x, s || t.o.k, s || t.n, f || t.x, s || t.s);
  const n = s || t.y;
  console.log(n === undefined, typeof (s || t.x), typeof (f || t.x));
}

{
  const t = { x: 1, y: "s", n: null };
  function f(a, b, c, d, e) {
    console.log(a || t.x, b || t.y, c || t.y, d || t.x, e || t.y);
    console.log(a || t.nope, b || t.n, c || t.n, (d || t.n) === null || d, e || t.nope);
  }
  f(undefined, 0, false, null, null);
  f("", 0, false, new Date(0), 0);
  f("a", 2, true, new Date(0), 3);
}

{
  const t = { x: 1, nm: "nm", f: (n) => n + 1 };
  function name(b, v) {
    const r = b.component || (v.type).__islandId || (v.type).__name;
    return r;
  }
  console.log(
    name({ component: "c" }, { type: {} }),
    name({}, { type: { __islandId: 5 } }),
    name({}, { type: { __name: "N" } }),
    name({}, { type: {} }),
    name({ component: "" }, { type: { __islandId: "" } }),
  );
  const s = "";
  console.log(
    s || t.none || "end",
    s || t.x || "end",
    (s || t.none) ?? "nn",
    s || (t.none ?? "in"),
    (s || t).x,
    (s || t).f(2),
  );
}

{
  const t = { x: 1, nm: "nm" };
  const s = "";
  if (s || t.x) {
    console.log("yes");
  }
  if (!(s || t.none)) {
    console.log("no");
  }
  while (s || t.none) {
    break;
  }
  const c = s || t.none ? 1 : 2;
  console.log(c);
  console.log(!(s || t.x), !!(s || t.x), Boolean(s || t.none));
  const u = s || t.nm;
  console.log(u.length);
  function g(x) {
    return x.length;
  }
  console.log(g(s || t.nm));
  const o = { q: s || t.nm };
  console.log(o.q);
  const xs = [s || t.nm, "b"];
  console.log(xs.join());
  function r() {
    return s || t.nm;
  }
  console.log(r());
  console.log(`${s || t.x}`, (s || t.x) + 1);
}

{
  const t = { x: 1, nm: "nm", o: { p: 1 } };
  let a = "";
  a ||= t.nm;
  console.log(a);
  let b = "z";
  b &&= t.nm;
  console.log(b);
  let c = undefined;
  c ??= t.nm;
  console.log(c);
  let d = "";
  d ||= t.x;
  console.log(d);
  d &&= t.o;
  console.log(d.p);
  d = null;
  d ??= t.nm;
  console.log(d);
  const h = { s: "" };
  h.s ||= t.nm;
  h.u ??= t.nm;
  h.s &&= t.nm;
  console.log(h.s, h.u);
  let e = "k";
  e ||= t.x;
  console.log(e);
  let g = 0;
  g ||= t.x;
  console.log(g + 1);
  const v = (a = "") || t.x;
  console.log(v);
}

{
  const t = { x: 1, nm: "nm" };
  const o = [null, new Date(0)][1];
  const y = 3;
  const s = "s";
  const z = "";
  console.log(
    o && t.x,
    y && t.nm,
    s && t.x,
    z && t.x,
    z && t.nope,
    typeof (z && t.x),
    typeof (s && t.nope),
  );
  console.log(z ?? t.x);
  const m = [1, 2].map((i) => (i == 1 ? "" : "v") || t.x);
  console.log(m);
  const k = [""].find((q) => q == "x") || t.x;
  console.log(k);
}

{
  const s = "";
  const t = { x: 1, nm: " nm " };
  const c = false;
  const u = undefined;
  console.log((c ? s : t.x) + 1);
  console.log((c ? s : t.nm).trim());
  console.log((u ?? t.x) + 1);
  console.log((u ?? t.nm).trim());
  const w = c ? s : t.x;
  console.log(typeof w);
  const w2 = c ? s : t.x;
  console.log(w2);
  const w3 = s || t.x;
  console.log(w3);
}

{
  const s = "";
  const t = { x: 1, nm: " nm " };
  const v = s || t.nm;
  console.log(
    v.trim(),
    v.length,
    v
      .split("")
      .map((q) => q + "!")
      .join(""),
    v.trim().toUpperCase(),
  );
  for (const ch of s || t.nm) {
    console.log(ch);
  }
  console.log([...(s || t.nm)].length);
}

{
  const t = { x: 1, o: { k: 7, z: "zz" }, k2: { k: 3 }, l: [1, 2], f: () => 5 };
                         
  function f(
    a,
    b,
    c,
    e,
  ) {
    console.log((a || t.o).k, b || t.k2, c || t.l, e || t.f());
    const p = a || t.o;
    console.log(p.k, (b || t.o).k, (c || t.l).length);
    console.log((a || b || t.o).k);
  }
  f(null, undefined, null, undefined);
  f({ k: 1 }, { k: 2 }, [3], new Map([["a", 1]]));
  const o = { k: 9 };
  const q = o || t.o;
  console.log(q.k);
  const r = o && t.o;
  console.log(r.k);
}

{
  const t = { x: 1, nm: "nm", un: undefined };
  const s = "";
  function bad(l, g) {
    try {
      console.log(l, g());
    } catch (e) {
      console.log(l, e instanceof TypeError);
    }
  }
  const u1 = s || t.x;
  const u2 = s || t.un;
  const u3 = s || t.x;
  const u4 = s || t.x;
  const u5 = 0 || t.x;
  console.log(u1, u2, u3, u4, u5);
  function id (v) {
    return v;
  }
  console.log(id(s || t.x), [s || t.x, s || t.un], { a: s || t.x }, [...[s || t.x]]);
  let str = "q";
  str += s || t.x;
  str += s || t.un;
  console.log(str);
  let num = 1;
  num += 0 || t.x;
  console.log(num);
  const arrow = (v) => s || v.x;
  console.log(arrow(t), arrow({}));
  async function af(v) {
    return s || v.x;
  }
  console.log(await af(t));
  console.log((s || t.x) === 1, (s || t.x) == "1", (s || t.x) > 0, typeof (s || t.un));
  switch (s || t.x) {
    case 1:
      console.log("one");
  }
  const { nm } = (null) || t;
  console.log(nm);
  console.log(s || (t.x), JSON.stringify({ v: s || t.un, w: s || t.x }));
  console.log((s || t.nm) + (s || t.x), -(0 || t.x));
}

{
  const t = { x: 1, nm: "nm", f: () => 5, g: { h: 2 } };
  const u = [undefined, "a"][0];
  const nn = [null, 1][0];
  const call = () => 9;
  console.log(
    u ?? t.f(),
    u ?? call(),
    u ?? (t.zz || 4),
    u ?? t.zz ?? t.x,
    nn ?? t.nm,
    u ?? (t.g ? t.x : "q"),
    (u ?? t.g).h,
    u ?? t["x"],
  );
  const m = u ?? t.x;
  console.log(m);
  let v = u;
  v ??= t.x;
  console.log(v);
  let w = null;
  w ??= t.f();
  console.log(w);
  w ||= 0;
  w &&= t.g;
  console.log(w.h);
  class C {
    s = undefined;
    n = 0;
    a = 0;
  }
  const c = new C();
  c.a ||= t.x;
  c.n ||= t.x;
  c.s ||= t.nm;
  console.log(c.a, c.n, c.s);
  c.a &&= t.nm;
  c.n &&= t.f();
  console.log(c.a, c.n);
  const rec = {};
  rec["k"] ||= t.nm;
  console.log(rec);
  const recA = {};
  recA["k"] ||= t.x;
  recA["j"] ??= t.nm;
  console.log(recA);
  let z = "";
  z ||= t.x;
  console.log(z);
}

{
  const log = [];
  const L = (n, v) => {
    log.push(n);
    return v;
  };
  const S = (n, v) => {
    log.push(n);
    return v;
  };
  console.log(
    S("a", "") || L("b", 1),
    S("c", "x") || L("d", 1),
    S("e", "") || S("f", "") || L("g", 0) || L("h", 2),
    S("i", "") && L("j", 1),
    S("k", "y") && L("l", 1),
  );
  console.log(log.join());
  const fns = ["", "z"].map((q) => () => q || L("m", q.length));
  console.log(fns.map((f) => f()).join("|"));
  function* g() {
    yield "" || L("n", 3);
  }
  console.log([...g()]);
                          
  const es = ["", "a"];
  const e = es[0];
  console.log(e || L("o", 4));
  const bs = [0, 1];
  const big = bs[0];
  console.log(big || L("p", "s"));
  const bl = false;
  console.log(bl || L("q", "t"), bl && L("r", 1));
  const bx = undefined;
  console.log(bx || L("s", null));
}
