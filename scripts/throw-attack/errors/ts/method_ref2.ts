const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
class K { v = 2; m(): number { return boom(this.v); } static s(): number { return boom(9); } }
const k = new K(); const b = (): number => k.m(); const s = K.s;
const t: { run: () => number } = { run: s };
try { line(String(b())); } catch (e: unknown) { show("x", e); }
try { line(String(s())); } catch (e: unknown) { show("st", e); }
try { line(String(t.run())); } catch (e: unknown) { show("fld", e); }
try { [1, 2].forEach(() => { k.m(); }); } catch (e: unknown) { show("each", e); }
line("end");
export {};
