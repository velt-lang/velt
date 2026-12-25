// The Node twin of tests/golden/lang/ctor_unset_union_closure.velt: its .out is what Node 22
// prints; Node's `TypeError` names the read of `v`.
class Box {
  v;
  constructor(v) {
    this.v = v;
  }
}

class R {
  u;
  constructor() {
    const read = () => (typeof this.u === "string" ? this.u : "box" + this.u.v);
    console.log("start");
    console.log(read());
    this.u = "s";
  }
}
new R();
console.log("not reached");
