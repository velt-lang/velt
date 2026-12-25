class C {
  n = 2;
  s = "a" + 1;
  go() {
    return 1;
  }
}
class C2 extends C {
  go() {
    return 9;
  }
}
class D {
  m = "d" + 1;
}
const z = null;
const zx = null;
const ok = new C();
function f(a, b) {
  return (a || b).s;
}
console.log(f(z, ok), f(ok, z));
const w = z || ok;
const w2 = ok || z;
console.log(w === ok, w2 === ok, w === w2);
let n = 0;
function mk(b) {
  n++;
  return b ? new C() : z;
}
console.log((mk(false) || mk(true)).s, (mk(true) || mk(true)).s, n);
const r = mk(false) || mk(false);
console.log(r === null, n);
console.log(
  (z || null) === null,
  (z || z || ok) === ok,
  (ok && z) === null,
  (z && ok) === null,
  (ok && new C()).s,
  (z && new D()) === null,
  (ok && new D()).m,
);
const q = zx || {
  k: "a",
  x: "v" + 1,
};
console.log(q.x);
class H {
  c = null;
  d = null;
  m() {
    this.c ||= new C();
    this.d ||= {
      k: "a",
      x: "h" + 1,
    };
    this.c &&= new C2();
    return this.c.go() + this.d.x;
  }
}
const h = new H();
console.log(h.m(), h.m());
