// Node twin of object_view_class_nested.velt.
class Inner {
  #n = 1;
  get n() {
    return this.#n;
  }
  set n(v) {
    this.#n = v;
  }
}

class Outer {
  inner = new Inner();
  kept = null;
  tag = "t";
  run() {
    return "run";
  }
}

const o = new Outer();
const v = o;
v.inner.n = 5;
console.log(o.inner.n, v.inner === v.inner);
const r = o;
console.log(r.tag);

class G {
  v;
  constructor(v) {
    this.v = v;
  }
  get got() {
    return this.v;
  }
  set got(x) {
    this.v = x;
  }
}

const g = new G(1);
const gv = g;
gv.got = 9;
console.log(g.v);

class J {
  a = 1;
  b = 2;
  toJSON() {
    return { j: this.a };
  }
}

const jv = new J();
jv.a = 4;
console.log(JSON.stringify(jv), Object.keys(jv).join());

async function f() {
  const z = new J();
  const zv = z;
  await Promise.resolve();
  zv.b = 8;
  return z.b;
}

console.log(await f());
