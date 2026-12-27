class Mutex{constructor(v){this.v=v} with(f){return f(this.v)}}
class Item { n = 0; }
function moved(m, keep) {
  const it = new Item(); keep.push(it);
  m.with((v) => { const u = it; u.n = 9; v.push(u.n); });
}
function usedLater(m, keep) {
  const it = new Item(); keep.push(it);
  m.with((v) => { const u = it; u.n = 9; v.push(u.n); });
  console.log("  it", it.n);
}
function direct(m, keep) {
  const it = new Item(); keep.push(it);
  m.with((v) => { it.n = 9; v.push(it.n); });
}
function noLock(keep) {
  const it = new Item(); keep.push(it);
  const f = () => { const u = it; u.n = 9; };
  f();
}
function main() {
  const m = new Mutex([]);
  const a = []; moved(m, a); console.log("moved", a[0].n);
  const b = []; usedLater(m, b); console.log("used later", b[0].n);
  const c = []; direct(m, c); console.log("direct", c[0].n);
  const d = []; noLock(d); console.log("no lock", d[0].n);
}
main();
