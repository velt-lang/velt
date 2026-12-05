// The Node twin of tests/golden/std/json_tojson_result_nested.velt.

class Inner {
  toJSON() {
    return "IN";
  }
}
class Outer {
  toJSON() {
    return new Inner();
  }
}
class Wrap {
  o = new Outer();
}
class Holder {
  toJSON() {
    return { inner: new Inner(), list: [new Inner()] };
  }
}
class ToOuter {
  toJSON() {
    return new Outer();
  }
}
const w = new Wrap();
console.log(JSON.stringify(w), JSON.stringify(w));
console.log(JSON.stringify(new Outer()), JSON.stringify([new Outer()]));
console.log(JSON.stringify(new Holder()), JSON.stringify(new Holder()));
console.log(JSON.stringify({ h: new Holder(), t: new ToOuter() }));
console.log(JSON.stringify({ h: new Holder(), t: new ToOuter() }));
