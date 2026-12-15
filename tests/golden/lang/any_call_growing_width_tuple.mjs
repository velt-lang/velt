// Node twin of any_call_growing_width_tuple.velt.
class T {
  constructor(v) {
    this.v = v;
  }
  grow() {
    return new T([this.v, this.v, this.v]);
  }
}

let x = new T(1);
for (let i = 1; i <= 4; i++) {
  x = x.grow();
  console.log("T", i, JSON.stringify(x.v).length);
}
