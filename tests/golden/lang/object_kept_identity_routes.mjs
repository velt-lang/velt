// The Node twin of tests/golden/lang/same2.velt (the same program without its types).
let a = null;
const getA = ()=>a ??= {
    an: 1
  };
let b = null;
const getB = ()=>b ??= {
    bn: 1
  };
let c = null;
const getC = ()=>c ??= {
    cn: 1
  };
const ds = [
  {
    dn: 1
  },
  null,
  {
    dn: 1
  }
];
let e = null;
const getE = ()=>e ??= {
    en: 1
  };
let ff = null;
const getFF = ()=>ff ??= {
    a: {
      fn: 1
    },
    b: {
      fn: 2
    },
    n: 1
  };
const gens = new Map();
function* all() {
  yield gens.get("x") ?? null;
  yield gens.get("x") ?? null;
}
let h;
function param(x) {
  return x;
}
class Node2 {
  t = {
    v: {
      tn: 1
    },
    w: 2
  };
  get v() {
    return this.t.v;
  }
}
function main() {
  const x = getA();
  const y = getA();
  console.log("unknown", x === y);
  const p = getB();
  const q = getB();
  console.log("any", p === q, p === getB());
  const i = getC();
  const j = getC();
  console.log("iface", i === j, i === getC());
  console.log("find", ds.find((d)=>d !== null) === ds[0], ds[0] === ds[2], ds.indexOf(ds[2]), ds.filter((d)=>d === ds[0]).length);
  const { an } = getA();
  const copy = {
    ...getE()
  };
  console.log("spread", copy === getE(), an);
  const { a: fa, b: fb } = getFF();
  console.log("destructure", fa === getFF().a, fb === getFF().b, fa === fb);
  gens.set("x", {
    gn: 1
  });
  const seen = [
    ...all()
  ];
  console.log("gen", seen[0] === seen[1], seen[0] === gens.get("x"));
  h = {
    hn: 1
  };
  console.log("param", param(h) === param(h), param(h) === h);
  const n = new Node2();
  console.log("getter", n.v === n.v, n.v === n.t.v);
}
main();
