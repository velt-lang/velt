// The Node twin of tests/golden/std/json_stringify_view_subclass.velt, its types left out.

class Tagged extends DataView {
  tag = "t";
  n = 2;
  constructor(b) {
    super(b);
  }
}
class Deeper extends Tagged {
  more = ["x"];
  secret = 7;
  #hidden = 9;
  get g() {
    return this.#hidden;
  }
  constructor(b) {
    super(b);
  }
}
class Own extends DataView {
  tag = "o";
  constructor(b) {
    super(b);
  }
  toJSON(key) {
    return "own:" + key;
  }
}
class Labeled extends ArrayBuffer {
  label = "b";
  inner;
  constructor(n) {
    super(n);
    this.inner = new DataView(this);
  }
}
class Gen extends Map {
  first;
  constructor(x) {
    super();
    this.first = x;
  }
}
class Bag extends Set {
  s = 1;
}
class Weak extends WeakMap {
  w = "w";
}
function main() {
  const t = new Tagged(new ArrayBuffer(4));
  t.setUint8(0, 7);
  const ta = t;
  console.log(JSON.stringify(ta), JSON.stringify(t), t.getUint8(0));
  console.log(JSON.stringify({ v: ta, t: t }), JSON.stringify([ta]));
  const d = new Deeper(new ArrayBuffer(8));
  const a = d;
  console.log(JSON.stringify(a));
  console.log(JSON.stringify(d));
  console.log(JSON.stringify(a, null, 2));
  console.log(JSON.stringify(a, ["tag", "more"]));
  console.log(JSON.stringify(a, (k, v) => (k == "n" ? undefined : v)));
  console.log(JSON.stringify(d, (k, v) => (k == "n" ? 5 : v)));
  const u = d;
  console.log(JSON.stringify(u), Object.keys(a).join(","));
  const o = new Own(new ArrayBuffer(1));
  console.log(JSON.stringify(o), JSON.stringify({ k: o }), JSON.stringify([new Own(new ArrayBuffer(1))]));
  const b = new Labeled(4);
  const ba = b;
  console.log(JSON.stringify(b), JSON.stringify(ba), JSON.stringify({ x: [ba] }), Object.keys(ba).join(","));
  const plain = new DataView(new ArrayBuffer(2));
  const buffer = new ArrayBuffer(2);
  console.log(JSON.stringify(plain), JSON.stringify(buffer), JSON.stringify([plain, buffer], null, 1));
  console.log(JSON.stringify({ v: new DataView(new ArrayBuffer(1)), a: new ArrayBuffer(1) }));
  const g = new Gen(3);
  g.set("z", 1);
  const ga = g;
  console.log(JSON.stringify(g), JSON.stringify(ga));
  const s = new Bag();
  console.log(JSON.stringify(s), JSON.stringify(new Bag()));
  const w = new Weak();
  const wm = new WeakMap();
  console.log(JSON.stringify(w), JSON.stringify(wm), JSON.stringify(new WeakSet()));
}
main();
