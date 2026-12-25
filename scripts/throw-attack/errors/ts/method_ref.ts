const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
class K { v = 2; m(): number { return boom(this.v); } static s(): number { return boom(9); } }
const k = new K(); const b = k.m.bind(k); const s = K.s;
try { line(String(b())); } catch (e: unknown) { show("x", e); }
try { line(String(s())); } catch (e: unknown) { show("st", e); }
try { [1].forEach(k.m, k); } catch (e: unknown) { show("thisarg", e); }
line("end");
export {};
