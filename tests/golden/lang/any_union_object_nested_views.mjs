// Node twin of any_union_object_nested_views.velt.
// The objects in an object written through `any` to a union of object types decide which member it
// becomes, through `null`, unions, tuples and arrays, however deep, and are asked without
// converting them (#5849). In a program with typed proxies.
const seen = new Proxy({ q: 1 }, {});
console.log(seen.q);

class U {
  nul = { q: 1 };
  str = { q: 1 };
  two = { q: 1 };
  num = { d: { x: "" } };
  list = { v: "", next: null };
  deep = { p: { q: { r: { s: { t: "" } } } } };
  tup = { q: 1 };
  arr = { l: [{ x: "" }] };
  more = { a: "" };
  opt = { a: "" };
}

const u = new U();
const a = u;

function nul(t) {
  if ("p" in t) {
    const p = t.p;
    return p === null ? "null" : p.x;
  }
  return "q " + t.q;
}

a.nul = { p: { x: "1", z: 1 }, z: 1 };
console.log(nul(u.nul));
a.nul = { p: null, z: 1 };
console.log(nul(u.nul));
a.nul = { q: 2, z: 1 };
console.log(nul(u.nul));

function str(t) {
  if ("p" in t) {
    const p = t.p;
    return typeof p === "string" ? "text " + p : p.x;
  }
  return "q " + t.q;
}

a.str = { p: { x: "2", z: 1 }, z: 1 };
console.log(str(u.str));
a.str = { p: "s", z: 1 };
console.log(str(u.str));

function two(t) {
  if ("p" in t) {
    const p = t.p;
    return "x" in p ? "x " + p.x : "y " + p.y;
  }
  return "q " + t.q;
}

a.two = { p: { x: "3", z: 1 }, z: 1 };
console.log(two(u.two));
a.two = { p: { y: "4", z: 1 }, z: 1 };
console.log(two(u.two));

function num(t) {
  const d = t.d;
  return d === null ? "null" : typeof d.x + " " + d.x;
}

a.num = { d: { x: 4, z: 1 }, z: 1 };
console.log(num(u.num));
a.num = { d: { x: "t", z: 1 }, z: 1 };
console.log(num(u.num));
a.num = { d: null, z: 1 };
console.log(num(u.num));

function list(l, n) {
  if (l === null || n === 0) {
    return "end";
  }
  return ("v" in l ? "v" + l.v : "w" + l.w) + " " + list(l.next, n - 1);
}

a.list = { v: "a", next: { w: 1, next: { v: "b", next: null, z: 1 }, z: 1 }, z: 1 };
console.log(list(u.list, 9));
let long = null;
for (let i = 0; i < 40; i++) {
  long = i % 3 === 0 ? { w: i, next: long, z: 1 } : { v: "" + i, next: long, z: 1 };
}
a.list = long;
console.log(list(u.list, 99));

const d4 = { p: { q: { r: { s: { t: 5, z: 1 }, z: 1 }, z: 1 }, z: 1 }, z: 1 };
a.deep = d4;
console.log(typeof u.deep.p.q.r.s.t, u.deep.p.q.r.s.t);

function tup(t) {
  if ("k" in t) {
    return typeof t.t[0].x + " " + t.t[0].x + " " + t.t[1];
  }
  return "t" in t ? t.t[0].x + " " + t.t[1] : "q " + t.q;
}

a.tup = { t: [{ x: 6, z: 1 }, "t"], k: "", z: 1 };
console.log(tup(u.tup));
a.tup = { t: [{ x: "6", z: 1 }, 7], z: 1 };
console.log(tup(u.tup));
a.tup = { t: [{ x: 6, z: 1 }, 7], q: 8, z: 1 };
const q = u.tup;
console.log("q" in q ? q.q : "t");

a.arr = { l: [{ x: 7, z: 1 }], z: 1 };
console.log(typeof u.arr.l[0].x, u.arr.l[0].x);

// The member that has more of what the object has.
function has(o) {
  const h = o;
  return "" + h.a + " " + h.b + " " + h.d;
}

a.more = { a: "1", b: 2, z: 1 };
console.log(has(u.more));
a.more = { a: "1", d: true, z: 1 };
console.log(has(u.more));
a.more = { a: "1", z: 1 };
console.log(has(u.more));
a.opt = { a: "1", b: 8, z: 1 };
console.log(has(u.opt));
