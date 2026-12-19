// A class with more than 15 fields and a declared one, alone and below a base class: the
// declared field, once assigned, comes after every field the classes define, whatever their
// number (keys, `for...in`, printing, JSON), and a base constructor's assignment before the
// subclass's fields.
class W {
  f1 = 1;
  f2 = 2;
  f3 = 3;
  f4 = 4;
  f5 = 5;
  f6 = 6;
  f7 = 7;
  f8 = 8;
  f9 = 9;
  f10 = 10;
  f11 = 11;
  f12 = 12;
  f13 = 13;
  f14 = 14;
  f15 = 15;
  f16 = 16;
}
const w = new W();
console.log(Object.keys(w).length, "d" in w);
w.d = 0;
console.log(Object.keys(w).join(","));
console.log(JSON.stringify(w));
class B {
  f1 = 1;
  f2 = 2;
  f3 = 3;
  f4 = 4;
  f5 = 5;
  f6 = 6;
  f7 = 7;
  f8 = 8;
  f9 = 9;
  f10 = 10;
  constructor(early) {
    if (early) {
      this.early = "e";
    }
  }
}
class C extends B {
  g1 = 1;
  g2 = 2;
  g3 = 3;
  g4 = 4;
  g5 = 5;
  g6 = 6;
  constructor(early) {
    super(early);
  }
}
const c = new C(false);
c.d = 7;
console.log(Object.keys(c).join(","));
console.log(JSON.stringify(c));
const ks = [];
for (const k in c) {
  ks.push(k);
}
console.log(ks.join(","));
const e = new C(true);
e.d = 8;
console.log(Object.keys(e).join(","));
console.log(JSON.stringify(e));
delete e.early;
e.early = "again";
console.log(Object.keys(e).join(","));
console.log(e);
