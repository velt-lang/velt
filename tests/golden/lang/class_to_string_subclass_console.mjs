// As `class_to_string_subclass` (#4494), through `console.log`'s `%s`, `any` and `unknown`, and
// for a generic subclass of a generic base class.
class A2 { n = 1; }
class B2 extends A2 { toString()         { return "B2!"; } }
class C2 extends B2 {          toString()         { return "C2!"; } }
class D2 extends C2 { m = 2; }
class G1    { v   ; constructor(v   ) { this.v = v; } }
class G2    extends G1    { toString()         { return `G2(${this.v})`; } }
function f(a    ) {
  console.log("%s|%s", a, 1);
  const x      = a;
  console.log(`${x}`, String(x));
  const u          = a;
  console.log(String(u));
}
f(new A2());
f(new B2());
f(new C2());
f(new D2());
function g(a            ) { console.log(`${a}`, String(a), [a].join()); }
g(new G1(1));
g(new G2(2));
