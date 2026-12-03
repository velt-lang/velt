// The Node twin of tests/golden/lang/ctor_unset_any_field.velt (the same program without its
// types).
import { isDeepStrictEqual as deepEqual } from "node:util";

function probe(a) {
  console.log(a);
  console.log(typeof a.v, a.v === undefined, typeof a.u, a.u === undefined);
  console.log(JSON.stringify(a), Object.keys(a));
}

let outer = null;

class H {
  v;
  u;
  constructor(n) {
    if (n == 0) {
      const o = outer;
      console.log("deepEqual, both unset:", deepEqual(o, this), deepEqual(this, h));
    } else {
      probe(this);
    }
    if (n == 3) {
      outer = this;
      new H(0);
    }
    this.v = n;
    this.u = "u" + n;
  }
}


class Holder {
  item;
  constructor(item) {
    console.log(this);
    this.item = item;
  }
}


class L {
  v;
  constructor() {
    const self = this;
    console.log(self);
    this.v ??= 5;
    console.log(this.v);
  }
}

const h = new H(2);
console.log(h, typeof h.v, typeof h.u);
new H(3);
const x = new Holder({ a: 1 });
console.log(x);
new L();
