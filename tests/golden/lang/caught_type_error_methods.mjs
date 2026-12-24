// check: no leaks
// A `TypeError` raised in a method, getter, setter, static method, constructor or generic function
// a `try` calls goes to its `catch`, and frees what the functions in between hold (#5594).
function text(e) {
  return `${(e).name}: ${(e).message}`;
}

class Shape {
  size = 0;
  static make(z) {
    const s = new Shape();
    s.size = z.deep.er;
    return s;
  }
  set from(z) {
    this.size = z.k;
  }
  get twice() {
    return this.size * 2;
  }
  up(z) {
    this.from = z;
    return this.twice;
  }
}

function methods(z) {
  try {
    return `${new Shape().up(z)} ${Shape.make(z).size}`;
  } catch (e) {
    return text(e);
  }
}

class Base {
  v;
  w = "w".repeat(3);
  constructor(z) {
    this.v = z.q;
  }
}
class Derived extends Base {
  s;
  constructor(z) {
    super(z);
    this.s = this.w + this.v;
  }
}
function made(z) {
  return new Derived(z).s;
}
function constructed(z) {
  try {
    return made(z);
  } catch (e) {
    return text(e);
  }
}

class Box {
  items = [];
  add(t) {
    this.items.push(t);
    return this.items.length;
  }
  get first() {
    return this.items[0];
  }
}
function at(z) {
  return z.v.w;
}
function through (b, z) {
  const held = new Box ();
  held.add("x" + b.items.length);
  const n = at(z);
  return held.first + n;
}
function generic(z) {
  const parts = ["start"];
  try {
    const b = new Box ();
    b.add(4);
    parts.push(through(b, z));
    const s = new Box ();
    s.add("a" + parts.length);
    s.add("b" + parts.length);
    parts.push(through(s, z.next));
  } catch (e) {
    parts.push(text(e));
  }
  return parts.join(", ");
}

// In an async function's `try`, and in a closure's.
async function later(z) {
  const k = "k" + parts();
  try {
    await null;
    const n = at(z);
    await null;
    return k + n;
  } catch (e) {
    await null;
    return text(e);
  }
}
function parts() {
  return 1;
}
const closure = (z) => {
  try {
    return "c" + at(z);
  } catch (e) {
    return text(e);
  }
};

async function main() {
  console.log(methods({ k: 2, deep: { er: 7 } }), "|", methods({ k: 2 }), "|", methods(null));
  console.log(constructed({ q: 3 }), "|", constructed(null));
  console.log(generic({ v: { w: 5 }, next: { v: { w: 6 } } }));
  console.log(generic({ v: { w: 5 }, next: { v: null } }));
  console.log(generic({ v: { w: 5 } }), "|", generic(undefined));
  console.log(await later({ v: { w: 1 } }), await later({ v: null }));
  console.log(closure({ v: { w: 1 } }), closure(null));
}
main();
