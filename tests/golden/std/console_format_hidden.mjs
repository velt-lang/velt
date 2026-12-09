// Node twin of console_format_hidden.velt.
const nested = { a: { b: { c: { d: { e: { f: 1 } } } } } };
console.log("array o: %o", [1, 2]);
console.log("array O: %O", [1, 2]);
console.log("nested arrays o: %o", [[1], [2, [3]]]);
console.log("empty array o: %o", []);
console.log("empty array O: %O", []);
console.log("nested object o: %o", nested);
console.log("nested object O: %O", nested);
console.log("array in object o: %o", { xs: [1, 2] });
console.log("strings o: %o", ["a", "b"]);
console.log("objects in array o: %o", [{ a: [1] }, { a: [] }]);

// The depth limit: 4 levels, then `[Array]` and `[Object]`, an empty array cut too.
console.log("deep arrays o: %o", [[[[[[1]]]]]]);
console.log("deep empty o: %o", [[[[[[]]]]]]);
console.log("deep object o: %o", { a: [{ b: [{ c: 1 }] }] });
console.log("three levels o: %o", { a: { b: { c: 1 } } });
console.log("four levels o: %o", { a: { b: { c: { d: 1 } } } });
console.log("last entry deep o: %o", { s: { t: 1 }, a: { b: { c: { d: 1 } } } });
console.log("first entry deep o: %o", { a: { b: { c: { d: 1 } } }, s: { t: 1 } });

// Unchanged shapes
class Point {
  constructor(x, y) {
    this.x = x;
    this.y = y;
  }
}
console.log("class o: %o", new Point(1, 2));
console.log("map o: %o", new Map([["a", [1]]]));
console.log("set o: %o", new Set([1]));
console.log("string o: %o", "s");
console.log("number o: %o", 1.5);
console.log("null o: %o", null);

// Long arrays: Node groups the `[length]` with the elements, left-aligned.
const upTo = (n) => Array.from({ length: n }, (_, i) => i);
console.log("long array o: %o", upTo(30));
console.log("long array O: %O", upTo(30));
console.log("six o: %o", upTo(6));
console.log("seven o: %o", upTo(7));
console.log("words o: %o", ["alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta"]);
console.log("hundred o: %o", upTo(100));
console.log("hundred and one o: %o", upTo(101));
console.log("hundred and two o: %o", upTo(102));
console.log("hundred and fifty o: %o", upTo(150));

// Tuples are arrays, and so is a JSON array.
console.log("tuple o: %o", [1, "a"]);
console.log("json o: %o", JSON.parse('{"a": [1, [2, []]], "b": []}'));
console.log("json deep o: %o", JSON.parse("[[[[[[1]]]]]]"));

// An object that holds itself, four levels down.
class Link {
  constructor() {
    this.next = null;
  }
}
const a = new Link();
const b = new Link();
const c = new Link();
const d = new Link();
a.next = b;
b.next = c;
c.next = d;
d.next = a;
console.log("cycle o: %o", a);
console.log("cycle O: %O", a);

// `%o` next to `%O` and plain arguments on one line.
console.log("%o %O", [1], [1], [2]);

// An object three levels down that holds itself: only a fourth and fifth tracked object finds it.
const p = new Link();
const q = new Link();
const r = new Link();
const s = new Link();
p.next = q;
q.next = r;
r.next = s;
s.next = s;
console.log("inner cycle o: %o", p);
console.log("inner cycle O: %O", p);

// Maps, sets, class instances, promises and values held by `any` at `%o`'s depth.
class Box {
  constructor(v) {
    this.v = v;
  }
}
const maps = new Map([["a", new Map([["b", new Map([["c", new Map([["d", new Map([["e", 1]])]])]])]])]]);
console.log("maps o: %o", maps);
console.log("sets o: %o", new Set([[1, 2]]));
console.log("boxes o: %o", new Box(new Box(new Box(new Box(new Box(new Box(1)))))));
console.log("box arrays o: %o", new Box([new Box([1])]));
const byIndex = new Map();
for (let i = 0; i < 3; i++) {
  byIndex.set(i, [i]);
}
console.log("map of arrays o: %o", byIndex);
console.log("any o: %o", [[1], [2]]);
console.log("promise o: %o", Promise.resolve([1]));
