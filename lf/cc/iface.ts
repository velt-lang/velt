const shared = <T>(x: T): T => x;
interface Hit { hit(s: S): void }
class S { n = 0; }
class H1 implements Hit { hit(s: S): void { s.n++; } }
class H0 implements Hit { hit(s: S): void {} }
function via(h: Hit, s: S): void { h.hit(s); }
class A { s: S; tag = "a"; constructor(s: S) { this.s = s; } }
class B { s: S; m = new Map<string, S>(); constructor(s: S) { this.s = s; } }
class C { l: S[] = []; f: ((s: S) => void) | null = null; constructor(s: S) { this.l.push(s); } }
function main() {
  const s = new S(); const a = new A(s); const b = new B(s); const c = new C(s); 
  const f = shared(() => { via(new H0(), a.s); return a.s.n; });
  const g = shared(() => { via(new H1(), b.s); return b.s.n; });
  const h = shared(() => { via(new H0(), c.l[0]!); return c.l[0]!.n; });
  console.log(f(), g(), h(), s.n);
}
main();
