// The Node twin of tests/golden/lang/ctor_unset_deep_equal_members.velt (the same program without
// its types; `toEqual` as `isDeepStrictEqual`).
import { isDeepStrictEqual as deepEqual } from "node:util";

class Box {
  constructor(v) {
    this.v = v;
  }
}

let outer = null;
let probing = false;

function check(ok) {
  if (!ok) throw new Error("toEqual");
}

function compare(label, x, done, make) {
  if (!probing) {
    return;
  }
  if (outer === null) {
    outer = x;
    make();
    outer = null;
    return;
  }
  const o = outer;
  console.log(label, "unset, unset:", deepEqual(o, x), "unset, set:", deepEqual(x, done));
  check(deepEqual(x, o));
  check(!deepEqual(x, done));
  probing = false;
  make();
  probing = true;
}

class G {
  box;
  get child() {
    return this.box;
  }
  constructor(done) {
    if (done !== null) {
      compare("getter", this, done, () => new G(done));
    }
    this.box = new Box(1);
  }
}
class Base1 {
  get item() {
    return new Box(0);
  }
}
class Sub1 extends Base1 {
  item = new Box(2);
}
class M {
  box;
  constructor(done) {
    if (done !== null) {
      compare("override", this, done, () => new M2(done));
    }
    this.box = new Box(3);
  }
  f() {
    return 1;
  }
}
class M2 extends M {
  f() {
    return 2;
  }
}
class Holder {
  item;
  constructor(item, done) {
    if (done !== null) {
      compare("generic", this, done, () => new Holder(item, done));
    }
    this.item = item;
  }
}
class Mixed {
  fn;
  fixed;
  opt;
  #secret;
  constructor(n, done) {
    if (done !== null) {
      compare("mixed", this, done, () => new Mixed(n, done));
    }
    this.fn = () => n;
    this.fixed = new Box(n);
    this.opt = n > 1 ? new Box(n) : undefined;
    this.#secret = new Box(n);
  }
}

const g = new G(null);
console.log("getter:", deepEqual(g, new G(null)));
check(deepEqual(g, new G(null)));
console.log("field over getter:", deepEqual(new Sub1(), new Sub1()));
const m = new M2(null);
console.log("override:", deepEqual(m, new M2(null)), deepEqual(new M(null), m));
const h = new Holder(new Box(4), null);
console.log("generic:", deepEqual(h, new Holder(new Box(4), null)), deepEqual(h, new Holder(new Box(5), null)));
const x = new Mixed(2, null);
console.log("mixed:", deepEqual(x, x), deepEqual(x, new Mixed(3, null)));

probing = true;
new G(g);
new M2(m);
new Holder(new Box(4), h);
new Mixed(2, x);
