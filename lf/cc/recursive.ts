const shared = <T>(x: T): T => x;
class S { n = 0; next: S | null = null; }
function p(s: S, d: number): void { if (d > 0) q(s, d - 1); }
function q(s: S, d: number): void { if (d > 0) p(s, d - 1); else s.n++; }
class A { s: S; tag = "a"; constructor(s: S) { this.s = s; } }
class B { s: S; m = new Map<string, S>(); constructor(s: S) { this.s = s; } }
class C { l: S[] = []; f: ((s: S) => void) | null = null; constructor(s: S) { this.l.push(s); } }
function main() {
  const s = new S(); const a = new A(s); const b = new B(s); const c = new C(s); 
  const f = shared(() => { p(a.s, 3); return a.s.n; });
  const g = shared(() => { q(b.s, 2); return b.s.n; });
  const h = shared(() => { p(c.l[0]!, 1); return c.l[0]!.n; });
  console.log(f(), g(), h(), s.n);
}
main();
