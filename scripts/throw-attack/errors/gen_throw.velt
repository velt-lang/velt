const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
function* h(): Generator<number> { try { yield 1; } catch (e: unknown) { show("in", e); yield 5; } }
const i = h(); i.next();
try { line(String(i.throw(new Bad(8)).value)); } catch (e: unknown) { show("x", e); }
try { i.throw(new Bad(9)); } catch (e: unknown) { show("2", e); }
line(String(i.next().done));line("end");
export {};
