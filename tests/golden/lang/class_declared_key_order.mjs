// A field a class only declares gets no property until the program assigns it, and then
// becomes the object's last key (TypeScript emits nothing for `declare x?: T` or a bodyless
// optional method).
class C {
  a = 1;
  tag() {
    return "c";
  }
}
class S extends C {
  b = 2;
  constructor() {
    super();
  }
}
class B0 {
  x = 0;
  constructor() {
    this.z = 7;
  }
}
class D0 extends B0 {
  y = 1;
}
class K {
  o;
  p = 1;
}

const s = new S();
console.log(s, Object.keys(s));
const c0 = new S();
const h0 = new S();
console.log(Object.keys(c0), Object.keys(h0));
for (const k in c0) console.log("in c0:", k);
s.e = "e";
s.d = 4;
console.log(s, Object.keys(s), JSON.stringify(s), { ...s });
for (const k in s) console.log(k);
s.e = "again";
console.log(Object.keys(s));
const c = s;
console.log(c, Object.keys(c), JSON.stringify(c));
const a = s;
console.log(a, Object.keys(a), JSON.stringify(a));
const d0 = new D0();
console.log(d0, Object.keys(d0), JSON.stringify(d0), { ...d0 });
const k = new K();
k.o = 2;
k.q = 3;
k.hook = (n) => n + 1;
console.log(Object.keys(k), k.o, k.q, k.hook(1));
