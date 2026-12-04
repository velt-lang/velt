// The Node twin of tests/golden/lang/void_variable.velt; its .out is what Node 22 prints.
function log(s) {
  console.log(s);
}

async function note(s) {
  console.log(s);
}

function take(x) {
  return typeof x;
}

function takeAny(x) {
  return String(x);
}

async function main() {
  const a = log("a");
  const b = await note("b");
  console.log(typeof a, a, typeof b, b);
  console.log(a === undefined, b == null, `${a}|${b}`, String(a));
  console.log(JSON.stringify({ a }), JSON.stringify([a]));
  console.log(take(a), takeAny(b));
  const xs = [a, b];
  console.log(xs.length, xs[0]);
  let c;
  c = log("c");
  c = log("c2");
  console.log(`${c}`, JSON.stringify([c]), typeof c);
  console.log(c);
  const d = [1, 2].forEach((x) => x);
  console.log(d);
  const e = a ?? "dflt";
  console.log(e);
  if (!a) console.log("falsy");
}

function wrap() {
  const r = log("w");
  return r;
}

async function more() {
  let r = log("a");
  r = log("b");
  console.log(r);
  const ok = Number("1") == 1;
  const t = ok ? log("t") : log("f");
  console.log(t);
  const f = () => {
    const inner = log("in");
    return typeof inner;
  };
  console.log(f(), wrap());
  const cap = log("cap");
  const g = () => cap;
  console.log(g());
  for (let i = 0; i < 2; i++) {
    const each = log("i" + i);
    console.log(each);
  }
}

function v() {
  const r = log("v");
  return r;
}

const w = () => {
  const r = log("w");
  return r;
};

const topv = log("top");
let topl = log("tl");

async function third() {
  console.log(topv === undefined, topv == null, topv, typeof topv);
  topl = log("tl2");
  console.log(topl === undefined, `${topl}`);
  let rc = log("rc");
  const fc = () => {
    rc = log("rc2");
  };
  fc();
  console.log(rc);
  let q = await note("q");
  const g = async () => {
    q = await note("q2");
  };
  await g();
  console.log(q);
  let s;
  s = undefined;
  s = log("s");
  console.log(s);
  v();
  w();
}

// A name bound to a value that is always `undefined` or `null` (a loop variable, a tuple
// element, a parameter) reads nothing from it: no error, as in TypeScript. `r || x` is `x`,
// after `r`. A `void` result written in an object or array literal is `undefined`.
function first([a]) {
  return a;
}

async function fourth() {
  const us = [undefined];
  for (const u of us) console.log(u);
  const ns = [null];
  for (const n of ns) console.log(n);
  const m = new Map();
  m.set("k", undefined);
  for (const [k, mv] of m) console.log(k, mv);
  console.log(first([undefined]));
  const r = log("r4");
  for (const x of [r, r]) console.log(x);
  for (const [i, x] of [r].entries()) console.log(i, x);
  console.log(r || 5);
  const t = r || "o";
  console.log(t, r && "a", r ?? "d");
  const o = { k: log("k"), w: await note("w") };
  console.log(o.k === undefined, o.k == null, o.w === undefined);
  const a = [log("a0"), await note("a1")];
  console.log(a[0] === undefined, a[1] === undefined, a.length);
}

// A `void` result written in an object or array literal stays a `void` there, as on its own:
// stored, compared, passed and pushed as one. Compared with `undefined` or `null` it is
// `undefined`, as in JavaScript.
function takesVoidField(o) {
  return 1;
}
function takesVoidFields(os) {
  return os.length;
}

function fifth() {
  const arr = [log("c")];
  arr.push(log("e"));
  arr.unshift(log("b"));
  console.log(arr.length, arr.indexOf(log("x")));
  const b2 = arr.concat([log("d")]);
  const b3 = [...arr, log("f")];
  console.log(b2.length, b3.length);
  const objs = [{ v: log("v1") }, { v: log("v2") }];
  console.log(objs.length, objs[1].v === undefined, objs[0].v === null);
  let o = { k: log("a") };
  o = { k: log("b") };
  console.log(o.k === undefined, o.k == null, o.k !== undefined, o.k != null);
  const a = [log("a")];
  const vs = a;
  console.log(vs.length, a[0] === undefined);
  console.log(takesVoidField({ k: log("t") }));
  const o2 = { k: log("o2") };
  console.log(takesVoidField(o2));
  const os = [{ k: log("os") }];
  console.log(takesVoidFields(os));
  const m = new Map();
  m.set("k", o2.k);
  console.log(m.size, m.has("k"));
}

// An element of a `void` array past its end is `undefined` too (the index is tested, the element
// isn't read), and a destructuring default over a `void` field or element always applies.
function defaultK() {
  const o = { k: log("k") };
  const { k = 5 } = o;
  return k;
}

function sixth() {
  const xs = [log("1"), log("2")];
  console.log(xs[0] === undefined, xs[5] === undefined, xs[5] == null, xs[5] === null);
  let i = 0;
  while (xs[i] === undefined && i < xs.length) {
    i++;
  }
  let n = 0;
  for (let j = 0; j < 4; j++) {
    if (xs[j] !== undefined) {
      n++;
    }
  }
  console.log(i, n, xs[i + 3] != null);
  const { d = "dd" } = { d: log("d") };
  console.log(d, defaultK());
  for (const { v = 1 } of [{ v: log("v") }]) {
    console.log(v);
  }
  console.log([{ v: log("m") }].map(({ v = 2 }) => v).join(","));
  const [{ w = 3 }] = [{ w: log("w") }];
  const {
    a: { b = 4 },
  } = { a: { b: log("b") } };
  console.log(w, b);
}

async function all() {
  await main();
  await more();
  await third();
  await fourth();
  fifth();
  sixth();
}

all();
