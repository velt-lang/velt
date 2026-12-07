// As `class_to_string_subclass` (#4494): a union member, a subclass fixing a generic base's
// argument, a generic subclass of a class that is not generic, and a `toString()` with a
// default parameter.
class A2 { n = 1; }
class B2 extends A2 { toString()         { return "B2!"; } }
class G1    { v   ; constructor(v   ) { this.v = v; } }
class H1 extends G1         { toString()         { return `H1(${this.v})`; } }
class K1    extends A2 {
  k   ;
  constructor(k   ) { super(); this.k = k; }
  toString()         { return `K1(${this.k})`; }
}
class P2 extends A2 { toString(sep         = "-")         { return `P2${sep}`; } }
function u(x             ) { console.log(`${x}`, String(x)); }
u(new B2());
u("s");
function g(a            ) { console.log(`${a}`, [a, a].join("+")); }
g(new G1("x"));
g(new H1("y"));
function k(a    ) { console.log(`${a}`); }
k(new K1        (7));
k(new P2());
const all       = [new A2(), new B2(), new P2()];
console.log(`${all}`, all.map((x) => `${x}`).join(" "));
