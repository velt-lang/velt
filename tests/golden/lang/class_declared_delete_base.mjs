// `delete` of a declared field through a base class's type, of an object of a subclass that
// declares fields of its own: their ranks move down too, so a later assignment lists the field
// last, as Node does.
class B {
  b = 2;
}
class C extends B {
}
const c = new C();
c.d = 1;
c.e = 2;
const asB = c;
delete asB.d;
asB.d = 3;
console.log(Object.keys(c).join(","), JSON.stringify(c));
class A0 {
  a = 1;
}
class B0 extends A0 {
  b = 2;
}
class C0 extends B0 {
  c = 3;
}
const x = new C0();
x.d = 1;
x.e = 2;
const xb = x;
delete xb.d;
xb.d = 9;
console.log(Object.keys(x).join(","), JSON.stringify(x));
const c2 = new C();
const arr = [c2, new B()];
for (const o of arr) {
  o.d = 5;
  delete o.d;
  o.d = 6;
}
c2.e = 7;
console.log(arr.map((o) => Object.keys(o).join(",")).join(" | "));
