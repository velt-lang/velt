const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
for (const v of ["s", 1, null, new Bad(1)] as any[]) { try { throw v; } catch (e: unknown) { if (typeof e === "string") { line("str", e); } else if (typeof e === "number") { line("num", String(e + 1)); } else if (e === null) { line("nul"); } else if (e instanceof Error) { line("err", e.message); } } }
line("end");
export {};
