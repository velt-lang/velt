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

async function all() {
  await main();
  await more();
  await third();
}

all();
