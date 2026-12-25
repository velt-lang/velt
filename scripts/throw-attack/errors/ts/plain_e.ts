const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
for (const v of [new Bad(1), new Worse(2), new TypeError("t"), "s", { message: "mm" }, 5] as any[]) { try { throw v; } catch (e) { if (e instanceof Worse) { line("W", e.extra); } else if (e instanceof Bad) { line("B", String(e.code)); } else if (e instanceof TypeError) { line("T", e.message); } else { line("other"); } } }
line("end");
export {};
