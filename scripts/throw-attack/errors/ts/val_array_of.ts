const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const errs: unknown[] = []; for (const v of [1, new Bad(2), "x"] as any[]) { try { throw v; } catch (e: unknown) { errs.push(e); } }
line(errs.map((e) => typeof e).join(), String(errs[1] instanceof Bad)); console.log(errs.length, errs[0], errs[2]);
line("end");
export {};
