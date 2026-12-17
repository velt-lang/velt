// The Node twin of tests/golden/lang/has_own_function.velt (the same program without its
// types).
function named(a, b) {
  return a + b;
}

function trace(label) {
  console.log("key", label);
  return label;
}

function pick(f) {
  console.log("pick");
  return f;
}

const f = () => 1;
const g = f;
g.tag = "t";
console.log(Object.hasOwn(f, "tag"), Object.hasOwn(f, "nope"));
console.log(Object.hasOwn(f, "length"), Object.hasOwn(f, "name"));
console.log(Object.prototype.hasOwnProperty.call(f, "tag"));
console.log(Object.hasOwn(named, "length"), Object.hasOwn(named, "tag"));
const cb = (x) => x;
console.log(Object.hasOwn(cb, "name"), Object.hasOwn(cb, "x"));
const key = "tag";
console.log(Object.hasOwn(f, key));
console.log(Object.hasOwn(g, "length"), Object.hasOwn(g, "name"), Object.hasOwn(g, "tag"));
console.log(Object.hasOwn(pick(f), trace("tag")));
const t = (n) => n * 2;
t.tag = "x";
console.log(Object.hasOwn(t, "tag"), Object.hasOwn(t, "other"), t(2));
console.log(Object.hasOwn(t, "length"), Object.hasOwn(t, "name"));
class Counter {
  count() {
    return 1;
  }
}
const method = new Counter().count;
console.log(Object.hasOwn(method, "name"), Object.hasOwn(method, "count"));
