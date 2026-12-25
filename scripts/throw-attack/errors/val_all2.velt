const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const vs: any[] = [undefined, null, 0, -0, NaN, "", "s", true, [1, 2], { a: 1 }];
for (const v of vs) { try { throw v; } catch (e: unknown) { show("v", e); line(String(Object.is(e, v))); } }
for (const v of vs) { try { throw v; } catch (e: any) { line(typeof e, String(Object.is(e, v))); } }
line("end");
export {};
