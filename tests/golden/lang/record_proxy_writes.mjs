// Node twin of record_proxy_writes.velt.
class Reactive { deps = []; wrap(o) { const d = this.deps; return new Proxy(o, { get(t, k, r) { d.push(String(k)); const v = Reflect.get(t, k); return v; }, set(t, k, v, r) { d.push("!" + String(k)); return Reflect.set(t, k, v); } }); } }
const R = new Reactive(); const p = R.wrap({ n: 1, f() { return 2; }, list: [1, 2] });
p.list.push(3); console.log(p.list.length, p.f(), R.deps.join());
function upd(o) { o.n = 50; o.extra = { deep: 1 }; } upd(p); console.log(p.n, p.extra.deep, R.deps.join());
const copy = structuredClone({ a: 1 }); console.log(copy);
async function go(o) { await null; o.late = 1; return Object.keys(o); } console.log(await go(p));
const pp = new Proxy(p, { get(t, k) { return k === "n" ? "pp" : t[k          ]; } }); console.log(pp.n, pp.extra.deep, Object.keys(pp));
