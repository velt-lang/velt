// A union's member that no code makes: a value of the union held as `any` still has a table for
// it. No other class of std's may be made here (#5741).

const none = [];
const a = none;
console.log(a.length);

// In a field, a tuple, an array in an array, a `Map`'s value.
const o = { f: "text" };
const b = o;
console.log(b.f.length, b.f);
const t = [4, "t"];
const c = t;
console.log(c[0], c.length);
const deep = [[true, false]];
const d = deep;
console.log(d[0][1], d[0].length);
const r = { k: 3 };
const e = r;
console.log(e.k, Object.keys(e));

// In a member of another union.

const shapes = [{ kind: "none" }, { kind: "one", v: 5 }];
const f = shapes;
console.log(f.length, f[0].kind, f[1].v);

// In a field of a class held as the class it extends.
class Base {
  n = 1;
}
class Holder extends Base {
  list = ["u"];
}
function make() {
  return new Holder();
}
const g = make();
console.log(g.n, g.list[0]);
