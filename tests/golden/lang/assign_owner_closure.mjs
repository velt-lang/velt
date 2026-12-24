// The object left of the dot (and the array before an index) is taken before the right side runs,
// as in Node, also where the right side assigns its variable only sometimes (`q.v = b ? (q = …).v :
// 5`) or in a function it calls (`t.next = mk(i)`, where `mk` assigns `t`).
class N {
  v;
  xs = [1, 2];
  next = null;
  constructor(v) {
    this.v = v;
  }
}

             
            
            
 

const c = (b) => b;
const show = (h) => {
  const o = [];
  for (let p = h; p !== null; p = p.next) {
    o.push(p.v);
  }
  return o.join(">");
};

function ap(g, v) {
  return g(v);
}

function madeLater() {
  const h = new N(0);
  let t = h;
  let mk = null;
  for (let i = 1; i < 5; i++) {
    t.next = mk !== null ? mk(i) : new N(i);
    if (mk === null) {
      t = t.next;
    }
    mk = (v) => {
      t = new N(v);
      return t;
    };
  }
  return show(h);
}

function inAnArray() {
  const h = new N(0);
  let t = h;
  const fs = [];
  for (let i = 1; i < 5; i++) {
    if (fs.length > 0) {
      t.next = fs[0](i);
    }
    fs.push((v) => {
      t = new N(v);
      return t;
    });
  }
  return show(h);
}

function declared() {
  const h = new N(0);
  let t = h;
  for (let i = 1; i < 5; i++) {
    t.next = mk(i);
  }
  function mk(v) {
    t = new N(v);
    return t;
  }
  return show(h);
}

function declaredTwice() {
  const h = new N(0);
  let t = h;
  for (let i = 1; i < 5; i++) {
    t.next = mk(i);
  }
  function mk(v) {
    return mk2(v);
  }
  function mk2(v) {
    t = new N(v);
    return t;
  }
  return show(h);
}

function nested() {
  const h = new N(0);
  let t = h;
  const a = (v) => {
    const b = () => {
      t = new N(v);
      return t;
    };
    return b();
  };
  const d = (v) => a(v);
  for (let i = 1; i < 5; i++) {
    t.next = d(i);
  }
  return show(h);
}

function passed() {
  const h = new N(0);
  let t = h;
  const mk = (v) => {
    t = new N(v);
    return t;
  };
  for (let i = 1; i < 5; i++) {
    t.next = ap(mk, i);
  }
  for (let i = 5; i < 8; i++) {
    t.next = ap((v) => (t = new N(v)), i);
  }
  return show(h);
}

function fromACallback() {
  const h = new N(0);
  let t = h;
  const mk = (v) => {
    t = new N(v);
    return t;
  };
  [1, 2, 3].forEach((i) => {
    t.next = mk(i);
  });
  return show(h);
}

function narrowed() {
  const h = new N(0);
  let t = h;
  const mk = (v) => {
    const n = new N(v);
    t = n;
    return n;
  };
  for (let i = 1; i < 5; i++) {
    if (t !== null) {
      t.next = mk(i);
    }
  }
  return show(h);
}

function deepLiteral() {
  let q = { a: { b: { v: 1, s: "x" } } };
  const r = () => {
    q = { a: { b: { v: 7, s: "y" } } };
    return 3;
  };
  const o1 = q.a.b.v;
  q.a.b.v = r();
  const o2 = q.a.b.v;
  q.a.b.s += String(r());
  q.a.b.v += r();
  return `${o1} ${o2} ${JSON.stringify(q)}`;
}

function throws() {
  const h = new N(0);
  let t = h;
  const mk = (v) => {
    t = new N(v);
    if (v === 3) {
      throw new Error("x");
    }
    return t;
  };
  try {
    for (let i = 1; i < 5; i++) {
      t.next = mk(i);
    }
  } catch (e) {
    return show(h) + "!" + t.v;
  }
  return show(h);
}

function sometimes() {
  let q = { v: 1, w: 2 };
  const o = [];
  q.v = c(false) ? (q = { v: 9, w: 9 }).v : 5;
  o.push(q.v);
  q.v = (c(true) || (q = { v: 9, w: 9 }).v > 0) ? 3 : 4;
  o.push(q.v);
  for (let n = 0; n < 5; n++) {
    q.v = n > 2 ? (q = { v: n, w: n }).w : q.v + n;
  }
  o.push(q.v);
  return o.join(",");
}

function ownParam() {
  const r = (p) => {
    p = { v: 9, w: 9 };
    return p.v;
  };
  let q = { v: 1, w: 1 };
  q.v = r(q);
  return JSON.stringify(q);
}

function onTheSpot() {
  const h = new N(0);
  let t = h;
  t.next = (() => {
    t = new N(1);
    return t;
  })();
  t.next = [1].map((v) => (t = new N(v + 1)))[0];
  return show(h);
}

function maybe() {
  const o = [];
  let q = { v: 1, w: 2, s: "a" };
  const no = null;
  const five = 5;
  q.v += c(false) ? (q = { v: 9, w: 9, s: "z" }).v : 5;
  o.push(q.v);
  q.v = five ?? (q = { v: 9, w: 9, s: "z" }).v;
  o.push(q.v);
  q.v = c(false) && (q = { v: 9, w: 9, s: "z" }).v > 0 ? 3 : 4;
  o.push(q.v);
  q.s += c(false) ? (q = { v: 9, w: 9, s: "z" }).s : "b";
  o.push(q.s);
  q.s = c(false) ? (q = { v: 9, w: 9, s: "z" }).s : "k";
  o.push(q.s);
  const old = q;
  q.v = no ?? (q = { v: 8, w: 9, s: "z" }).v;
  o.push(old.v, q.v);
  q.s += c(true) ? (q = { v: 9, w: 9, s: "z" }).s : "b";
  o.push(q.s);
  return o.join(" ");
}

function calledLiteral(p) {
  let q = { v: 1, w: 2 };
  const old = q;
  const r = (b) => {
    if (b) {
      q = { v: 7, w: 7 };
      p = { v: 6, w: 6 };
    }
    return 3;
  };
  q.v = r(false);
  const a = q.v;
  p.v = r(true);
  q.v += r(true);
  return [a, JSON.stringify(old), JSON.stringify(p), JSON.stringify(q)].join(" ");
}

function element() {
  let l = new N(1);
  const first = l;
  const r = () => {
    l = new N(2);
    return 6;
  };
  l.xs[0] = r();
  l.xs[1] += r();
  const second = l;
  l.xs[0] *= (() => {
    l = new N(3);
    return 4;
  })();
  return JSON.stringify([first.xs, second.xs, l.xs]);
}

// Each literal has a type of its own here, stored inline: printed whole, it would be an object.
function inACell(n) {
  let q = { cell: 1, w: 2 };
  const r = (i) => {
    if (i === n) {
      q = { cell: 40, w: 3 };
    }
    return 7;
  };
  const o = [];
  q.cell += r(0);
  o.push(q.cell);
  q.cell += r(n);
  o.push(q.cell);
  q.cell = r(n);
  o.push(q.cell);
  [1].forEach(() => {
    q.cell -= r(n) + q.w;
  });
  o.push(q.cell);
  return o.join(" ");
}

let atModule = { mod: 1, s: "a" };
const swap = (b) => {
  if (b) {
    atModule = { mod: 50, s: "z" };
  }
  return 5;
};

function ofAModule() {
  const o = [];
  atModule.mod = swap(false);
  o.push(atModule.mod);
  atModule.mod += swap(true);
  o.push(atModule.mod);
  atModule.s += `${swap(true)}`;
  o.push(atModule.s);
  atModule.s = `${swap(false)}`;
  o.push(atModule.s);
  return o.join(" ");
}

// The right side itself replaces the literal: by a spread of the old one, twice, before it throws,
// with a text and an array that go nowhere.
function replacedInPlace(n) {
  let q = { flag: 1, s: "a", l: ["a"] };
  const o = [];
  for (let i = 0; i < n; i++) {
    q.flag = c(i % 2 === 0) ? (q = { ...q, s: `b${i}` }).flag + 10 : q.flag + 1;
    o.push(q.flag, q.s);
    q.flag =
      c(i % 2 === 1)
        ? (q = { flag: 5, s: "c", l: ["c"] }).flag + (q = { flag: 6, s: "d", l: ["d"] }).flag
        : 7;
    o.push(q.flag);
    q.s += c(i % 2 === 0) ? (q = { flag: 8, s: `e${i}`, l: ["e"] }).s : "f";
    o.push(q.s);
    q.l = c(i % 2 === 0) ? [(q = { flag: 9, s: "g", l: [`g${i}`] }).s] : [`h${i}`];
    o.push(q.l.join());
    try {
      q.flag = c(i % 2 === 0) ? fails((q = { flag: 40, s: "i", l: ["i"] }).flag) : 3;
    } catch {
      q.flag += 100;
    }
    o.push(q.flag);
  }
  return o.join(" ");
}

function fails(n) {
  throw new Error(String(n));
}

console.log(sometimes());
console.log(maybe());
console.log(calledLiteral({ v: 1, w: 1 }));
console.log(element());
console.log(onTheSpot());
console.log(madeLater());
console.log(inAnArray());
console.log(declared());
console.log(declaredTwice());
console.log(nested());
console.log(passed());
console.log(fromACallback());
console.log(narrowed());
console.log(deepLiteral());
console.log(throws());
console.log(ownParam());
console.log(inACell(9));
console.log(ofAModule());
console.log(replacedInPlace(4));
