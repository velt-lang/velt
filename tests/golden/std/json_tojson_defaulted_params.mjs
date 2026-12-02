// The Node twin of tests/golden/std/json_tojson_defaulted_params.velt.

class C {
  x = 1;
  toJSON(key, extra) {
    return [key, extra === undefined ? "x" : "extra"];
  }
}
class D {
  y = 2;
  toJSON(key, n = 3) {
    return key + n;
  }
}
console.log(JSON.stringify(new C()), JSON.stringify(new C()));
console.log(JSON.stringify({ c: new C(), d: new D() }), JSON.stringify({ c: new C(), d: new D() }));
console.log(JSON.stringify([new D(), new C()]), JSON.stringify([new D(), new C()]));
const r = { k: new D() };
console.log(JSON.stringify(r), JSON.stringify(r));
// With a replacer function, which sees what the `toJSON` returned.
console.log(JSON.stringify({ c: new C() }, (k, v) => v));
