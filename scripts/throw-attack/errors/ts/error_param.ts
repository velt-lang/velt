const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const log = (e: Error): string => e.name + ":" + e.message; const un = (e: unknown): string => typeof e;
for (const v of [new Bad(1), "s", { message: "q", name: "N" }] as any[]) { try { throw v; } catch (e) { line(un(e)); if (e instanceof Error) { line(log(e)); } } }
line("end");
export {};
