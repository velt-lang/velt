// Node twin of any_call_growing_width_mix.velt.
class M {
  constructor(v) {
    this.v = v;
  }
  grow() {
    return new M({ l: [this.v], p: [this.v, this.v] });
  }
}

let x = new M("m");
for (let i = 1; i <= 3; i++) {
  x = x.grow();
  console.log("M", i, JSON.stringify(x.v).length);
}
