const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
const o: any = { toString() { throw new Bad(1); }, valueOf() { throw new Bad(2); } };
try { line(`${o}`); } catch (e: unknown) { show("x", e); }
try { line("" + o); } catch (e: unknown) { show("plus", e); }
try { line(String(o * 2)); } catch (e: unknown) { show("mul", e); }
try { line(String(o < 1)); } catch (e: unknown) { show("lt", e); }
try { line([o].join()); } catch (e: unknown) { show("join", e); }
try { const m: any = {}; m[o] = 1; } catch (e: unknown) { show("key", e); }
line("end");
export {};
