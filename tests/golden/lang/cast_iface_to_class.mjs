// The Node twin of tests/golden/lang/cast_iface_to_class.velt; its .out is what Node 22 prints.
class Counter {
  n = 0;
  step(n) {
    this.n += n;
    return this;
  }
}
class Big extends Counter {
  big = true;
}
class NumBox {
  v = 7;
  get() {
    return this.v;
  }
}
class GenBox {
  constructor(v) {
    this.v = v;
  }
  get() {
    return this.v;
  }
}
function main() {
  const f = new Counter();
  console.log(f.step(1).step(2).n);
  const g = f.step(1);
  console.log(g.n);
  const b = new Big();
  console.log(b.n, b.big);
  const nb = new NumBox();
  console.log(nb.v);
  const gb = new GenBox("s");
  console.log(gb.v);
  const items = [new NumBox()];
  console.log(items[0].v + 1);
}
main();
