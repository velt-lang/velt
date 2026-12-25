// Node twin of super_accessors.velt.
class Base {
  log = [];
  constructor(first) {
    this.inner = first;
  }
  inner;
  get v() {
    return this.inner;
  }
  set v(n) {
    this.log.push(`set ${n}`);
    this.inner = n;
  }
  get name() {
    return "base";
  }
  hi(x = "?") {
    return "A" + this.v + x;
  }
  static make() {
    return "Base";
  }
}
class Mid extends Base {
  get v() {
    return super.v + 1;
  }
  set v(n) {
    super.v = n * 2;
  }
  get name() {
    return `${super.name}/mid`;
  }
  static make() {
    return super.make() + "/Mid";
  }
}
class Leaf extends Mid {
  bump() {
    super.v += 10;
    super.v++;
    return super.v = 3;
  }
  get name() {
    const read = () => super.name;
    return read() + "/leaf";
  }
  hi(x = "!") {
    const twice = [1, 2].map((i) => super.hi(x) + i);
    const later = () => () => super.hi();
    return twice.join() + later()();
  }
  async wait() {
    await null;
    const f = async () => super.hi("async");
    return await f();
  }
  write(n) {
    return () => {
      super.v = n;
    };
  }
  static make() {
    const f = () => super.make();
    return f() + "/Leaf";
  }
}
const mid = new Mid(1);
mid.v = 5;
console.log(mid.v, mid.name, mid.log);
const leaf = new Leaf(1);
console.log(leaf.bump(), leaf.v, leaf.log);
console.log(leaf.name, leaf.hi(), leaf.hi("."));
leaf.write(20)();
console.log(leaf.v, Base.make(), Mid.make(), Leaf.make());
const asBase = leaf;
asBase.v = 0;
console.log(asBase.v, asBase.name);
class Typed {
  #items = [];
  _label = "none";
  size = void 0;
  get items() {
    return this.#items;
  }
  set items(xs) {
    this.#items = [...xs];
  }
  get label() {
    return this._label;
  }
  set label(s) {
    this._label = s.trim();
  }
  get max() {
    return this.size;
  }
  set max(n) {
    this.size = n === void 0 ? void 0 : n + 1;
  }
}
const typed = new Typed();
typed.items = ["a", "b"];
typed.label = " x ";
typed.max = 2;
console.log(typed.items.length, typed.label + "|", typed.max);
typed.max = void 0;
console.log(typed.max);
console.log(await leaf.wait());
class Kept {
  k = 2;
  text = "x";
  list = [1];
  fn = (n) => n;
  get c() {
    return this.text;
  }
  set c(s) {
    this.text = s;
  }
  get xs() {
    return this.list;
  }
  set xs(v) {
    this.list = v;
  }
  get f() {
    return this.fn;
  }
  set f(h) {
    this.fn = h;
  }
  get mul() {
    return (n) => n * this.k;
  }
}
class Uses extends Kept {
  run() {
    const q = super.c = "abc";
    const last = (z) => super.c = z;
    console.log(q.length, last("last").length, super.c);
    const r = super.c = null;
    const e = super.xs = [];
    e.push(4);
    const h = super.f = (n) => n * 2;
    const inner = {
      make() {
        class Own extends Kept {
          read() {
            return super.mul(1);
          }
        }
        return String(new Own().read());
      }
    };
    return `${r} ${super.c} ${super.xs} ${h(3)} ${super.f(4)} ${super.mul(5)} ${inner.make()}`;
  }
}
console.log(new Uses().run());
