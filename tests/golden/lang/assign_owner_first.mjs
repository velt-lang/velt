// The object left of the dot (and an index) is taken before the right side runs, as in Node:
// `t.next = t = new N()` sets the field of the old `t`, also in compound assignments, in longer
// chains, where the value of the chain is used, and with an `await` or a `yield` on the right.
class N {
  v = 1;
  s = "s";
  next = null;
  w = null;
  xs = [1, 2, 3];
  constructor(v = 1) {
    this.v = v;
  }
}

class H {
  a = null;
  b = null;
  o = new N();
}

             
            
              
 

class Q {
  head;
  tail;
  constructor() {
    this.tail = new N(0);
    this.head = this.tail;
  }
  push(v) {
    this.tail.next = this.tail = new N(v);
  }
}

function mk(v = 5) {
  return new N(v);
}

const J = (x) => JSON.stringify(x);

function c1() {
  let l = new N();
  const f = l;
  l.next = l = new N();
  console.log("field and variable:", f.next === l);
}

function c2() {
  let l = new N();
  l.next = l = new N();
  console.log("no other name:", l.next);
}

function c3() {
  let l = new N();
  const f = l;
  const n = new N();
  l.next = l = n;
  console.log("a const on the right:", f.next === l);
}

function c4() {
  let head = new N();
  let t = head;
  for (let i = 0; i < 3; i++) {
    t.next = t = new N();
  }
  let n = 0;
  let p = head;
  while (p !== null) {
    n++;
    p = p.next;
  }
  console.log("append in a loop:", n);
}

function c5() {
  let l = new N();
  const f = l;
  if (l !== null) {
    l.next = l = mk();
  }
  console.log("narrowed:", f.next === l);
}

function c6() {
  let l = new N();
  const f = l;
  l.next = l.w = l = new N();
  console.log("two fields:", f.next === f.w, f.w === l);
}

function c7() {
  let l = new N();
  let m = l;
  l.next = m = l = new N();
  console.log("two variables:", m === l, l.next);
}

function c8() {
  const h = new H();
  const p = h.o;
  h.o.next = h.o = new N();
  console.log("a field as owner:", p.next === h.o);
}

function c9() {
  const a = new N();
  let c = null;
  a.next = c = new N();
  console.log("another owner:", a.next === c);
}

function c10() {
  let x = null;
  let y = null;
  x = y = new N();
  console.log("two variables only:", x === y);
}

function c11() {
  const o = [new N(), new N()];
  let l = o[0];
  o[1] = l = mk();
  console.log("element and variable:", o[1] === l);
}

function c12() {
  let o = [new N()];
  const k = o;
  o[0] = (o = [mk()])[0];
  console.log("array replaced:", k[0] === o[0]);
}

function c13() {
  const h = new H();
  h.a = h.b = new N();
  console.log("two fields of one object:", h.a === h.b);
}

function c14() {
  let l = new N();
  const f = l;
  const set = () => {
    l.next = l = new N();
  };
  set();
  console.log("captured:", f.next === l);
}

function c15() {
  function app(t) {
    t.next = t = new N(8);
    return t;
  }
  const a = new N(1);
  const b = app(a);
  console.log("parameter:", a.next === b, b.next);
}

function c16() {
  let l = new N(1);
  l.next = l = new N(2);
  l.next = l = new N(3);
  console.log("twice:", l.v, l.next);
}

function c17() {
  let t = new N(1);
  const h = t;
  for (let i = 2; i < 5; i++) {
    if (i % 2) {
      t.next = t = new N(i);
    } else {
      t = t.next = new N(i);
    }
  }
  let r = "";
  let p = h;
  while (p) {
    r += p.v;
    p = p.next;
  }
  console.log("both orders:", r);
}

function c18() {
  let l = new N(1);
  const f = l;
  l.next = (l.w = l = mk(3));
  console.log("in parentheses:", f.next === l, f.w === l, l.w);
}

function c19() {
  let l = new N(1);
  const f = l;
  const r = (l.next = l = mk(3));
  console.log("value of the chain:", r === l, f.next === r);
}

function c20() {
  let l = new N(1);
  const f = l;
  const r = (l.next = l.w = l = mk(3));
  console.log("value of a longer chain:", r === l, f.next === r, f.w === r, l.next);
}

function c21() {
  let l = new N(1);
  const f = l;
  const r = (l.next = l = null);
  console.log("null:", r, f.next, l);
}

function c22() {
  let l = new N(1);
  const f = l;
  const g = () => l;
  const r = (l.next = l = mk(3));
  console.log("captured, value:", g() === r, f.next === r);
}

function c23() {
  const id = (n) => n;
  let l = new N(1);
  const f = l;
  const r = id(l.next = l = mk(3));
  console.log("as an argument:", r === l, f.next === r);
}

function c24() {
  const h = (t) => t.next = t = mk(2);
  const a = new N(1);
  const b = h(a);
  console.log("returned:", a.next === b, b.next);
}

function c25() {
  let l = new N(1);
  const f = l;
  const m = new N(10);
  l.v += (l = m).v;
  console.log("+=:", f.v, m.v, l === m);
}

function c26() {
  let l = new N(1);
  const f = l;
  l.v -= (l = mk(7)).v;
  console.log("-=:", f.v, l.v);
}

function c27() {
  let l = new N(1);
  const f = l;
  l.s += (l = mk(7)).s + "x";
  console.log("text +=:", f.s, l.s);
}

function c28() {
  let l = new N(1);
  const f = l;
  l.s += `${(l = mk(7)).v}!`;
  console.log("template +=:", f.s, l.s);
}

function c29() {
  let l = new N(1);
  const f = l;
  l.next ??= (l = mk(7));
  console.log("??=:", f.next === l, l.next, l.v);
}

function c30() {
  let l = new N(0);
  const f = l;
  l.v ||= (l = mk(7)).v;
  console.log("||=:", f.v, l.v);
}

function c31() {
  let l = new N(2);
  const f = l;
  l.v &&= (l = mk(7)).v;
  console.log("&&=:", f.v, l.v);
}

function c32() {
  let l = new N(1);
  const f = l;
  l.v = (l.v > 0 ? (l = mk(9)) : l).v;
  console.log("conditional:", f.v, l.v);
}

function c33() {
  let l = new N(1);
  const f = l;
  const r = l.v++ + (l = mk(4)).v;
  console.log("++ before:", r, f.v, l.v);
}

function c34() {
  let l = new N(2);
  const f = l;
  l.xs[0] = (l = mk(7)).xs[1] + 5;
  console.log("element of a field:", J(f.xs), J(l.xs));
}

function c35() {
  let l = new N(1);
  const f = l;
  const r = (l.v = (l = mk(3)).v + 1);
  console.log("value, number:", r, f.v, l.v);
}

function c36() {
  let l = new N(1);
  const f = l;
  const r = (l.s += (l = mk(3)).s);
  console.log("value, text:", r, f.s, l.s);
}

function c37() {
  let l = new N(1);
  const f = l;
  const r = (l.next ??= l = mk(3));
  console.log("value, ??=:", r === l, f.next === r);
}

function c38() {
  let l = new N(1);
  l.next = new N(2);
  const f = l;
  l.next.v = (l = mk(3)).v;
  console.log("deeper field:", f.next .v, l.next);
}

function c39() {
  let l = new N(1);
  l.next = new N(2);
  const f = l;
  l.next .next = l = mk(3);
  console.log("deeper field, chain:", f.next .next === l, l.next);
}

function c40() {
  const o = [0, 0, 0, 0];
  let i = 1;
  o[i] = i = 2;
  console.log("index:", J(o), i);
}

function c41() {
  const o = [0, 0, 0, 0];
  let i = 1;
  o[i] = (i = 3) + 1;
  o[i--] = i;
  console.log("index in the value:", J(o), i);
}

function c42() {
  const o = {};
  let k = "a";
  o[k] = (k = "bb").length;
  console.log("key:", J(o), k);
}

function c43() {
  const o = [new N(), new N()];
  let i = 0;
  o[i].next = o[i = 1];
  console.log("index in the owner:", o[0].next === o[1], o[1].next);
}

function c44() {
  let o = [1, 2];
  const f = o;
  o[0] = (o = [7, 8])[1];
  console.log("array element:", J(f), J(o));
}

function c45() {
  let a = new N(1);
  let b = new N(2);
  const a0 = a;
  [a.next, a] = [b, b];
  console.log("swap:", a0.next === b, a === b, b.next);
}

function c46() {
  let l = new N(1);
  const f = l;
  ({ v: l.v } = l = mk(6));
  console.log("pattern:", f.v, l.v);
}

function c47() {
                         
  let l = { v: 1 };
  l.v = (l = { v: 2 }).v + 5;
  console.log("object literal:", l.v);
}

function c48() {
  let l = { v: 1 };
  const r = (l.v = (l = { v: 2 }).v + 5);
  console.log("object literal, value:", r, l.v);
}

function c49() {
  let l = { v: 1, n: null };
  const f = l;
  l.n = l = { v: 2, n: null };
  console.log("object type:", f.n === l, l.n, f.v);
}

async function made(v) {
  await Promise.resolve(0);
  return new N(v);
}

async function awaited() {
  let l = new N(1);
  const f = l;
  l.next = l = await made(9);
  console.log("await:", f.next === l, l.next);
  let i = 0;
  const o = [0, 0];
  o[i] = i = await Promise.resolve(1);
  console.log("await, index:", J(o));
  const g = l;
  l.v += (l = await made(4)).v;
  console.log("await, +=:", g.v, l.v);
}

function* yielded() {
  let l = new N(1);
  const f = l;
  l.next = l = yield 1;
  console.log("yield:", f.next === l, l.next);
}

let top = new N(1);
const first = top;

function module() {
  top.next = top = new N(2);
  console.log("module:", first.next === top, top.next);
}

function method() {
  const q = new Q();
  for (let i = 1; i < 4; i++) {
    q.push(i);
  }
  let r = "";
  for (let p = q.head; p !== null; p = p.next) {
    r += p.v;
  }
  console.log("method:", r);
}

const all = [
  c1,
  c2,
  c3,
  c4,
  c5,
  c6,
  c7,
  c8,
  c9,
  c10,
  c11,
  c12,
  c13,
  c14,
  c15,
  c16,
  c17,
  c18,
  c19,
  c20,
  c21,
  c22,
  c23,
  c24,
  c25,
  c26,
  c27,
  c28,
  c29,
  c30,
  c31,
  c32,
  c33,
  c34,
  c35,
  c36,
  c37,
  c38,
  c39,
  c40,
  c41,
  c42,
  c43,
  c44,
  c45,
  c46,
  c47,
  c48,
  c49,
  module,
  method,
];
for (const f of all) {
  f();
}
const it = yielded();
it.next();
it.next(new N(4));
await awaited();
