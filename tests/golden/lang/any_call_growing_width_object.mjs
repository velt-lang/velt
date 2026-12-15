// Node twin of any_call_growing_width_object.velt.
class O {
  constructor(v) {
    this.v = v;
  }
  grow() {
    return new O({ a: this.v, b: this.v });
  }
}

let x = new O(1);
for (let i = 1; i <= 5; i++) {
  x = x.grow();
  console.log("O", i, JSON.stringify(x.v).length);
}
console.log(JSON.stringify(new O(2).grow().grow().v));
