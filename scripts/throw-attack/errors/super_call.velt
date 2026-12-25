const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
class A { m(n: number): number { return boom(n); } static s(): number { return boom(5); } }
class B extends A { override m(n: number): number { try { return super.m(n); } catch (e: unknown) { show("in", e); return super.m(n + 1); } } static override s(): number { return super.s(); } }
try { line(String(new B().m(1))); } catch (e: unknown) { show("x", e); }
try { line(String(B.s())); } catch (e: unknown) { show("st", e); }
line("end");
export {};
