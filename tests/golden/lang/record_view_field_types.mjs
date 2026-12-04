// The Node twin of record_view_field_types.velt.
class Pt {
  x = 0;
  constructor(x) {
    this.x = x;
  }
}
class Base {
  n = 1;
  s = "a";
  p= new Pt(1);
  u= 1;
  o;
  m= null;
  b = true;
}
class Sub extends Base {
  extra = 5;
}
const x= new Sub();
const r = x;
r.n = 2;
r["s"] = "b";
r.p = new Pt(7);
r.u = "now";
r.o = 4;
r.m = 9;
r.b = false;
r.extra = 6;
console.log(x.n, x.s, x.p.x, x.u, x.o, x.m, x.b, x.extra);
console.log(r.n, r.s, (r.p).x, r.u, r.o, r.m, r.b, r.extra);
for (let i = 0; i < 3; i++) {
  r.n = i;
  r.u = i % 2 == 0 ? "e" : i;
}
console.log(x.n, x.u, Object.keys(r).join(","));
