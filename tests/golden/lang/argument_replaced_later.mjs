// An argument that is an object read from a field, a variable, an element or a `Map`, beside a later
// argument that puts another in its place: the callee gets the one that was there (#5957).
// Node twin: argument_replaced_later.mjs.
// check: no leaks
class O {
  id = 0;
  constructor(id = 0) {
    this.id = id;
  }
}

class G {
  v;
  n = 0;
  constructor(v) {
    this.v = v;
  }
  set(v) {
    this.v = v;
    this.n++;
    return this;
  }
  put(v) {
    this.v = v;
    return ++this.n;
  }
}

function read(o, n) {
  return o.id + "/" + n;
}

function mut(o, n) {
  o.id += 100;
  return o.id + "/" + n;
}

const g = new G(new O(7));
const old = g.v;
console.log(read(g.v, g.set(new O(1)).n));
console.log(g.n, g.v.id, old.id);
console.log(read(g.v, g.put(new O(2))));
console.log(mut(g.v, g.put(new O(3))), g.v.id);
{
  const h = new G(new O(4));
  console.log(read(h.v, h.set(new O(5)).n));
}

class N {
  name;
  kid = null;
  constructor(n) {
    this.name = n;
  }
  put(k) {
    this.kid = k;
    return this;
  }
  take() {
    const k = this.kid;
    this.kid = null;
    return k;
  }
  is(o) {
    return this === o;
  }
  hi(o) {
    return this.name + ":" + (o ? o.name : "none");
  }
}

const a = new N("a");
a.kid = new N("first");
console.log(a.kid === a.put(new N("second")).kid);
console.log(a.kid .hi(a.put(new N("third")).kid));
console.log(a.kid === a.take(), a.kid);
a.put(new N("x"));
console.log(a.kid .is(a.take()));

class A {
  xs = [1, 2];
  swap() {
    this.xs = [9];
    return 1;
  }
  reset() {
    this.xs = [];
    return this;
  }
}

function sum(xs, k) {
  let t = k;
  for (const x of xs) {
    t += x;
  }
  return t;
}

const c = new A();
console.log(sum(c.xs, c.swap()), c.xs.join());
console.log(sum(c.xs, c.reset().xs.length), c.xs.length);

             
                
 

class S1 {
  t;
  constructor(t) {
    this.t = t;
  }
  say() {
    return this.t;
  }
}

class H {
  s = new S1("one");
  next() {
    this.s = new S1("two");
    return 2;
  }
}

function sp(s, n) {
  return s.say() + n;
}

const h = new H();
console.log(sp(h.s, h.next()), h.s.say());

class D {
  a = new O(1);
  b = new O(2);
  flip() {
    const t = this.a;
    this.a = this.b;
    this.b = t;
    return this;
  }
  bump() {
    this.a.id++;
    return this.a.id;
  }
}

const d = new D();

function two(x, y, n) {
  return x.id + "," + y.id + "," + n;
}

console.log(two(d.a, d.b, d.flip().a.id), d.a.id);
console.log(two(d.a, d.b, d.bump()));
const list = [new O(1), new O(2)];

function shift(xs) {
  xs[0] = new O(50);
  return xs.length;
}

console.log(read(list[0], shift(list)), list[0].id);
let o = new O(5);

function setO() {
  o = new O(6);
  return 1;
}

console.log(read(o, setO()), o.id);
let q = new O(5);
console.log(read(q, (q = new O(8)).id), q.id);
