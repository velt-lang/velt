const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const take = (e: unknown): string => typeof e; const anyf = (e: any): string => typeof e; const gen = <T>(e: T): string => typeof e; const rest = (...e: unknown[]): string => typeof e[0]; const opt = (e?: unknown): string => typeof e;
for (const v of ["s", 4, { a: 1 }] as any[]) { try { throw v; } catch (e: unknown) { line(take(e), anyf(e), gen(e), rest(e), opt(e), ((x: unknown) => typeof x)(e)); } }
line("end");
export {};
