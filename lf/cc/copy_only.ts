const shared = <T>(x: T): T => x;
class S { n = 0; }
function cp(s: S): S { const k = new S(); k.n = s.n + 1; k.n++; return k; }
class A { s: S; tag = "a"; constructor(s: S) { this.s = s; } }
class B { s: S; m = new Map<string, S>(); constructor(s: S) { this.s = s; } }
class C { l: S[] = []; f: ((s: S) => void) | null = null; constructor(s: S) { this.l.push(s); } }
function main() {
  const s = new S(); const a = new A(s); const b = new B(s); const c = new C(s); 
  const f = shared(() => { cp(a.s); return a.s.n; });
  const g = shared(() => { cp(b.s); return b.s.n; });
  const h = shared(() => { cp(c.l[0]!); return c.l[0]!.n; });
  console.log(f(), g(), h(), s.n);
}
main();
