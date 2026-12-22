// A type parameter bounded by `object` takes the overload whose own bound is `object`, not an
// earlier one bounded by primitives.
function pick(x) { return x; }
function w(k) { return pick(k); }
console.log(w({ a: 1 }).a);
function through(k, h) { return h(k); }
const g2 = ((x) => typeof x === 'object' ? x : [x]);
console.log(through({ z: 3 }, g2).z);
