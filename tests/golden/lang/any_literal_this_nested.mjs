// Node twin of any_literal_this_nested.velt.
class Holder {
  constructor(item) {
    this.item = item;
  }
}

class Box {
  inner = { n: 8, twice() { return this.n * 2; } };
}

const xs = [{ n: 5, twice() { return this.n * 2; } }];
console.log(xs[0].twice(), xs[0].twice.call(xs[0]));
const o = { inner: { n: 6, twice() { return this.n * 2; } } };
console.log(o.inner.twice(), o.inner.twice.call(o.inner));
const h = new Holder({ n: 7, twice() { return this.n * 2; } });
console.log(h.item.twice.call(h.item));
const b = new Box();
console.log(b.inner.twice.call(b.inner));
