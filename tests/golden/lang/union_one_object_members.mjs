// Which members of a union may hold one object (#5379): two interfaces, an object type and an
// interface, generic and error classes, next to members that never do.

class A {
  name = "a";
}

class B extends A {
  call() {
    return "b";
  }
  label() {
    return "l";
  }
}

class Other {
  other = 1;
}

class G {
  v;
  constructor(v) {
    this.v = v;
  }
}

class H extends G {
  h = 1;
}

const b = new B();
const hn = b;
const ca = b;
const us = [hn, ca];
console.log("ifaces", us[0] === us[1], us.indexOf(ca), new Set(us).size);

const o = { x: 1, label: () => "o" };
const on = o;
const os = [o, on];
console.log("object", os[0] === os[1], os.indexOf(on), os.lastIndexOf(o));
const mix = [
  b,
  new Other(),
  1,
  "s",
  null,
  undefined,
  b,
];
console.log(
  "mix",
  mix.indexOf(b),
  mix.lastIndexOf(b),
  mix.indexOf(1),
  mix.indexOf("s"),
  mix.indexOf(null),
  mix.indexOf(undefined),
  new Set(mix).size,
);
const h = new H(3);
const g = h;
const gs = [g, h];
console.log("generic", gs[0] === gs[1], new Set(gs).size, gs.includes(new H(3)));
const t = [b, 1];
console.log("tuple", t[0] === (b), (b) === t[0]);
const f = (x, y) => x === y;
console.log("fn", f(b, b), f(b, b), f(b, null), f(new B(), new B()));
const m = new Map ([[b, "1"]]);
m.set(b, "2");
console.log("map", m.size, m.get(b), m.delete(b), m.size);
const list = [b, new B(), b];
console.log("uniq", [...new Set(list)].length, list.filter((x, i) => list.indexOf(x) === i).length);

class E1 extends Error {}

const err = new E1("x");
const es = [err, err];
console.log("err", es[0] === es[1]);
const arr = [b];
const ro = arr;
const back = ro;
console.log("ro", back.indexOf(b), arr.includes(b));
