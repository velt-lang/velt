// The properties of a class held as `any`: static methods, accessors, `length`, `name` and
// `prototype` are not enumerable, so a proxy on the class, which asks for each one, lists only its
// static fields (#7414).
class Counter {
  static count = 1;
  static #step = 2;

  constructor(first, second = 2) {
    Counter.count = first + second;
  }

  static next(by) {
    return by + Counter.#step;
  }

  static get half() {
    return 0.5;
  }

  static get step() {
    return Counter.#step;
  }

  static set step(to) {
    Counter.#step = to;
  }

  static set only(to) {
    Counter.#step = to;
  }
}

class Titled {
  static title = "t";

  static name() {
    return "named";
  }
}

const counter = Counter;
const titled = Titled;

function property(o, key) {
  const d = Reflect.getOwnPropertyDescriptor(o, key);
  if (d === undefined) {
    return `${key}: none`;
  }
  const kinds = `${typeof d.value} ${typeof d.get} ${typeof d.set}`;
  return `${key}: ${kinds} ${d.writable} ${d.enumerable} ${d.configurable}`;
}

for (const key of ["count", "next", "half", "step", "only", "length", "name", "prototype", "no"]) {
  console.log(property(counter, key));
}
console.log(property(titled, "name"));
console.log(property((n) => n, "count"));

const count = Reflect.getOwnPropertyDescriptor(counter, "length");
const next = Reflect.getOwnPropertyDescriptor(counter, "next");
const step = Reflect.getOwnPropertyDescriptor(counter, "step");
console.log(count.value, next.value(3), step.get());

for (const held of [counter, titled]) {
  const seen = [];
  const proxy = new Proxy(held, {
    ownKeys: (target) => Reflect.ownKeys(target),
    getOwnPropertyDescriptor: (target, key) => {
      seen.push(String(key));
      return Reflect.getOwnPropertyDescriptor(target, key);
    },
  });
  console.log(Object.keys(proxy).join(), "asked for", seen.join());
  const plain = new Proxy(held, {});
  for (const key in plain) {
    console.log("visits", key);
  }
  console.log(Object.keys({ ...plain }).join(), Reflect.ownKeys(plain).join());
}
