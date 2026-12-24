// A getter of a class read through `P & { … }` where the object may be a typed proxy: it answers through
// its `get` trap, which forwards the read or gives a value of its own (#5583).
// Node twin: part_getter_proxy.mjs.
// check: no leaks
class C {
  n = 1;
  get extra() {
    return "c" + this.n;
  }
}

class D extends C {
           get extra() {
    return "d" + this.n;
  }
}

function rd (p) {
  return p.extra;
}

const px = new Proxy(new C(), {
  get(t, k, r) {
    return Reflect.get(t, k, r);
  },
});
console.log(rd (px));
const pd = new Proxy(new D(), {
  get(t, k, r) {
    return Reflect.get(t, k, r);
  },
});
console.log(rd (pd), rd (new D()));

function reactive (o) {
  return new Proxy(o, {
    get(t, k, r) {
      return Reflect.get(t, k, r);
    },
  });
}

class Keep {
  p;
  constructor(p) {
    this.p = p;
  }
  go() {
    return this.p.extra;
  }
}

console.log(new Keep (reactive(new C())).go());
const pt = new Proxy(new C(), { get: (t, k) => k === "extra" ? "trap" : Reflect.get(t, k) });
console.log(rd (pt));
const plain = new Proxy(new C(), {});
console.log(rd (plain));
