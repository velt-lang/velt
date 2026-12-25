const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const xs: number[] = []; const o: { a?: number } = {};
try { const [a = boom(1)] = xs; line(String(a)); } catch (e: unknown) { show("x", e); }
try { const { a = boom(2) } = o; line(String(a)); } catch (e: unknown) { show("o", e); }
try { let z = 0; ({ a: z = boom(3) } = o); line(String(z)); } catch (e: unknown) { show("as", e); }
line("end");
export {};
