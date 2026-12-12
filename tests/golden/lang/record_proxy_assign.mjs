// Node twin of record_proxy_assign.velt.
const log = [];
const h = {
  get(t, k) { log.push("g" + String(k)); return t[k]; },
  set(t, k, v) { log.push("s" + String(k)); t[k] = v; return true; },
};
const p = new Proxy({ z: 1, a: 3, b: 2 }, h);
const q = new Proxy({}, h);
Object.assign(q, p);
console.log(log.join());
console.log(JSON.stringify(Object.keys(q)), q.z, q.a, q.b);
log.length = 0;
const u = new Proxy({ x: undefined, y: 5 }, h);
const w = new Proxy({}, h);
Object.assign(w, u);
console.log(log.join(), "x" in w, w.x, w.y);
log.length = 0;
const plain = {};
Object.assign(plain, p);
const r = new Proxy({}, h);
Object.assign(r, { c: 7, d: 8 });
console.log(log.join(), JSON.stringify(plain));
const nlog = [];
const nh = {
  get(t, k) { nlog.push("g" + String(k)); return t[k]; },
  set(t, k, v) { nlog.push("s" + String(k)); t[k] = v * 10; return true; },
};
const np = new Proxy({ m: 1, n: 2 }, nh);
const nq = new Proxy({ n: 0 }, nh);
Object.assign(nq, np);
console.log(nlog.join(), nq.m, nq.n);
log.length = 0;
const u2 = new Proxy({ x: undefined, y: 5 }, h);
const w2 = new Proxy({}, h);
Object.assign(w2, u2);
console.log(log.join(), "x" in w2, w2.x, w2.y);
