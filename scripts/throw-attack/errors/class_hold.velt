const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
class Err { constructor(public cause: unknown) {} is(v: unknown): boolean { return this.cause === v; } }
const v: any = { q: 1 }; try { throw v; } catch (e: unknown) { const h = new Err(e); line(String(h.is(v))); const w = new Error("w", { cause: e }); line(String(w.cause === v)); }
try { try { throw v; } catch (e: unknown) { throw new Error("x", { cause: e }); } } catch (e: any) { line(e.message, String(e.cause === v)); }
line("end");
export {};
