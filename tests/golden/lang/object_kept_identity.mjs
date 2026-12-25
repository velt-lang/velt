// The Node twin of tests/golden/lang/same.velt (the same program without its types).
let a = null;
const lazyA = ()=>a ??= {
    an: 1
  };
let b;
function onceB() {
  if (!b) {
    b = {
      bn: 2
    };
  }
  return b;
}
function lazy(make) {
  let kept = null;
  return ()=>{
    if (kept === null) {
      kept = make();
    }
    return kept;
  };
}
const cache = new Map();
function get(k) {
  let e = cache.get(k);
  if (!e) {
    cache.set(k, e = {
      p: {
        pn: 1
      },
      hits: 0
    });
  }
  return e.p;
}
const byKey = new Map();
function cached(k) {
  const found = byKey.get(k);
  if (found) {
    return found;
  }
  const made = {
    dn: k
  };
  byKey.set(k, made);
  return made;
}
class Holder {
  one = null;
  static two = null;
  get value() {
    return this.one ??= {
      fx: 1
    };
  }
  method() {
    if (this.one === null) {
      this.one = {
        fx: 2
      };
    }
    return this.one;
  }
  static shared() {
    return Holder.two ??= {
      fx: 3
    };
  }
}
let g = null;
function inner() {
  if (!g) {
    g = {
      v: {
        gn: 1
      }
    };
  }
  return g.v;
}
let pair = null;
function first() {
  if (!pair) {
    pair = [
      {
        hn: 1
      },
      2
    ];
  }
  return pair[0];
}
let either = null;
function one() {
  if (!either) {
    either = {
      kind: "i",
      n: 1
    };
  }
  return either;
}
const slots = [
  null,
  null
];
function slot(i) {
  return slots[i] ??= {
    kn: i
  };
}
let l = null;
async function later() {
  await Promise.resolve();
  if (!l) {
    l = {
      ln: 1
    };
  }
  return l;
}
let m = null;
const getM = ()=>m ??= {
    mn: 1
  };
let n = null;
const getN = ()=>n ??= {
    nn: 1
  };
function same(x, y) {
  return x === y;
}
let o = null;
const getO = ()=>o ??= {
    on: 1
  };
function indexIn(xs, x) {
  return xs.indexOf(x);
}
let q = null;
const getQ = ()=>q ??= {
    qn: 1
  };
const wrap = {
  more: 1
};
function optional() {
  if (!wrap.r) {
    wrap.r = {
      rn: 1
    };
  }
  return wrap.r;
}
let s = null;
const getS = ()=>s ??= {
    sn: 1
  };
function which(x) {
  switch(x){
    case getS():
      return "the one";
    default:
      return "another";
  }
}
async function main() {
  console.log("??=", lazyA() === lazyA(), lazyA() !== lazyA());
  const b1 = onceB();
  const b2 = onceB();
  console.log("if", b1 === b2, Object.is(b1, b2));
  const made = lazy(()=>({
      cn: 1,
      ok: true
    }));
  const other = lazy(()=>({
      cn: 1,
      ok: true
    }));
  console.log("closure", made() === made(), made() === other());
  console.log("map", get("a") === get("a"), get("a") === get("b"));
  console.log("map value", cached(1) === cached(1), cached(1) === cached(2));
  const h = new Holder();
  console.log("class", h.value === h.value, h.value === h.method(), Holder.shared() === Holder.shared());
  console.log("inside", inner() === inner());
  console.log("tuple", first() === first());
  console.log("union", one() === one());
  console.log("element", slot(0) === slot(0), slot(0) === slot(1));
  console.log("async", await later() === await later());
  console.log("array", [
    getM()
  ].includes(getM()), [
    getM(),
    getM()
  ].indexOf(getM()), [
    getM()
  ].includes({
    mn: 1
  }));
  console.log("generic", same(getN(), getN()), same(getN(), {
    nn: 1
  }), indexIn([
    getO()
  ], getO()));
  const seen = new Set([
    getQ(),
    getQ(),
    {
      qn: 1
    }
  ]);
  const counts = new Map([
    [
      getQ(),
      "kept"
    ]
  ]);
  console.log("keys", seen.size, seen.has(getQ()), counts.get(getQ()));
  console.log("field", optional() === optional());
  console.log("switch", which(getS()), which({
    sn: 1
  }));
}
await main();
