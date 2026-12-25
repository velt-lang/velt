// Node twin of static_accessors.velt.
class Counter {
  static #n = 0;
  static log = [];
  static get value() {
    return Counter.#n;
  }
  static set value(v) {
    Counter.log.push(`set ${v}`);
    Counter.#n = v;
  }
  get value() {
    return "instance";
  }
  static get doubled() {
    return this.value * 2;
  }
  static get add() {
    return (n) => n + this.value;
  }
  static bump() {
    this.value += 5;
    this.value++;
    return this.value;
  }
}
Counter.value = 3;
Counter.value += 2;
Counter.value++;
console.log(Counter.value, Counter.doubled, Counter.add(1), new Counter().value);
console.log(Counter.bump(), Counter.value++, ++Counter.value, Counter.value = 40, Counter.value);
console.log(Counter.log.join());
const before = Counter.value--;
console.log(before, Counter.value, `${Counter.value}`, [Counter.value, Counter.doubled]);
class Base {
  static store = null;
  static get label() {
    return this.store;
  }
  static set label(s) {
    Base.store = s;
  }
  static get kind() {
    return "base";
  }
}
class Derived extends Base {
  static get kind() {
    return `${super.kind}/derived`;
  }
  static read() {
    const f = () => super.kind;
    return f() + "+" + this.kind;
  }
}
Derived.label = "x";
const kept = Base.label = "abc";
console.log(
  Derived.label,
  Base.label?.length,
  kept.length,
  Derived.kind,
  Base.kind,
  Derived.read()
);
Derived.label = null;
console.log(Base.label ?? "none");
class Config {
  constructor(name) {
    this.name = name;
  }
  name;
  static #made = void 0;
  static made = 0;
  static get default() {
    const made = this.#made ?? new Config("default");
    if (this.#made === void 0) {
      Config.made++;
      this.#made = made;
    }
    return made;
  }
  static get broken() {
    throw new RangeError("broken");
  }
  static set limit(n) {
    if (n < 0) {
      throw new RangeError(`limit ${n}`);
    }
    Config.made += n;
  }
}
console.log(Config.default === Config.default, Config.default.name, Config.made);
try {
  console.log(Config.broken);
} catch (e) {
  console.log(e.message);
}
try {
  Config.limit = -1;
} catch (e) {
  console.log(e.message);
}
Config.limit = 10;
console.log(Config.made);
