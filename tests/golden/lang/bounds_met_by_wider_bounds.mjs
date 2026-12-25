// Node twin of bounds_met_by_wider_bounds.velt.
function idOf(t) {
  return t.id;
}
function first(ts) {
  return ts.map((t) => idOf(t))[0];
}
function label(t) {
  return `${idOf(t)}${t.name}${first([t, t])}`;
}
function user(u) {
  return label(u) + idOf(u);
}
console.log(label({ id: 1, name: "a", more: true }), user({ id: 2, name: "b" }));
class Row {
  constructor(id, name = "row") {
    this.id = id;
    this.name = name;
  }
  id;
  name;
}
class Wide extends Row {
  extra = [1];
}
class Lazy {
  get id() {
    return 40;
  }
  get name() {
    return "lazy";
  }
}
function ids(rows) {
  return rows.map((r) => idOf(r));
}
const shapes = [{ kind: "a", id: 5, name: "x" }, { kind: "b", id: 6, name: "y", r: 1 }];
const held = { id: 8, name: "held" };
console.log(ids([new Wide(3), new Wide(4)]), user(new Lazy()), user(new Row(7)), user(held), shapes.map((s) => label(s)));
class Counter {
  hits = 5;
  name = "c";
}
function bump(t) {
  t.hits++;
  return t;
}
function twice(t) {
  bump(t).hits += 10;
  return bump(t);
}
const o = { name: "o", hits: 1 };
console.log(twice(o) === o, o, twice(new Counter()));
function log(t, s) {
  t.log(s);
}
function hello(t) {
  log(t, t.name);
}
hello({ name: "n", log: (s) => console.log("log " + s) });
try {
  hello({
    name: "bad",
    log: (s) => {
      throw new RangeError(s);
    }
  });
} catch (e) {
  console.log(String(e));
}
function count(t) {
  return t.items.length;
}
function push(t) {
  t.items.push(t.by);
  return count(t);
}
function value(t) {
  return t.v;
}
function both(t) {
  return [value(t), t.w];
}
console.log(push({ items: [1, 2], by: 3 }), both({ v: "v", w: "w" }));
class Store {
  #all = /* @__PURE__ */ new Map();
  put(...ts) {
    for (const t of ts) this.#all.set(t.id, t);
    return this;
  }
  *[Symbol.iterator]() {
    yield* this.#all.values();
  }
}
class Cache {
  store = new Store();
  add(t) {
    this.store.put(t);
    return this;
  }
  live(min) {
    return [...this.store].filter((t) => t.ttl > min);
  }
}
const cache = new Cache().add({ id: 1, ttl: 5, v: "a" }).add({ id: 2, ttl: 50, v: "b" });
console.log(cache.live(10), cache.live(0).length);
async function load(us) {
  return Promise.all(us.map(async (u) => idOf(u)));
}
function* names(us) {
  const f = (u) => label(u);
  for (const u of us) yield f(u);
}
console.log(await load([new Row(1), new Row(2)]), [...names([{ id: 9, name: "z" }])]);
