const o = {
  n: 4,
  get() {
    return this.n;
  },
};
const g = o.get;
function alone() {
  return g();
}
try {
  console.log(g());
} catch (e) {
  console.log("called", e instanceof TypeError);
}
try {
  console.log(alone());
} catch (e) {
  console.log("in a function", e instanceof TypeError);
}
const bound = g.bind(null);
try {
  console.log(bound());
} catch (e) {
  console.log("bound", e instanceof TypeError);
}
const upper = (s) => s.toUpperCase();
const xs = [1, 2];
try {
  console.log(xs.map(upper));
} catch (e) {
  console.log("map", e instanceof TypeError);
}
console.log(g.call(o), o.get());
