// The value of `c ??= v`, `c ||= v` and `c &&= v` is the object `c` holds, not a copy of it: two
// calls of a function that keeps its result give one object. Each way of using the value has an
// object type of its own, so that no other use in the program decides how that type is stored.
let made = 0;

const memo = (f) => {
  let c = null;
  return () => (c ??= f());
};
const arrow = memo(() => ({ a: ++made }));
const a1 = arrow(), a2 = arrow();
a1.a = 50;
console.log("arrow", a1 === a2, a2.a);

function returned() {
  let c;
  return () => {
    return (c ??= { b: ++made });
  };
}
const b = returned();
console.log("return", b() === b());

const or = (() => {
  let c = null;
  return () => (c ||= { c: ++made });
})();
const c1 = or(), c2 = or();
c2.c = 51;
console.log("||=", c1 === c2, c1.c);

const and = (() => {
  let c = { d: 0 };
  return (next) => (c &&= next ?? c);
})();
const d0 = { d: ++made };
const d1 = and(d0), d2 = and(null);
d0.d = 52;
console.log("&&=", d1 === d0, d2 === d0, d2.d);

class Field {
  kept = null;
  get() {
    return (this.kept ??= { e: ++made });
  }
}
const field = new Field();
console.log("field", field.get() === field.get());

let atModule = null;
const global = () => (atModule ??= { f: ++made });
console.log("module", global() === global());

const cond = (() => {
  let c = null;
  return (yes) => (yes ? (c ??= { g: ++made }) : { g: -1 });
})();
console.log("?:", cond(true) === cond(true), cond(true) === cond(false));

const nullish = (() => {
  let c = null;
  return (x) => x ?? (c ??= { h: ++made });
})();
console.log("??", nullish(null) === nullish(null), nullish(null) === nullish({ h: 1 }));

const same = (x) => x;
const passed = (() => {
  let c = null;
  return () => same((c ??= { i: ++made }));
})();
const i1 = passed(), i2 = passed();
i1.i = 53;
console.log("argument", i1 === i2, i2.i);

const listed = (() => {
  let c = null;
  return () => [(c ??= { j: ++made })];
})();
console.log("array", listed()[0] === listed()[0]);

const inside = (() => {
  let c = null;
  return () => ({ v: (c ??= { k: ++made }) });
})();
console.log("object", inside().v === inside().v);

const twice = (() => {
  let c = null;
  let d = null;
  return () => {
    const x = (d ??= c ??= { l: ++made });
    return x === c && x === d;
  };
})();
console.log("chained", twice(), twice());

// A variable of the function itself, which is read again after its value was taken.

function own(c) {
  const x = (c ??= { m: ++made });
  x.m = 54;
  return c.m;
}
console.log("parameter", own(null), own({ m: 1 }));

const xs = [null];
const element = (i) => (xs[i] ??= { n: ++made });
console.log("element", element(0) === element(0));

// A write through each of the two names, and a new object after the variable was cleared (#6036).

const cleared = (() => {
  let c = null;
  return {
    get: () => {
      const r = (c ??= { o: ++made });
      return r;
    },
    clear: () => {
      c = null;
    },
  };
})();
const o1 = cleared.get(), o2 = cleared.get();
o1.o = 55;
const through1 = o2.o;
o2.o = 56;
cleared.clear();
const o3 = cleared.get();
console.log("cleared", through1, o1.o, o1 === o2, o3 === o1, o3 === cleared.get());

class Point {
  constructor(x) {
    this.x = x;
  }
}
const instance = (() => {
  let c = null;
  return () => (c ||= new Point(++made));
})();
const p1 = instance(), p2 = instance();
p2.x = 57;
console.log("class", p1 === p2, p1.x);

const nested = (() => {
  let c = null;
  return () => () => (c ??= { q: ++made });
})();
console.log("nested", nested()() === nested()());

let top;
const atTop = () => {
  return (top ||= { r: true });
};
const r1 = atTop(), r2 = atTop();
r1.r = false;
console.log("top level", r1 === r2, r2.r);

console.log("made", made);
