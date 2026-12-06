// A value typed as a class without `toString()` that holds a subclass with one: `${x}`,
// `String(x)`, `"" + x`, `join`, arrays and `| null` call the subclass's, as Node does (#4494).
// An override of a base class's `toString()` and a subclass's `toJSON()` for comparison.
class A2 { n = 1; }
class B2 extends A2 { toString()         { return "B2!"; } }
class C2 extends B2 {          toString()         { return "C2!"; } }
class Base { toString()         { return "Base"; } }
class Sub extends Base {          toString()         { return "Sub"; } }
class J1 { n = 1; }
class J2 extends J1 { toJSON()         { return "J2"; } }
function S   (q   )         { return `${q}`; }
function f(a    ) {
  console.log(S(a), `${a}`, String(a), "" + a, [a].join(","), `${[a]}`);
}
f(new A2());
f(new B2());
f(new C2());
function g(b      ) { console.log(`${b}`, String(b), S(b)); }
g(new Base());
g(new Sub());
function h(j    ) { console.log(JSON.stringify(j), JSON.stringify([j]), JSON.stringify({ k: j })); }
h(new J1());
h(new J2());
const xs       = [new A2(), new B2(), new C2()];
console.log(xs.join("|"), `${xs}`);
const m            = new B2();
console.log(`${m}`);
