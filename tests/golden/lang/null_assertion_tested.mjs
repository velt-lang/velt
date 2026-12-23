class Square {
  side;
  constructor(side) {
    this.side = side;
  }
  area() {
    return this.side * this.side;
  }
}
const tree = null;
console.log(tree == null, tree === null, tree !== undefined, !tree, tree ? 1 : 2, typeof tree);
console.log(tree?.n, tree?.next?.n, tree ?? "none");
const leaf = {
  n: 1,
  next: null,
};
console.log(leaf == null, leaf === null, !leaf, leaf?.n, leaf ?? "none");
const data = {
  v: 1,
  kids: [
    null,
    {
      v: 2,
      kids: [],
    },
  ],
};
for (const k of data.kids) console.log(k == null, k?.v, k);
const none = null;
const shapes = [none, new Square(3)];
for (const s of shapes) {
  console.log(s == null, s === null, s !== undefined, !s, typeof s, s?.area(), s?.area() ?? "none");
  if (s) console.log(s.area());
}
const orDefault = (s) => s ?? "default";
console.log(orDefault(shapes[0]), orDefault(shapes[1]) === shapes[1]);
const byName = new Map([
  ["none", none],
  ["square", shapes[1]],
]);
for (const [k, s] of byName) console.log(k, s === null, s == null ? 0 : s.area());
const trees = new Map([
  ["none", tree],
  ["leaf", leaf],
]);
for (const [k, t] of trees) console.log(k, t === null, t);
