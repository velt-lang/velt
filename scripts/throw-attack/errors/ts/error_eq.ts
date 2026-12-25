const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const a = new Bad(1); const set = new Set<unknown>(); for (const _ of [1, 2]) { try { throw a; } catch (e: unknown) { set.add(e); } }
const v: any = { a: 1 }; for (const _ of [1, 2]) { try { throw v; } catch (e: unknown) { set.add(e); } }
line(String(set.size), String(set.has(a)), String(set.has(v)));
line("end");
export {};
