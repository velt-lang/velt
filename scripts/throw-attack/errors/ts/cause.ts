const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
try { try { boom(1); } catch (e: unknown) { throw new Error("outer", { cause: e }); } } catch (e: unknown) { show("o", e); if (e instanceof Error) { show("c", e.cause); } }
try { throw new Error("v", { cause: 5 }); } catch (e: any) { line(String(e.cause), typeof e.cause); }
line("end");
export {};
