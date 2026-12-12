// Node twin of record_proxy_assign_descriptors.velt.
const log = [];
const h = {
  ownKeys(t) { log.push("k"); return Reflect.ownKeys(t); },
  getOwnPropertyDescriptor(t, k) { log.push("d" + String(k)); return Reflect.getOwnPropertyDescriptor(t, k); },
  get(t, k) { log.push("g" + String(k)); return t[k]; },
  set(t, k, v) { log.push("s" + String(k)); t[k] = v; return true; },
};
const p = new Proxy({ z: 1, a: 3, b: 2 }, h);
const q = new Proxy({}, h);
Object.assign(q, p);
console.log(log.join());
log.length = 0;
const u = new Proxy({ x: undefined, y: 5 }, h);
const w = new Proxy({}, h);
Object.assign(w, u);
console.log(log.join());
log.length = 0;
console.log(Object.keys(w).join(), w.x, w.y, log.join());
log.length = 0;
const keys = Object.keys(p);
console.log(keys.join(), log.join());
log.length = 0;
const t2 = { a: 1 };
Object.defineProperty(t2, "hidden", { value: 9, enumerable: false, writable: true, configurable: true });
const p2 = new Proxy(t2, h);
const q2 = new Proxy({}, h);
Object.assign(q2, p2);
const copied = log.join();
console.log(copied, "hidden" in q2);
const hs = {
  ownKeys: h.ownKeys,
  getOwnPropertyDescriptor: h.getOwnPropertyDescriptor,
  get(t, k) {
    log.push("g" + String(k));
    return Reflect.get(t, k);
  },
  set(t, k, v) {
    log.push("s" + String(k));
    return Reflect.set(t, k, v);
  },
};
log.length = 0;
const s = Symbol("s");
const t3 = { a: 1, b: 3 };
t3[s] = 2;
const p3 = new Proxy(t3, hs);
const q3 = new Proxy({}, hs);
Object.assign(q3, p3);
console.log(log.join(), t3[s]);
log.length = 0;
const c3 = { ...p3 };
console.log(log.join(), c3[s], c3.a);
