const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
function* a(): Generator<number> { try { yield 1; } catch (e: unknown) { show("a", e); yield 7; } }
function* b(): Generator<number> { yield* a(); yield 8; }
const i = b(); i.next(); const v: any = { z: 1 }; line(String(i.throw(v).value), String(i.next().value)); try { i.throw(v); } catch (e: unknown) { show("end", e); }
line("end");
export {};
