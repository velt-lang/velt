// Node twin of object_view_literal_to_string.velt.
// A view of a literal with accessors and its own `toString` converts as the literal does,
// though the view's type has no `toString` (#4795), as in Node.
const o = {
  n: 1,
  get twice() {
    return this.n * 2;
  },
  toString() {
    return "o" + this.n;
  },
};
const w = o;
console.log(w.n, w.twice, `${o}`, `${w}`, w + "", String(w));
