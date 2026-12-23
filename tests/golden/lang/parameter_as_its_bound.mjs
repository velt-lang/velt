class Bus {
  listeners = new Map();
  on(key, listener) {
    const list = this.listeners.get(key) ?? [];
    list.push(listener);
    this.listeners.set(key, list);
    return this;
  }
  off(key) {
    return this.listeners.delete(key);
  }
  emit(key, event) {
    const list = this.listeners.get(key);
    if (!list) return 0;
    for (const l of list) l(event);
    return list.length;
  }
  names() {
    return [...this.listeners.keys()];
  }
}
const bus = new Bus();
bus.on("click", (e) => console.log("click", e.x)).on("click", (e) => console.log("again", e.x + 1));
bus.on("key", (s) => console.log(s.toUpperCase()));
console.log(
  bus.emit("click", {
    x: 3,
  }),
  bus.emit("key", "q"),
  bus.names(),
);
console.log(bus.off("key"), bus.emit("key", "z"), bus.names());
const rec = {
  a: 1,
  b: "x",
  c: true,
};
function result(m, k) {
  return k;
}
console.log(result(rec, "b"), result(rec, "b") === "b");
function uses(m, k, other) {
  const takes = (x) => x;
  let x = other;
  x = k;
  const field = {
    key: k,
  };
  field.key = takes(k);
  const maybe = k;
  const list = [k, other];
  list.push(k);
  const set = new Set([k]);
  set.add(k).add(other);
  console.log(x, field.key, maybe, list, set.size, list.includes(k), list.indexOf(k));
  console.log(x === k, k === other, list.filter((y) => y === k).length, true ? k : other);
}
uses(rec, "a", "c");
const arrow = (m, k) => () => k;
console.log(arrow(rec, "c")());
async function later(m, k) {
  await null;
  return k;
}
console.log(await later(rec, "a"));
function chain(m, j, k) {
  const x = k;
  return [j, k, x];
}
console.log(chain(rec, "b", "a"));
function narrower(a, b) {
  return [a, b];
}
console.log(narrower("q", "p"));
function named(m, k) {
  return k;
}
console.log(named(rec, "a"));
function text(k) {
  return k;
}
console.log(text("t"), text(null));
function wider(k) {
  return k;
}
console.log(wider(4), wider(undefined));
class Box {
  n;
  constructor(n) {
    this.n = n;
  }
}
function box(k) {
  return k;
}
const b = new Box(1);
const same = box(b);
if (same) same.n = 7;
console.log(b.n, same === b, box(null));
