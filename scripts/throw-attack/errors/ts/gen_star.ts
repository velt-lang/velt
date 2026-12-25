const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
function* g(n: number): Generator<number> { yield 1; boom(n); yield 2; }
function* h(): Generator<number> { try { yield* g(3); } catch (e: unknown) { show("in", e); yield 9; } yield* g(4); }
try { for (const x of h()) { line(String(x)); } } catch (e: unknown) { show("x", e); }
line("end");
export {};
