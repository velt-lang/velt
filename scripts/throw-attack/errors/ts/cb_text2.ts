const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
try { "abc".replace(/b/, () => String(boom(1))); } catch (e: unknown) { show("x", e); }
try { "abc".replaceAll("b", () => String(boom(2))); } catch (e: unknown) { show("all", e); }
try { "a,b".split(",").map((x) => raise(x)); } catch (e: unknown) { show("map", e); }
try { "abc".replace(/b/, () => raise(4)); } catch (e: unknown) { show("val", e); }
line("end");
export {};
