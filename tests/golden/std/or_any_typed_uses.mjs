// Programs that use `x || a` with `x: T` and `a: any` as a `T` (#5458): what takes no `any` yet
// converts it where it is used, in `switch`, an index, a loop, a callback, a method. Its Node twin
// is the `.mjs`.
const s = "";
const e = "e";
const z = 0;
const t = { nm: "nm", n: 2, xs: [3, 1, 2], b: true, o: { k: 1 }, f: (x) => x + 1 };
const rec = { nm: 4 };
const list = ["a", "b", "c"];

function str(x) {
  return x + "!";
}

function num(x) {
  return x * 2;
}

                       
const nk = [null, { k: 2 }][0];
const nx = [null, [1]][0];

{
  for (const c of s || t.nm) {
    console.log(c);
  }
}

{
  switch (s || t.nm) {
    case "nm":
      console.log("yes");
      break;
    case "q":
      console.log("q");
      break;
    default:
      console.log("no");
  }
}

{
  switch (z || t.n) {
    case 2:
      console.log("two");
      break;
    default:
      console.log("no");
  }
}

{
  console.log(rec[s || t.nm]);
}

{
  console.log(
    "xnmx".includes(s || t.nm),
    "xnmx".indexOf(s || t.nm),
    "a-nm".split(s || t.nm).length,
    "nm".startsWith(s || t.nm),
  );
}

{
  console.log(
    list[z || t.n],
    list.slice(z || t.n),
    list.indexOf(s || t.nm),
    list.includes(s || t.nm),
  );
}

{
  console.log(
    (nx || t.xs).map((x) => x + 1),
    (nx || t.xs).filter((x) => x > 1).length,
    (nx || t.xs).reduce((a, b) => a + b, 0),
  );
}

{
  for (const x of nx || t.xs) {
    console.log(x + 1);
  }
}

{
  const m = new Map ();
  m.set(s || t.nm, z || t.n);
  console.log(m.get(s || t.nm), m.size);
}

{
  let v = s || t.nm;
  v = "other";
  console.log(str(v), v.length);
  v += "x";
  console.log(v);
}

{
  const w = s || t.nm;
  const { length } = w;
  console.log(length);
  const [c0] = w;
  console.log(c0);
}

{
  console.log(
    str(s || t.nm),
    num(z || t.n),
    Math.max(z || t.n, 1),
    parseInt(s || t.nm),
    Number(s || t.nm),
    new Date(z || t.n).getTime(),
  );
}

{
  console.log(
    [...(s || t.nm)],
    Array.from(s || t.nm),
    Object.keys(nk || t.o),
    (nk || t.o).k + 1,
    JSON.stringify(nk || t.o),
  );
}

{
  console.log(
    (s || t.nm) === "nm",
    (s || t.nm) == "nm",
    (s || t.nm) !== "x",
    (s || t.nm) < "z",
    (z || t.n) === 2,
    (z || t.n) >= 2,
    (z || t.n) & 3,
    (z || t.n) ** 2,
    (z || t.n) % 2,
    -(z || t.n),
    ~(z || t.n),
  );
}

{
  const a = [s || t.nm, "k"];
  console.log(a.join(), a.map((q) => q.length));
  const o = { a: s || t.nm };
  console.log(o.a.length);
  const l2 = a;
  console.log(l2.length);
}

{
  class C {
    p;
    constructor(p) {
      this.p = p;
    }
  }
  console.log(new C(s || t.nm).p);
  const g = () => s || t.nm;
  console.log(g().length);
  const h = () => s || t.nm;
  console.log(h().length);
}

{
  let q = "i";
  q = s || t.nm;
  console.log(q);
  const st = new Set([s || t.nm]);
  console.log(st.has("nm"), st.size);
  console.log(
    (s || t.nm).replace("n", "m"),
    (s || t.nm).padEnd(4, "."),
    (s || t.nm).charCodeAt(0),
    (s || t.nm)[0],
    (s || t.nm).at(-1),
  );
}

{
  const r = /n/.test(s || t.nm);
  console.log(r);
  console.log((s || t.nm).match(/m/) !== null);
  console.log((s || t.nm).replace(/n/g, (y) => y + y));
}

{
  const k = z || t.n;
  for (let i = 0; i < k; i++) {
    console.log(i);
  }
  const arr = new Array(k).fill(0);
  console.log(arr.length);
  console.log("ab".repeat(k), (1.234).toFixed(k), k.toFixed(1), k.toString(2));
}

{
  if (nk && t.o) {
    console.log("a");
  }
  const y = (nk || t.o);
  console.log(y.k);
  const y2 = nk || t.o;
  console.log(y2.k);
  const { k: kk } = nk || t.o;
  console.log(kk);
  console.log((nk || t.o)?.k);
}

{
  const p = Promise.resolve(s || t.nm);
  console.log(await p);
  console.log("nm" in rec, (s || t.nm) in rec, delete rec[s || t.nm], Object.keys(rec).length);
}

{
  function gen (x, d) {
    return x ?? d;
  }
  console.log(gen(s || t.nm, "d"));
  const tup = [s || t.nm, z || t.n];
  console.log(tup);
  console.log(e && t.nm, (e && t.nm).length, typeof (e && t.n));
  rec[s || t.nm] = 9;
  rec[s || t.nm]++;
  console.log(rec);
}

{
  console.log(
    (s || t.nm || "zz").length,
    ((s || t.nm)).length,
    (s || t.nm) .length,
    s || (t.nm).length,
    `${s || t.nm}`,
    "a" + (s || t.nm),
    (s || t.nm).concat("b", "c"),
  );
  console.log((s || t.nm).split("").reverse().join(""), encodeURIComponent(s || t.nm));
}

{
  const fn = (nk ? null : null) || t.f;
  console.log(fn(1));
  const cb = [null, (x) => x][0];
  const f2 = cb || t.f;
  console.log(f2(1));
  console.log((cb || t.f)(2));
  console.log([1, 2].map(cb || t.f));
  const ob = { m: cb || t.f };
  console.log(ob.m(3));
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
  );
}
