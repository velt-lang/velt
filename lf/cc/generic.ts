const shared = <T>(x: T): T => x;
class S { n = 0; }
function ap<T>(v: T, f: (v: T) => void): void { f(v); }
class A { s: S; tag = "a"; constructor(s: S) { this.s = s; } }
class B { s: S; m = new Map<string, S>(); constructor(s: S) { this.s = s; } }
class C { l: S[] = []; f: ((s: S) => void) | null = null; constructor(s: S) { this.l.push(s); } }
function main() {
  const s = new S(); const a = new A(s); const b = new B(s); const c = new C(s); 
  const f = shared(() => { ap(a, (x) => { x.s.n++; }); return a.s.n; });
  const g = shared(() => { ap(b, (x) => { x.s.n++; }); return b.s.n; });
  const h = shared(() => { ap(c, (x) => { x.l[0]!.n++; }); return c.l[0]!.n; });
  console.log(f(), g(), h(), s.n);
}
main();
