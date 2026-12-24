// The same where the callee gets the holder too, or an object in several arguments, and through a
// closure and a `Map` (#5957).
// Node twin: argument_replaced_holder.mjs.
// check: no leaks
class O {
  id = 0;
  constructor(id) {
    this.id = id;
  }
}

class H {
  v;
  n = 0;
  constructor(v) {
    this.v = v;
  }
  set(v) {
    this.v = v;
    return this;
  }
  maybe(v) {
    if (this.n++ % 2) {
      this.v = v;
    }
    return this;
  }
  get self() {
    return this;
  }
}

function both(x, h) {
  h.v.id += 100;
  const a = x.id;
  h.v = new O(9);
  return a + " " + x.id + " " + h.v.id;
}

const h = new H(new O(1));
console.log(both(h.v, h.set(new O(2))), h.v.id);
console.log(both(h.v, h.maybe(new O(3))), h.v.id);
console.log(both(h.v, h.maybe(new O(4))), h.v.id);

function three(a, b, c) {
  a.id++;
  b.id++;
  c.id++;
  return [a.id, b.id, c.id].join();
}

console.log(three(h.v, h.set(new O(20)).v, h.set(new O(30)).v), h.v.id);
console.log(three(h.v, h.v, h.set(new O(40)).v), h.v.id);

class T {
  root;
  constructor() {
    this.root = new H(new O(5));
  }
  swap() {
    this.root = new H(new O(6));
    return 1;
  }
  go() {
    return this.show(this.root.v, this.swap());
  }
  show(o, n) {
    return o.id + ":" + n + ":" + this.root.v.id;
  }
}

const t = new T();
console.log(t.go(), t.root.v.id);
const fs = [(o, n) => o.id + n];
console.log(fs[0] (h.v, h.set(new O(50)).v.id));
const m = new Map ([["k", new O(1)]]);
const put = () => {
  m.set("k", new O(2));
  return 7;
};

function rd(o, n) {
  return o.id * 10 + n;
}

console.log(rd(m.get("k"), put()), m.get("k") .id);
