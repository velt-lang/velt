const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
for (const v of [{ code: "E1" }, { other: 1 }, null, "s", new Bad(2)] as any[]) { try { throw v; } catch (e: unknown) { if (e && typeof e === "object" && "code" in e) { line("code", String(e.code)); } else { line("none", String(e === null)); } } }
line("end");
export {};
