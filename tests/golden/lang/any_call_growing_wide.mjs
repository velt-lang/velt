// Node twin of any_call_growing_wide.velt.
class T {
  constructor(v) {
    this.v = v;
  }
  grow() {
    return new T([this.v, this.v]);
  }
}

let t = new T(1);
t = t.grow();
console.log(JSON.stringify(t.v));
for (let i = 2; i <= 5; i++) {
  t = t.grow();
  console.log(i, JSON.stringify(t.v).length);
}
console.log(JSON.stringify(new T(1).grow().grow().v));
