// Node twin of private_field_behind_proxy.velt.
function wrap(of) {
  return new Proxy(of, { get: (o, k) => o[k] });
}
class Slots {
  #slots = [];
  put(at, name) {
    let pushed = 0;
    while (this.#slots.length <= at && pushed < 9) {
      this.#slots.push(null);
      pushed++;
    }
    this.#slots[at] = name;
    return pushed;
  }
  get length() {
    return this.#slots.length;
  }
  at(i) {
    return this.#slots[i] ?? "-";
  }
}
class Stack {
  #xs = [];
  #names = ["a"];
  seen = 0;
  next() {
    this.seen++;
    return this.seen * 10;
  }
  grow() {
    this.#xs.push(1);
    this.#xs.push(this.#xs.length + 1);
    this.#xs.push(this.seen, this.next());
    this.#xs.push(7);
  }
  pop() {
    return this.#xs.pop() ?? -1;
  }
  ends() {
    this.#xs.shift();
    this.#xs.unshift(4, 5);
  }
  splice() {
    return this.#xs.splice(1, 2, 8, 9, 10).length;
  }
  order() {
    this.#xs.sort((a, b) => b - a);
    this.#xs.reverse();
  }
  elements() {
    this.#xs[0] = 100;
    this.#xs[1] += 5;
    this.#xs[2]++;
    [this.#xs[3], this.#xs[4]] = [this.#xs[4], this.#xs[3]];
  }
  cut(n) {
    this.#xs.length = n;
  }
  name(s) {
    this.#names.push(s + this.#names.length);
    this.#names[0] += s;
  }
  closures() {
    const add = (v) => {
      this.#xs.push(v);
    };
    add(20);
    [21, 22].forEach((v) => {
      this.#xs.push(v);
    });
  }
  async later(v) {
    this.#xs.push(v);
    await null;
    this.#xs.push(v + 1);
    return this.#xs.length;
  }
  into(other) {
    other.#xs.push(this.#xs.length);
  }
  show() {
    let s = `${this.#xs.length}:`;
    for (let i = 0; i < this.#xs.length; i++) {
      s += ` ${this.#xs[i]}`;
    }
    for (let i = 0; i < this.#names.length; i++) {
      s += ` ${this.#names[i]}`;
    }
    return s;
  }
}
class Parts {
  static #made = [];
  static #total = 0;
  #box = { count: 0, items: [] };
  #pair = [1, "p"];
  #map = /* @__PURE__ */ new Map();
  #set = /* @__PURE__ */ new Set();
  #n = 0;
  #s = "s";
  #rows = [[]];
  constructor() {
    Parts.#made.push(Parts.#made.length);
    Parts.#total += 2;
  }
  get #items() {
    return this.#box.items;
  }
  change() {
    this.#box.count++;
    this.#box.items.push(this.#box.count);
    this.#items.push(this.#items.length);
    this.#pair[0] += 2;
    this.#pair[1] += "q";
    this.#map.set("k" + this.#map.size, 1);
    this.#set.add(this.#set.size);
    this.#n++;
    this.#n *= 2;
    this.#s += this.#n;
    this.#rows[0].push(this.#n);
    this.#rows.push([this.#rows.length]);
  }
  show() {
    const { count, items } = this.#box;
    return `${count} ${items.length} ${this.#pair[0]}${this.#pair[1]} ${this.#map.size} ${this.#set.size} ${this.#n} ${this.#s} ${this.#rows.length} ${this.#rows[0].length}`;
  }
  static show() {
    return `${Parts.#made.length} ${Parts.#total}`;
  }
}
class Base {
  #xs = [1, 2];
  drop() {
    this.#xs.pop();
    return this.#xs.length;
  }
}
class Derived extends Base {
  #xs = [];
  #last = null;
  add(v) {
    this.#xs.push(v);
    this.#last = [v];
    this.#last.push(v);
    this.#last?.push(v);
    return `${this.#xs.length} ${this.#last.length}`;
  }
}
class Item {
  constructor(name) {
    this.name = name;
  }
  name;
}
class Bag {
  #texts = ["first".repeat(5), "second".repeat(5)];
  #items = [];
  #runs = [];
  text() {
    return this.#texts.pop() ?? "none";
  }
  put(n) {
    this.#items.push(new Item("i" + n));
    this.#runs.push(() => n);
    return this.#items.length;
  }
  take() {
    let s = "";
    while (this.#items.length > 0) {
      s += this.#items.pop().name + this.#runs.pop()();
    }
    return s;
  }
}
async function main() {
  const slots = new Slots();
  console.log(slots.put(2, "c"), slots.length, slots.at(2), slots.at(0), slots.put(1, "b"), slots.length);
  const s = new Stack();
  s.grow();
  console.log(s.show());
  console.log(s.pop(), s.pop(), s.show());
  s.ends();
  console.log(s.show());
  console.log(s.splice(), s.show());
  s.order();
  console.log(s.show());
  s.elements();
  console.log(s.show());
  s.name("x");
  s.name("y");
  s.cut(2);
  console.log(s.show());
  s.closures();
  console.log(s.show());
  console.log(await s.later(30), s.show());
  const t = new Stack();
  s.into(t);
  s.into(t);
  console.log(t.show());
  const p = new Parts();
  p.change();
  p.change();
  console.log(p.show());
  console.log(new Parts().show(), Parts.show());
  const d = new Derived();
  console.log(d.add(1), d.add(2), d.drop(), d.drop());
  const some = new Bag();
  const proxy = new Proxy(some, {});
  const bag = some;
  console.log(bag.text(), bag.text(), bag.text(), typeof proxy);
  console.log(bag.put(1), bag.put(2), bag.put(3), bag.take(), bag.take() === "", bag.put(4));
  const w = wrap(new Stack());
  console.log(w.next(), w.seen, typeof wrap(new Slots()), typeof wrap(new Parts()), typeof wrap(new Derived()));
}
main();
