// The Node twin of tests/golden/lang/union_export_class_iface.velt; its .out is what Node 22
// prints.
class P {
  constructor(v) {
    this.v = v;
  }
  name() {
    return "P" + this.v;
  }
}
class Q {
  constructor(w) {
    this.w = w;
  }
  name() {
    return "Q" + this.w;
  }
}

export const X = new P(1);
export const Y = new Q("y");

function show(n) {
  return n.name();
}

console.log(show(X));
console.log(show(X));
console.log(X.name());
const all = [];
for (let i = 0; i < 3; i++) {
  all.push(X);
  all.push(Y);
}
console.log(all.map((n) => n.name()).join(","), show(Y), Y.name());
