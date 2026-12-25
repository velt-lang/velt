// A default value of a method's parameter whose type lowering replaces by another (a record with
// named members, an index signature, `readonly` fields, a union of them), when the method is called
// through `any`: the default is filled in as by a typed call.
class First {
  more(o = {}) {
    return Object.keys(o).length;
  }
  idx(o = {}) {
    return Object.keys(o).length;
  }
  two(a, o = { n: 4, q: 1 }) {
    return a + JSON.stringify(o);
  }
  plain(o = {}) {
    return Object.keys(o).length;
  }
}
const f = new First();
console.log(f.more(), f.more({ x: 1, y: 2 }), f.more(undefined));
console.log(f.idx(), f.idx({ x: 1, y: 2, z: 3 }));
console.log(f.two("a"), f.two("b", { n: 1 }), f.two("c", { w: true }));
console.log(f.plain(), f.plain({ r: 1 }));
class S {
  base = 10;
  ro(o = { a: 1, tags: ["x", "y"] }) {
    return o.a + o.tags.join();
  }
  u(o = { kind: "a", v: 5 }) {
    return o.kind === "a" ? "a" + o.v : "b" + o.w;
  }
  same(o = { n: 2 }) {
    return o;
  }
  async later(o = { z: "z" }) {
    return o;
  }
  mine(o = { q: this.base }) {
    return JSON.stringify(o);
  }
  arr(o = [{ n: 1 }, { k: 2 }]) {
    return o.length + JSON.stringify(o);
  }
  nul(o = {}) {
    return o === null ? "null" : "keys " + Object.keys(o).length;
  }
}
class T extends S {
  more(o = {}, p = { b: 1 }) {
    p.x = 2;
    return JSON.stringify([o, p]);
  }
}
const t = new T();
console.log(t.ro(), t.ro({ a: 3, tags: [] }));
console.log(t.u(), t.u({ kind: "b", w: "w" }));
const given = { n: 9 };
console.log(JSON.stringify(t.same()), t.same(given) === given, t.same() === t.same());
console.log(t.mine(), t.mine({ m: 1 }));
console.log(t.arr(), t.arr([]));
console.log(t.nul(), t.nul(null), t.nul(undefined), t.nul({ y: 1 }));
console.log(t.more(), t.more(), t.more(given));
async function main() {
  console.log(JSON.stringify(await t.later()), (await t.later(given)) === given);
}
main();
