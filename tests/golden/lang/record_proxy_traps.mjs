// Node twin of record_proxy_traps.velt.
const log = [];
const h = {
  get(t, k, r) {
    log.push("get " + String(k));
    return Reflect.get(t, k);
  },
  set(t, k, v) {
    log.push("set " + String(k));
    t[k] = v;
    return true;
  },
  has(t, k) {
    log.push("has " + String(k));
    return k in t;
  },
  deleteProperty(t, k) {
    log.push("del " + String(k));
    return delete t[k];
  },
  ownKeys(t) {
    log.push("ownKeys");
    return Reflect.ownKeys(t);
  },
  getOwnPropertyDescriptor(t, k) {
    log.push("gopd " + String(k));
    return Reflect.getOwnPropertyDescriptor(t, k);
  },
};
const raw = { a: 1, b: "x" };
const p = new Proxy(raw, h);

function show(l) {
  console.log(l, log.join(","));
  log.length = 0;
}

console.log(p.a, p["b"], p.zz);
show("read");
p.c = 3;
p["d"] = 4;
show("write");
console.log(p.a, raw.a, raw.c);
show("after");
console.log("a" in p, "q" in p);
show("in");
console.log(Object.hasOwn(p, "a"));
show("own");
delete p.c;
show("del");
console.log(Object.keys(p));
show("keys");
console.log(Object.values(p));
show("values");
console.log(Object.entries(p));
show("entries");
console.log(JSON.stringify(p));
show("json");
Object.assign(p, { e: 5, f: 6 });
show("assign");
const c = { ...p };
show("spread");
console.log(c);
const n = p;
console.log(n === p, n.a);
show("any");
p.x ??= 7;
show("nullish");
console.log(p?.a, p.x ?? 0);
show("opt");
console.log(raw);
