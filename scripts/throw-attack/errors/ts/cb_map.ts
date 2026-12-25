const line = (...a: string[]): void => { console.log(a.join(" ")); };
class Bad extends Error { constructor(public code: number) { super("bad" + code); this.name = "Bad"; } }
class Worse extends Bad { extra = "w"; }
function show(w: string, e: unknown): void { line(w, typeof e, e === null ? "null" : "-", String(e instanceof Error), String(e instanceof Bad), e instanceof Bad ? "code" + e.code : "", e instanceof Error ? e.constructor.name + ":" + (e instanceof Bad || e.constructor === Error ? e.message : "") : String(e)); }
const boom = (n: number): number => { if (n > 0) { throw new Bad(n); } return n; };
const raise = (v: any): never => { throw v; };
try { new Map([["a", 1]]).forEach((v) => { boom(v); }); } catch (e: unknown) { show("x", e); }
try { new Set([1]).forEach((v) => { boom(v); }); } catch (e: unknown) { show("set", e); }
try { Object.groupBy([1], (x) => String(boom(x))); } catch (e: unknown) { show("grp", e); }
try { new URLSearchParams("a=1").forEach(() => { boom(4); }); } catch (e: unknown) { show("usp", e); }
line("end");
export {};
