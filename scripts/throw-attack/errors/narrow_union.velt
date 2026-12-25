const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
class A1 extends Error { a = 1; } class B1 extends Error { b = 2; }
const f = (n: number): number => { if (n === 1) { throw new A1("a"); } if (n === 2) { throw new B1("b"); } return n; };
for (const n of [1, 2, 3]) { try { line(String(f(n))); } catch (e) { if (e instanceof A1) { line("A" + e.a); } else if (e instanceof B1) { line("B" + e.b); } } }
line("end");
export {};
