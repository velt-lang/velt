// Node twin of void_union_signatures.velt.
class SinkVoid {
  put(v) {
    console.log("put", v);
  }
}
class SourceUndefined {
  put(v) {
    console.log("put", v);
  }
}
class Abstract {}
class Concrete extends Abstract {
  get() {
    return 3;
  }
}
class Base {
  get() {
    return 1;
  }
}
class Derived extends Base {
  get() {
    return 4;
  }
}
class NumberBox {
  get() {
    return 7;
  }
}
class Pair {
  v = 1;
  get x() {
    return this.v;
  }
  set x(n) {
    this.v = n;
  }
}
const sink = new SinkVoid();
sink.put(1);
sink.put(undefined);
const source = new SourceUndefined();
source.put(2);
source.put(undefined);
const a = new Concrete();
const b = new Derived();
const box = new NumberBox();
const pair = new Pair();
pair.x = 5;
const counts = { b: 2 };
const loose = counts;
console.log(a.get(), b.get(), new Base().get(), box.get(), pair.x, loose.b);
