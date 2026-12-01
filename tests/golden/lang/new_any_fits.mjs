// The Node twin of tests/golden/lang/new_any_fits.velt; its .out is what Node 22 prints.
class MySet extends Set {
  tag = "set";
}
class MyDate extends Date {
  tag = "date";
}
class MyRe extends RegExp {
  tag = "re";
}
class Pt {
  constructor(x, y) {
    this.x = x;
    this.y = y;
  }
}
class Named {
  constructor(n, p) {
    this.n = n;
    this.p = p;
  }
}
class Arr {
  constructor(xs) {
    this.xs = xs;
  }
}
class Uni {
  constructor(k) {
    this.k = k;
  }
}
class Maybe {
  constructor(v) {
    this.v = v;
  }
}
class Unset {
  constructor(v) {
    this.v = v;
  }
}
class OrDate {
  constructor(d) {
    this.d = d;
  }
}
class Gen {
  constructor(vs) {
    this.vs = vs;
  }
}
class Rest {
  constructor(p, ...xs) {
    this.p = p;
    this.xs = xs;
  }
}
function make(C, label, f) {
  try {
    console.log(label, f(C));
  } catch (e) {
    console.log(label, "caught", e instanceof TypeError);
  }
}
make(MySet, "set", (C) => {
  const s = new C(["a", "b", "a"]);
  return s.tag + ":" + s.size;
});
make(MyDate, "date", (C) => {
  const d = new C(0);
  return d.tag + ":" + d.getTime();
});
make(MyRe, "re", (C) => {
  const r = new C("a+");
  return r.tag + ":" + r.test("caa");
});
make(Named, "named", (C) => {
  const n = new C("n", new Pt(1, 2));
  return n.n + n.p.y;
});
make(Named, "named without", (C) => {
  const n = new C("m");
  return n.n + String(n.p);
});
make(Arr, "array", (C) => String(new C([1, 2, 3]).xs.length));
make(Arr, "empty array", (C) => String(new C([]).xs.length));
make(Uni, "literal union", (C) => new C("b").k);
make(Maybe, "nullable", (C) => String(new C(null).v) + String(new C(4).v));
make(Unset, "undefined", (C) => String(new C(undefined).v) + String(new C(5).v));
make(OrDate, "date or null", (C) => String(new C(null).d));
make(Named, "optional left out", (C) => String(new C("o", undefined).p));
make(Gen, "generic", (C) => String(new C(...[[1, 2]]).vs.length));
make(Rest, "spread", (C) => {
  const r = new C(...[new Pt(5, 6), "x", "y"]);
  return r.p.x + r.xs.join("");
});
make(Rest, "rest", (C) => {
  const r = new C(new Pt(7, 8), "z");
  return r.p.y + r.xs.join("");
});
const holder = { inner: { k: new Pt(9, 10) } };
console.log("path", new holder.inner.k.constructor(11, 12).y);
function fromPath() {
  return new holder.inner.k.constructor(13, 14).x;
}
console.log("path in a function", fromPath());
